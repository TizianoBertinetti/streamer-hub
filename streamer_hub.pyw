import sys
import os
import json
import socket
import subprocess
import threading
import time
import socketio
from PySide6.QtWidgets import (
    QApplication, QMainWindow, QWidget, QVBoxLayout, QHBoxLayout,
    QLabel, QLineEdit, QStackedWidget, QFrame, QButtonGroup,
    QGridLayout, QCheckBox, QListWidget, QListWidgetItem, QSlider,
    QPlainTextEdit, QComboBox, QSpinBox, QStatusBar,
    QTableWidget, QTableWidgetItem, QHeaderView, QDialog, QAbstractItemView,
    QFileDialog, QMessageBox
)
from PySide6.QtCore import Qt, QTimer, QProcess, Signal, QObject, QThread, QUrl
from PySide6.QtGui import QColor, QPixmap
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest, QNetworkReply
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWebEngineCore import QWebEngineSettings

from hub_settings import load_settings, save_settings
from tts import TtsEngine, short_voice_name
from videoshare import VideoShareManager
from deck import DeckController, OBSController, GlobalHotKeyManager, DeckAction, ActionResult
from deck_ui import WinHotKeyFilter, OBSWorker, DeckButtonWidget, DeckButtonDialog, EventRuleDialog
from ui_theme import JP, theme
from chaos import ChaosEngine
from kickplays import KickPlaysEngine
from games_ui import GamesUI
from emotes import EmoteLibrary, EmoteTracker
from emotes_ui import EmotesUI
from media import MediaWatcher, NowPlaying
from nowplaying_ui import NowPlayingUI
from casino import CasinoEngine
from casino_ui import CasinoUI
from community import CommunityEngine
from community_ui import CommunityUI
from clip_library import ClipLibrary
from clipper import ClipperEngine
from clipper_ui import ClipperUI
from alerts_ui import AlertsUI, sample_event
from backup import export_backup, import_backup, read_backup
import ui_kit as ui

# --- RUTAS AL PROYECTO BACKEND ---
BASE_DIR = os.path.dirname(os.path.abspath(__file__))
MULTICHAT_DIR = os.path.join(BASE_DIR, "backend")
CONFIG_PATH = os.path.join(MULTICHAT_DIR, "config.json")
NODE_SCRIPT = os.path.join(MULTICHAT_DIR, "server.js")
SERVER_PID_PATH = os.path.join(MULTICHAT_DIR, ".server.pid")

def read_config():
    try:
        with open(CONFIG_PATH, 'r', encoding='utf-8') as f:
            return json.load(f)
    except (OSError, json.JSONDecodeError):
        return {}

def write_config(data):
    with open(CONFIG_PATH, 'w', encoding='utf-8') as f:
        json.dump(data, f, indent=2, ensure_ascii=False)

# --- PUERTOS POR HERRAMIENTA ---
# backend/tools.json lista las herramientas con fuente de navegador (lo leen la app y
# server.js). El puerto elegido para cada una va en config.json -> "ports".
with open(os.path.join(MULTICHAT_DIR, "tools.json"), 'r', encoding='utf-8') as f:
    TOOLS = json.load(f)

def read_ports():
    config = read_config()
    ports = config.get("ports") or {}
    if "port" in config:
        # Formato viejo: un único "port" que usaban el MultiChat y VideoShare juntos
        ports.setdefault("multichat", config.pop("port"))
        config["ports"] = ports
        write_config(config)
    return {tool_id: int(ports.get(tool_id) or tool["defaultPort"]) for tool_id, tool in TOOLS.items()}

PORTS = read_ports()

def tool_url(tool_id, path=""):
    # 127.0.0.1 y no "localhost": el servidor solo escucha en IPv4 local, y en Windows
    # "localhost" prueba primero ::1 (rechazado) y tarda en caer a IPv4
    return f"http://127.0.0.1:{PORTS[tool_id]}{path}"

def obs_url(tool_id):
    return tool_url(tool_id, TOOLS[tool_id]["obsPath"])

def port_is_free(port):
    # En Windows otro programa puede ocupar el puerto en todas las interfaces o solo en la
    # local: hay que probar las dos
    for host in ("127.0.0.1", ""):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            try:
                s.bind((host, port))
            except OSError:
                return False
    return True

PLATFORMS = [
    ("kick", "Kick", "assets/kick.ico"),
    ("tiktok", "TikTok", "assets/tiktok.ico"),
    ("twitch", "Twitch", "assets/twitch.png"),
    ("youtube", "YouTube", "assets/youtube.ico"),
]

EVENT_NAMES = {
    "any": "Cualquiera", "sub": "Suscripción", "resub": "Resub", "gift": "Regalo",
    "bits": "Bits", "donation": "Donación", "raid": "Raid", "follow": "Follow", "other": "Otro",
}
PLATFORM_NAMES = {"any": "Todas", "twitch": "Twitch", "kick": "Kick", "tiktok": "TikTok", "youtube": "YouTube"}

def platform_icon(path):
    return os.path.join(BASE_DIR, path)

def waiting_html():
    """Página de las vistas previas mientras el servidor local no responde."""
    t = theme.tokens
    jp = ('<div style="font-family:\'Yu Gothic UI\',\'Yu Gothic\',sans-serif;font-size:12px;'
          f'letter-spacing:6px;color:{t["ink_3"]}">サーバー待機中</div>') if theme.has_jp else ""
    return f"""
<body style="background:{t['preview_bg']};color:{t['preview_ink']};margin:0;height:100vh;
             display:flex;flex-direction:column;align-items:center;justify-content:center;
             font-family:'{theme.family('display')}',Georgia,serif">
  {jp}
  <div style="font-size:21px;margin-top:10px">Esperando al servidor&hellip;</div>
  <div style="font-family:'Segoe UI',sans-serif;font-size:12px;margin-top:8px;color:{t['ink_3']}">
    La vista previa aparece cuando el servidor local está activo.</div>
</body>
"""

# --- SOCKET.IO SIGNALS ---
class SocketSignals(QObject):
    status_updated = Signal(dict)
    chat_received = Signal(dict)
    socket_state = Signal(bool)
    video_ended = Signal(dict)
    alert_received = Signal(dict)

sio_signals = SocketSignals()
sio = socketio.Client(reconnection_delay=1, reconnection_delay_max=5)

@sio.event
def connect():
    sio_signals.socket_state.emit(True)

@sio.event
def disconnect(*args):
    sio_signals.socket_state.emit(False)

@sio.on('platform_status')
def on_platform_status(data):
    sio_signals.status_updated.emit(data)

@sio.on('chat_message')
def on_chat_message(data):
    sio_signals.chat_received.emit(data)

@sio.on('videoshare_ended')
def on_videoshare_ended(data):
    sio_signals.video_ended.emit(data or {})

@sio.on('stream_event')
def on_stream_event(data):
    sio_signals.alert_received.emit(data or {})


class KickFetchThread(QThread):
    finished = Signal(dict)
    error = Signal(str)

    def __init__(self, username):
        super().__init__()
        self.username = username

    def run(self):
        import urllib.request
        import json
        try:
            req = urllib.request.Request(
                f'https://kick.com/api/v1/channels/{self.username}',
                headers={'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'}
            )
            with urllib.request.urlopen(req) as response:
                data = json.loads(response.read().decode('utf-8'))

            user_data = data.get('user', {})
            profile_url = user_data.get('profile_pic')

            img_data = b""
            if profile_url:
                req_img = urllib.request.Request(profile_url, headers={'User-Agent': 'Mozilla/5.0'})
                with urllib.request.urlopen(req_img) as response_img:
                    img_data = response_img.read()

            self.finished.emit({
                'username': user_data.get('username', self.username),
                'image_bytes': img_data
            })
        except Exception as e:
            self.error.emit(str(e))


class ServerManager(QObject):
    """Lanza y vigila el servidor Node (backend/server.js) y el cliente Socket.IO."""
    log_line = Signal(str)
    state_changed = Signal(str)  # "starting" | "running" | "stopped" | "error"

    def __init__(self, parent=None):
        super().__init__(parent)
        self.state = "stopped"
        self._buffer = ""
        self._stopping = False
        self._restart_pending = False
        self._socket_thread = None
        self.net = QNetworkAccessManager(self)

        self.process = QProcess(self)
        self.process.setWorkingDirectory(MULTICHAT_DIR)
        self.process.setProcessChannelMode(QProcess.MergedChannels)
        self.process.started.connect(self._write_pid_file)
        self.process.readyReadStandardOutput.connect(self._read_output)
        self.process.errorOccurred.connect(self._on_error)
        self.process.finished.connect(self._on_finished)

    def _set_state(self, state):
        self.state = state
        self.state_changed.emit(state)

    def is_running(self):
        return self.process.state() != QProcess.NotRunning

    def start(self):
        if self.is_running():
            return
        self._kill_stale_server()
        self._stopping = False
        self._set_state("starting")
        self.log_line.emit("[Hub] Iniciando servidor...")
        # Ruta absoluta para poder reconocer este proceso después (ver _is_our_server)
        self.process.start("node", [NODE_SCRIPT])

    def stop(self):
        if self.is_running():
            self._stopping = True
            # En Windows terminate() manda WM_CLOSE, que node ignora: hay que usar kill()
            self.process.kill()
            self.process.waitForFinished(2000)
        self._remove_pid_file()

    def restart(self):
        if self.is_running():
            self._stopping = True
            self._restart_pending = True
            self.process.kill()
        else:
            self.start()

    def connect_socket(self):
        """Conecta Socket.IO una sola vez; si se corta, python-socketio reconecta solo."""
        if self._socket_thread is not None:
            return

        def run():
            try:
                # Con una función como URL, cada reintento usa el puerto actual (puede cambiar en Ajustes)
                sio.connect(lambda: tool_url("multichat"), retry=True)
            except Exception as e:
                self.log_line.emit(f"[Hub] Error de Socket.IO: {e}")

        self._socket_thread = threading.Thread(target=run, daemon=True)
        self._socket_thread.start()

    def push_config(self, data):
        """Manda la config en caliente: el servidor reconecta las plataformas sin reiniciar Node."""
        req = QNetworkRequest(QUrl(tool_url("multichat", "/api/config")))
        req.setHeader(QNetworkRequest.ContentTypeHeader, "application/json")
        reply = self.net.post(req, json.dumps(data).encode('utf-8'))
        reply.finished.connect(lambda: self._on_config_pushed(reply))

    def _on_config_pushed(self, reply):
        if reply.error() == QNetworkReply.NoError:
            self.log_line.emit("[Hub] Configuración enviada. Reconectando plataformas...")
        else:
            self.log_line.emit(f"[Hub] No se pudo enviar la config ({reply.errorString()}). Reiniciando servidor...")
            self.restart()
        reply.deleteLater()

    def _read_output(self):
        self._buffer += bytes(self.process.readAllStandardOutput()).decode('utf-8', errors='replace')
        *lines, self._buffer = self._buffer.split('\n')
        for line in lines:
            line = line.rstrip('\r')
            if not line:
                continue
            self.log_line.emit(line)
            if "Servidor corriendo" in line:
                self._set_state("running")

    def _on_error(self, error):
        if error == QProcess.FailedToStart:
            self.log_line.emit("[Hub] No se pudo iniciar Node.js. ¿Está instalado y en el PATH? (nodejs.org)")
            self._set_state("error")

    def _on_finished(self, exit_code, exit_status):
        self._remove_pid_file()
        if self._restart_pending:
            self._restart_pending = False
            self.log_line.emit("[Hub] Reiniciando servidor...")
            QTimer.singleShot(300, self.start)
            return
        if self._stopping:
            self._set_state("stopped")
        else:
            self.log_line.emit(f"[Hub] El servidor se cerró inesperadamente (código {exit_code}).")
            self._set_state("error")

    def _write_pid_file(self):
        try:
            with open(SERVER_PID_PATH, 'w') as f:
                f.write(str(self.process.processId()))
        except OSError:
            pass

    def _remove_pid_file(self):
        try:
            os.remove(SERVER_PID_PATH)
        except OSError:
            pass

    def _kill_stale_server(self):
        """Si la app se cerró de golpe, el servidor anterior puede seguir vivo ocupando el puerto."""
        try:
            with open(SERVER_PID_PATH) as f:
                pid = int(f.read().strip())
        except (OSError, ValueError):
            return
        if os.name == 'nt' and self._is_our_server(pid):
            subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True,
                           creationflags=subprocess.CREATE_NO_WINDOW)
            self.log_line.emit(f"[Hub] Cerrado un servidor anterior que había quedado abierto (PID {pid}).")
        self._remove_pid_file()

    @staticmethod
    def _is_our_server(pid):
        # Los PIDs se reciclan: confirmar que sigue siendo nuestro node server.js antes de matarlo
        cmd = f"(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine"
        result = subprocess.run(["powershell", "-NoProfile", "-Command", cmd], capture_output=True,
                                text=True, creationflags=subprocess.CREATE_NO_WINDOW)
        return NODE_SCRIPT.lower() in result.stdout.lower()


class StreamerHub(QMainWindow):
    # Registro del Deck: los mensajes pueden llegar desde hilos (reversión de reglas)
    deck_log_requested = Signal(str, bool)

    def __init__(self):
        super().__init__()
        self.settings = load_settings()
        self.is_dark_mode = bool(self.settings.get("dark_mode", False))
        theme.apply("dark" if self.is_dark_mode else "light")

        self.setWindowTitle("MultiChat de Uplifto")
        self.resize(1240, 820)
        self.setMinimumSize(1080, 680)

        # --- Lógica MultiChat ---
        self.server = ServerManager(self)

        self.mc_inputs = {}
        self.obs_link_fields = {}  # herramienta -> [CopyField] con su link para OBS
        self.status_badges = {}    # clave -> [StatusBadge] (servidor, plataformas, OBS, herramientas)
        self._status_cache = {}
        self.tool_pages = {}       # clave -> ToolPage
        self.nav_items = {}        # clave -> NavItem
        self.theme_selectors = []

        # Conectar señales del servidor y de Socket.IO
        self.server.log_line.connect(self.append_server_log)
        self.server.state_changed.connect(self.on_server_state)
        sio_signals.socket_state.connect(self.on_socket_state)
        sio_signals.status_updated.connect(self.update_multichat_status)
        self.deck_log_requested.connect(self._append_deck_log_now)

        # --- Ajustes de la app, VideoShare y TTS ---
        self._settings_save_timer = QTimer(self)
        self._settings_save_timer.setSingleShot(True)
        self._settings_save_timer.setInterval(500)
        self._settings_save_timer.timeout.connect(lambda: save_settings(self.settings))

        self.videoshare = VideoShareManager(self.settings["videoshare"], sio, self)
        sio_signals.chat_received.connect(self.videoshare.handle_chat)
        sio_signals.video_ended.connect(self.videoshare.on_video_ended)

        self.tts_engine = TtsEngine(self.settings["tts"], self)
        sio_signals.chat_received.connect(self.tts_engine.handle_chat)
        sio_signals.alert_received.connect(self.tts_engine.handle_alert)

        # --- Juegos: Chaos Mod (GTA SA) y Kick Plays ---
        self.chaos = ChaosEngine(self.settings["games"]["chaos"], self)
        self.kickplays = KickPlaysEngine(self.settings["games"]["kickplays"], parent=self)
        sio_signals.chat_received.connect(self.chaos.handle_chat)
        sio_signals.alert_received.connect(self.chaos.handle_stream_event)
        self.chaos.state_changed.connect(lambda: self.emit_socket("chaos_state", self.chaos.overlay_state()))
        self.chaos.effect_fired.connect(lambda ev: self.emit_socket("chaos_effect", ev))
        sio_signals.chat_received.connect(self.kickplays.handle_chat)

        # --- Emotes (7TV, combos y lluvia) y Ahora suena ---
        self.preview_views = []    # (vista, herramienta): se recargan al reconectar el servidor
        self.emote_library = EmoteLibrary(self.settings["emotes"], self)
        self.emote_tracker = EmoteTracker(self.settings["emotes"], self.emote_library, self)
        sio_signals.chat_received.connect(self.emote_tracker.handle_chat)
        self.emote_tracker.combo.connect(lambda d: self.emit_socket("emote_combo", d))
        self.emote_tracker.rain.connect(lambda d: self.emit_socket("emote_rain", d))
        self.media_watcher = MediaWatcher(self)
        self.nowplaying = NowPlaying(self.settings["nowplaying"], self.media_watcher, self.emit_socket,
                                     self.videoshare, self)
        sio_signals.chat_received.connect(self.nowplaying.handle_chat)

        # --- Casino del chat (tragamonedas, ruleta y blackjack, sin puntos) ---
        self.casino = CasinoEngine(
            self.settings["games"]["casino"], self,
            emotes=lambda: [(n, i["url"]) for n, i in self.emote_library.emotes.items()])
        sio_signals.chat_received.connect(self.casino.handle_chat)
        self.casino.state_changed.connect(lambda st: self.emit_socket("casino_state", st))

        # --- Comunidad: encuestas, predicciones, metas y rankings ---
        self.community = CommunityEngine(self.settings["community"], self, save=self.schedule_settings_save,
                                         numbers_blocked=lambda: self.chaos.phase == "voting")
        sio_signals.chat_received.connect(self.community.handle_chat)
        sio_signals.alert_received.connect(self.community.handle_alert)
        self.community.state_changed.connect(
            lambda: self.emit_socket("community_state", self.community.overlay_state()))
        self.community.start_timer()

        # --- Clipper: clips de los mejores momentos (canales de Kick y tu stream) ---
        self.clip_library = ClipLibrary(self.settings["clipper"].get("folder"))
        self.clipper = ClipperEngine(self.settings["clipper"], self.clip_library, self,
                                     save=self.schedule_settings_save)
        sio_signals.chat_received.connect(self.clipper.handle_own_chat)
        sio_signals.alert_received.connect(self.clipper.handle_own_alert)
        self.chaos.effect_fired.connect(self.clipper.handle_chaos_effect)
        self.clipper.start_timer()

        # --- Control Deck & OBS ---
        self.known_scenes = []
        self.known_sources_map = {}
        self.known_inputs = []
        self.deck_btn_widgets = {}

        self.obs_controller = OBSController(
            host=self.settings.get("obs_host", "localhost"),
            port=int(self.settings.get("obs_port", 4455)),
            password=self.settings.get("obs_password", "")
        )
        self.hotkey_manager = GlobalHotKeyManager(on_trigger=self.on_deck_button_clicked)
        self.deck_controller = DeckController(
            self.settings,
            obs_client=self.obs_controller,
            hotkey_manager=self.hotkey_manager,
            tts_engine=self.tts_engine,
            videoshare_manager=self.videoshare,
            sio_client=sio,
            save_settings_callback=self.schedule_settings_save,
            log_callback=self.append_deck_log,
            toggle_feedback_callback=self.on_deck_sound_feedback,
        )
        self.deck_controller.add_sync_listener(self.on_deck_toggle_synced)
        self._register_game_actions()
        sio_signals.alert_received.connect(self.deck_controller.handle_stream_event)

        if sys.platform == "win32":
            self.native_hotkey_filter = WinHotKeyFilter(self.hotkey_manager)
            QApplication.instance().installNativeEventFilter(self.native_hotkey_filter)

        self.obs_worker = OBSWorker(
            self.obs_controller,
            lambda: (self.settings.get("obs_host", "localhost"), int(self.settings.get("obs_port", 4455)), self.settings.get("obs_password", ""))
        )
        self.obs_worker.signals.connection_changed.connect(self.on_obs_connection_changed)
        self.obs_worker.signals.data_refreshed.connect(self.on_obs_data_refreshed)

        self.build_ui()
        self.clipper.restore(self.obs_controller)

        # Registrar hotkeys iniciales
        hk_warnings = self.deck_controller.reload_hotkeys()
        if hk_warnings:
            for w in hk_warnings:
                self.append_deck_log(w, False)

        # Iniciar conexión con OBS en hilo
        self.obs_worker.start()

        self.videoshare.queue_changed.connect(self.on_vs_queue_changed)
        self.videoshare.now_playing.connect(self.on_vs_now_playing)
        self.videoshare.log.connect(self.append_vs_log)
        self.videoshare.paused_changed.connect(self.on_vs_paused)

        self.tts_engine.voices_changed.connect(self.on_tts_voices_changed)
        self.tts_engine.outputs_changed.connect(self.on_tts_outputs_changed)
        self.tts_engine.queue_changed.connect(self.on_tts_queue_changed)
        self.tts_engine.now_playing.connect(self.on_tts_now_playing)
        self.tts_engine.log.connect(self.append_tts_log)
        self.tts_engine.settings_updated.connect(self.schedule_settings_save)
        self.tts_engine.start()
        sio_signals.alert_received.connect(self.append_alert_log)

        self.emote_library.refresh()
        if self.nowplaying.enabled:
            self.media_watcher.start()

        self.show_tool("home")
        self.load_multichat_config()

        # El servidor arranca solo con la app; Socket.IO reintenta hasta que esté listo
        self.server.start()
        self.server.connect_socket()

    def schedule_settings_save(self):
        self._settings_save_timer.start()

    def closeEvent(self, event):
        # Tras importar una copia no se guardan los ajustes en memoria: pisarían los importados
        if not getattr(self, "_settings_imported", False):
            save_settings(self.settings)
        if hasattr(self, 'deck_controller'):
            self.deck_controller.shutdown()
        if hasattr(self, 'native_hotkey_filter'):
            try:
                QApplication.instance().removeNativeEventFilter(self.native_hotkey_filter)
            except Exception:
                pass
        if hasattr(self, 'obs_worker'):
            self.obs_worker.disconnect_now()
        self.tts_engine.shutdown()
        self.clipper.shutdown()
        self.clipper_ui.shutdown()
        self.kickplays.release_all()
        self.chaos.stop()
        self.media_watcher.stop()
        self.server.stop()
        try:
            sio.shutdown()  # corta también los reintentos de conexión pendientes
        except Exception:
            pass
        event.accept()

    # --- TEMA ---
    def set_theme_mode(self, mode):
        dark = mode == "dark"
        for selector in self.theme_selectors:
            selector.set_current(mode)
        if dark == self.is_dark_mode:
            return
        self.is_dark_mode = dark
        self.settings["dark_mode"] = dark
        self.schedule_settings_save()
        theme.apply(mode)

    def toggle_theme(self):
        self.set_theme_mode("light" if self.is_dark_mode else "dark")

    def theme_selector(self):
        selector = ui.Segmented([("light", "Claro"), ("dark", "Oscuro")],
                                current="dark" if self.is_dark_mode else "light")
        selector.changed.connect(self.set_theme_mode)
        self.theme_selectors.append(selector)
        return selector

    # --- ESTADOS (servidor, plataformas, OBS, herramientas) ---
    def status_badge(self, key, plain=False, label=""):
        """Indicador que se mantiene al día con set_status(key, ...)."""
        badge = ui.StatusBadge(plain=plain, label=label)
        state, text = self._status_cache.get(key, ("idle", "Desconectado"))
        badge.set_state(state, text)
        self.status_badges.setdefault(key, []).append(badge)
        return badge

    def set_status(self, key, state, text):
        self._status_cache[key] = (state, text)
        for badge in self.status_badges.get(key, []):
            badge.set_state(state, text)

    def refresh_tool_states(self):
        for key, section in (("tts.enabled", "tts"), ("alerts.enabled", "alerts"), ("videoshare.enabled", "videoshare"),
                             ("emotes.enabled", "emotes"), ("nowplaying.enabled", "nowplaying"),
                             ("community.enabled", "community")):
            on = bool(self.settings.get(section, {}).get("enabled", True))
            self.set_status(key, "ok" if on else "idle", "Activo" if on else "Apagado")

    def status_rows(self, rows):
        """Filas "nombre ··· estado" (rows: [(clave, nombre, ícono o None)])."""
        box = QVBoxLayout()
        box.setSpacing(7)
        for key, name, icon in rows:
            row = QHBoxLayout()
            row.addWidget(ui.icon_label(name, platform_icon(icon) if icon else None))
            row.addStretch(1)
            row.addWidget(self.status_badge(key))
            box.addLayout(row)
        return box

    def socket_connected(self):
        return sio.connected

    def register_preview(self, view, tool, path="/"):
        """Vista previa de un overlay: se carga ahora (si hay servidor) y al reconectar."""
        entry = [view, tool, path]
        self.preview_views.append(entry)
        if sio.connected:
            view.setUrl(QUrl(tool_url(tool, path) + "?preview=1"))
        return entry

    def change_preview(self, entry, path):
        """Cambia la página que muestra una vista previa (por ejemplo, las metas en vez del ranking)."""
        entry[2] = path
        if sio.connected:
            entry[0].setUrl(QUrl(tool_url(entry[1], path) + "?preview=1"))

    def emit_socket(self, event, data):
        """Manda un evento al servidor local (que lo reenvía a los overlays), si hay conexión."""
        if sio.connected:
            try:
                sio.emit(event, data)
            except Exception:
                pass

    # --- JUEGOS EN EL CONTROL DECK ---
    def _register_game_actions(self):
        reg = self.deck_controller.registry
        reg.register(DeckAction(
            id="kickplays.enabled", name="Kick Plays: Activar / Desactivar", category="Juegos",
            action_type="toggle", handler=lambda **p: self._deck_kickplays(),
            get_state=lambda: self.kickplays.enabled))
        reg.register(DeckAction(
            id="chaos.toggle", name="Chaos Mod: Iniciar / Detener", category="Juegos",
            action_type="toggle", handler=lambda **p: self._deck_chaos(),
            get_state=lambda: self.chaos.running))
        reg.register(DeckAction(
            id="casino.enabled", name="Casino: Abrir / Cerrar", category="Juegos",
            action_type="toggle", handler=lambda **p: self._deck_casino(),
            get_state=lambda: self.casino.enabled))
        reg.register(DeckAction(
            id="emotes.enabled", name="Emotes: Efectos On/Off", category="Emotes",
            action_type="toggle", handler=lambda **p: self._deck_emotes(),
            get_state=lambda: bool(self.settings["emotes"].get("enabled", True))))
        reg.register(DeckAction(
            id="emotes.rain", name="Emotes: Lluvia del más usado", category="Emotes",
            action_type="trigger", handler=lambda **p: self._deck_emote_rain()))
        reg.register(DeckAction(
            id="nowplaying.show", name="Ahora suena: Mostrar", category="Ahora suena",
            action_type="trigger", handler=lambda **p: self._deck_nowplaying()))
        reg.register(DeckAction(
            id="chaos.rapid_fire", name="Chaos Mod: Fuego rápido", category="Juegos",
            action_type="trigger", handler=lambda **p: self._deck_rapid_fire()))
        reg.register(DeckAction(
            id="clipper.clip_now", name="Clipper: Clip ahora", category="Clipper",
            action_type="trigger", handler=lambda **p: self._deck_clip()))

    def _deck_clip(self):
        got = self.clipper.clip_now()
        if got:
            return ActionResult(True, f"Clipper: momento marcado ({len(got)})")
        return ActionResult(False, "Clipper: no hay ninguna fuente en vivo")

    def _deck_casino(self):
        self.casino.set_enabled(not self.casino.enabled)
        self.schedule_settings_save()
        if hasattr(self, "casino_ui"):
            self.casino_ui.sync_enabled()
        return ActionResult(True, f"Casino {'ABIERTO' if self.casino.enabled else 'CERRADO'}", True,
                            self.casino.enabled)

    def _deck_emotes(self):
        new = not bool(self.settings["emotes"].get("enabled", True))
        self.settings["emotes"]["enabled"] = new
        self.schedule_settings_save()
        self.refresh_tool_states()
        if hasattr(self, "emotes_ui"):
            self.emotes_ui.sync_enabled()
        return ActionResult(True, f"Efectos de emotes {'ACTIVADOS' if new else 'DESACTIVADOS'}", True, new)

    def _deck_emote_rain(self):
        if self.emote_tracker.test_rain():
            return ActionResult(True, "Lluvia de emotes")
        return ActionResult(False, "No hay emotes para la lluvia")

    def _deck_nowplaying(self):
        if self.nowplaying.show():
            return ActionResult(True, "Ahora suena: visible")
        return ActionResult(False, "Ahora suena: no suena nada")

    def _deck_kickplays(self):
        new = not self.kickplays.enabled
        if new and not self.kickplays.settings.get("window_title"):
            return ActionResult(False, "Kick Plays: primero elegí la ventana del juego en Juegos → Kick Plays")
        self.kickplays.set_enabled(new)
        self.games_ui.sync_enabled()
        self.schedule_settings_save()
        return ActionResult(True, f"Kick Plays {'ACTIVADO' if new else 'DESACTIVADO'}", True, new)

    def _deck_chaos(self):
        if self.chaos.running:
            self.chaos.stop()
        elif not self.chaos.start():
            return ActionResult(False, "Chaos: no se pudo iniciar (mirá el historial en Juegos)", True, False)
        self.games_ui.refresh_chaos()
        return ActionResult(True, f"Chaos {'INICIADO' if self.chaos.running else 'DETENIDO'}", True,
                            self.chaos.running)

    def _deck_rapid_fire(self):
        if self.chaos.trigger_rapid_fire():
            return ActionResult(True, "Chaos: fuego rápido")
        return ActionResult(False, "Chaos: el fuego rápido solo arranca durante una votación")

    def obs_link(self, tool_id, path=None):
        """Link para OBS de una herramienta, con botón Copiar; se actualiza solo al cambiar el puerto.
        `path` elige otra página de la misma herramienta (Comunidad tiene tres fuentes)."""
        field = ui.CopyField(tool_url(tool_id, path) if path else obs_url(tool_id))
        self.obs_link_fields.setdefault(tool_id, []).append((field, path))
        return field

    def ports_summary(self):
        return "Puertos locales  " + " · ".join(str(PORTS[t]) for t in TOOLS)

    # --- ESTRUCTURA ---
    def build_ui(self):
        self._status_cache.update({
            "server": ("idle", "Detenido"),
            "chaos.game": ("idle", "Apagado"),
            "obs": ("idle", "Desconectado"),
            "clipper": ("idle", "Sin canales"),
            **{key: ("idle", "Desconectado") for key, _, _ in PLATFORMS},
        })
        self.refresh_tool_states()

        central = QWidget()
        self.setCentralWidget(central)
        root = QHBoxLayout(central)
        root.setContentsMargins(0, 0, 0, 0)
        root.setSpacing(0)

        self.pages = QStackedWidget()
        self.pages.setObjectName("mainArea")
        self.games_ui = GamesUI(self)
        self.emotes_ui = EmotesUI(self)
        self.nowplaying_ui = NowPlayingUI(self)
        self.casino_ui = CasinoUI(self)
        self.community_ui = CommunityUI(self)
        self.clipper_ui = ClipperUI(self)
        self.alerts_ui = AlertsUI(self)

        tools = [
            ("home", "00", "Inicio", "Inicio",
             "Estado general del hub y accesos a cada herramienta.",
             None, self.create_home_page),
            ("multichat", "01", "MultiChat", "MultiChat",
             "Une los chats de Kick, TikTok, Twitch y YouTube en un solo overlay para OBS.",
             [("Panel", self.create_multichat_dash), ("Chat en vivo", self.create_multichat_viewer),
              ("Información", self.create_multichat_info)], None),
            ("videoshare", "02", "VideoShare", "VideoShare",
             "Tus viewers comparten videos de YouTube y TikTok desde el chat.",
             [("Panel", self.create_videoshare_dash), ("Configuración", self.create_videoshare_config),
              ("Reproductor", self.create_videoshare_viewer),
              ("Información", self.create_videoshare_info)], None),
            ("tts", "03", "Texto a voz", "TTS",
             "Lee en voz alta el chat, los canjes y las alertas, con una cola que se puede moderar.",
             [("Panel", self.create_tts_dash), ("Registro", self.create_tts_viewer),
              ("Información", self.create_tts_info)], None),
            ("alerts", "04", "Alertas", "Alertas",
             "Overlay animado de follows, subs, regalos, bits, donaciones y raids, con estilo propio por tipo.",
             [("Panel", self.create_alerts_dash), ("Personalización", self.alerts_ui.create_custom_page),
              ("Vista previa", self.create_alerts_viewer),
              ("Información", self.create_alerts_info)], None),
            ("deck", "05", "Control Deck", "Control Deck",
             "Botonera estilo Stream Deck con hotkeys globales, control de OBS y automatizaciones.",
             [("Botonera", self.create_deck_dash), ("Conexión OBS", self.create_deck_obs_dash),
              ("Reglas por evento", self.create_deck_rules_dash)], None),
            ("games", "06", "Juegos", "Juegos",
             "Chaos Mod de GTA San Andreas, Kick Plays y el casino del chat.",
             [("Chaos Mod", self.games_ui.create_chaos_page), ("Reglas", self.games_ui.create_rules_page),
              ("Efectos", self.games_ui.create_effects_page), ("Pantalla", self.games_ui.create_display_page),
              ("Kick Plays", self.games_ui.create_kickplays_page), ("Casino", self.casino_ui.create_page),
              ("Información", self.games_ui.create_info_page)], None),
            ("emotes", "07", "Emotes", "Emotes",
             "Emotes de 7TV para el chat y efectos en pantalla: combos y lluvia de emotes.",
             [("Panel", self.emotes_ui.create_effects_page), ("Emotes 7TV", self.emotes_ui.create_library_page),
              ("Vista previa", self.emotes_ui.create_preview_page),
              ("Información", self.emotes_ui.create_info_page)], None),
            ("nowplaying", "08", "Ahora suena", "Ahora suena",
             "Muestra en OBS lo que suena en Spotify, YouTube u otro reproductor de Windows.",
             [("Panel", self.nowplaying_ui.create_page), ("Vista previa", self.nowplaying_ui.create_preview_page),
              ("Información", self.nowplaying_ui.create_info_page)], None),
            ("community", "09", "Comunidad", "Comunidad",
             "Encuestas, predicciones, metas y rankings del chat, en pantalla.",
             [("Votaciones", self.community_ui.create_votes_page), ("Metas", self.community_ui.create_goals_page),
              ("Ranking", self.community_ui.create_board_page), ("Pantalla", self.community_ui.create_display_page),
              ("Información", self.community_ui.create_info_page)], None),
            ("clipper", "10", "Clipper", "Clipper",
             "Corta los mejores momentos de cualquier directo de Kick y los edita para TikTok, Shorts o Reels.",
             [("En vivo", self.clipper_ui.create_live_page), ("Clips", self.clipper_ui.create_library_page),
              ("Editor", self.clipper_ui.create_editor_page), ("Ajustes", self.clipper_ui.create_settings_page),
              ("Información", self.clipper_ui.create_info_page)], None),
            ("settings", "11", "Ajustes", "Ajustes",
             "Perfil de Kick, apariencia, copia de seguridad y puertos locales.",
             None, self.create_settings_page),
        ]
        self.tool_numbers = {key: (number, title, nav_text) for key, number, title, nav_text, *_ in tools}
        for key, number, title, nav_text, desc, tabs, single in tools:
            if tabs:
                page = ui.ToolPage(number, title, JP[key], desc, tabs=[(text, build()) for text, build in tabs])
            else:
                page = ui.ToolPage(number, title, JP[key], desc, page=single())
            self.tool_pages[key] = page
            self.pages.addWidget(page)

        # Indicadores a la derecha del título de cada herramienta
        self.tool_pages["multichat"].header.add_right(self.status_badge("server"))
        self.tool_pages["videoshare"].header.add_right(self.status_badge("videoshare.enabled"))
        self.tool_pages["tts"].header.add_right(self.status_badge("tts.enabled"))
        self.tool_pages["alerts"].header.add_right(self.status_badge("alerts.enabled"))
        self.tool_pages["games"].header.add_right(self.status_badge("chaos.game"))
        self.tool_pages["emotes"].header.add_right(self.status_badge("emotes.enabled"))
        self.tool_pages["nowplaying"].header.add_right(self.status_badge("nowplaying.enabled"))
        self.tool_pages["community"].header.add_right(self.status_badge("community.enabled"))
        self.tool_pages["clipper"].header.add_right(self.status_badge("clipper"))

        root.addWidget(self.build_sidebar())
        root.addWidget(self.pages, 1)
        self.build_status_bar()

    def build_sidebar(self):
        side = QFrame()
        side.setObjectName("sidebar")
        side.setFixedWidth(240)
        lay = QVBoxLayout(side)
        lay.setContentsMargins(0, 20, 0, 14)
        lay.setSpacing(0)

        brand = QHBoxLayout()
        brand.setContentsMargins(18, 0, 14, 0)
        brand.setSpacing(11)
        brand.addWidget(ui.SealMark(38), 0, Qt.AlignVCenter)
        names = QVBoxLayout()
        names.setSpacing(1)
        title = QLabel("MultiChat de Uplifto")
        title.setObjectName("brandTitle")
        sub = QLabel("Streamer Hub · 配信ツール" if theme.has_jp else "Streamer Hub")
        sub.setObjectName("brandSub")
        names.addWidget(title)
        names.addWidget(sub)
        brand.addLayout(names, 1)
        lay.addLayout(brand)
        lay.addSpacing(16)

        self.nav_group = QButtonGroup(self)
        self.nav_group.setExclusive(True)
        for key, (number, _title, nav_text) in self.tool_numbers.items():
            if key == "settings":
                lay.addSpacing(10)
                lay.addWidget(self._nav_separator())
                lay.addSpacing(10)
            item = ui.NavItem(number, nav_text, JP[key])
            item.clicked.connect(lambda _=False, k=key: self.show_tool(k))
            self.nav_group.addButton(item)
            self.nav_items[key] = item
            lay.addWidget(item)
            if key == "home":
                lay.addSpacing(10)
                lay.addWidget(self._nav_separator())
                lay.addSpacing(10)
        lay.addStretch(1)

        lay.addWidget(self._nav_separator())
        profile = QHBoxLayout()
        profile.setContentsMargins(18, 12, 14, 12)
        profile.setSpacing(10)
        self.avatar = ui.Avatar(36)
        profile.addWidget(self.avatar, 0, Qt.AlignVCenter)
        names = QVBoxLayout()
        names.setSpacing(0)
        self.lbl_name = QLabel("Sin perfil")
        self.lbl_name.setObjectName("profileName")
        self.lbl_handle = QLabel("Vinculalo en Ajustes")
        self.lbl_handle.setObjectName("profileHandle")
        names.addWidget(self.lbl_name)
        names.addWidget(self.lbl_handle)
        profile.addLayout(names, 1)
        lay.addLayout(profile)

        theme_row = QHBoxLayout()
        theme_row.setContentsMargins(18, 0, 14, 0)
        theme_row.setSpacing(10)
        theme_row.addWidget(ui.label("Tema", "fieldLabel"))
        theme_row.addWidget(self.theme_selector(), 1)
        lay.addLayout(theme_row)
        return side

    @staticmethod
    def _nav_separator():
        holder = QWidget()
        hl = QHBoxLayout(holder)
        hl.setContentsMargins(18, 0, 18, 0)
        line = QFrame()
        line.setObjectName("navSeparator")
        hl.addWidget(line)
        return holder

    def build_status_bar(self):
        bar = QStatusBar()
        bar.setSizeGripEnabled(False)
        holder = QWidget()
        hl = QHBoxLayout(holder)
        hl.setContentsMargins(12, 0, 0, 0)
        hl.setSpacing(18)
        for key, text in [("server", "Servidor"), ("kick", "Kick"), ("tiktok", "TikTok"),
                          ("twitch", "Twitch"), ("youtube", "YouTube"), ("obs", "OBS")]:
            hl.addWidget(self.status_badge(key, plain=True, label=text))
        bar.addWidget(holder)
        self.lbl_ports_summary = QLabel(self.ports_summary())
        self.lbl_ports_summary.setContentsMargins(0, 0, 14, 0)
        bar.addPermanentWidget(self.lbl_ports_summary)
        self.setStatusBar(bar)

    def show_tool(self, key, tab=None):
        page = self.tool_pages[key]
        self.pages.setCurrentWidget(page)
        self.nav_items[key].setChecked(True)
        if tab is not None and page.tabs is not None:
            page.tabs.setCurrentIndex(tab)

    def make_preview_view(self, autoplay=False):
        view = QWebEngineView()
        if autoplay:
            view.settings().setAttribute(QWebEngineSettings.PlaybackRequiresUserGesture, False)
        view.page().setBackgroundColor(QColor(theme.tokens["preview_bg"]))
        view.setHtml(waiting_html())
        return view

    @staticmethod
    def preview_frame(view):
        frame = QFrame()
        frame.setObjectName("previewFrame")
        lay = QVBoxLayout(frame)
        lay.setContentsMargins(1, 1, 1, 1)
        lay.addWidget(view)
        return frame

    # --- INICIO ---
    def create_home_page(self):
        body, lay = ui.page_body()

        status = ui.Panel("Estado general", "接続状況")
        status.add(self.status_rows(
            [("server", "Servidor local", None)]
            + [(key, name, icon) for key, name, icon in PLATFORMS]
            + [("obs", "OBS Studio", None)]
        ))

        sources = ui.Panel("Fuentes para OBS", "OBS用ソース")
        form = ui.FormGrid()
        for tool_id, tool in TOOLS.items():
            form.add_row(tool["name"], self.obs_link(tool_id))
        sources.add(form)
        sources.add(ui.note("Agregalas en OBS como Fuente de navegador. Si cambiás un puerto en Ajustes, "
                            "los links se actualizan solos."))

        lay.addLayout(ui.columns([status], [sources], stretches=[2, 3]))

        heading = QHBoxLayout()
        heading.setSpacing(8)
        heading.addWidget(ui.caption("Herramientas"))
        heading.addWidget(ui.jp_label("道具", "panelJp"))
        heading.addStretch(1)
        lay.addSpacing(4)
        lay.addLayout(heading)

        cards = QGridLayout()
        cards.setSpacing(ui.GAP)
        entries = [
            ("multichat", "Chat unificado de Kick, TikTok, Twitch y YouTube.", "server"),
            ("videoshare", "Videos de YouTube y TikTok pedidos desde el chat.", "videoshare.enabled"),
            ("tts", "Lectura en voz alta del chat, los canjes y las alertas.", "tts.enabled"),
            ("alerts", "Overlay animado de los eventos del stream.", "alerts.enabled"),
            ("deck", "Botonera con hotkeys globales y control de OBS.", None),
            ("games", "Chaos Mod de GTA SA, Kick Plays y casino: el chat juega.", "chaos.game"),
            ("emotes", "Emotes de 7TV, combos y lluvia de emotes en pantalla.", "emotes.enabled"),
            ("nowplaying", "Lo que suena en Spotify o YouTube, en OBS.", "nowplaying.enabled"),
            ("community", "Encuestas, predicciones, metas y rankings del chat.", "community.enabled"),
            ("clipper", "Clips de los mejores momentos de cualquier directo, con editor.", "clipper"),
            ("settings", "Perfil de Kick, apariencia, copia de seguridad y puertos locales.", None),
        ]
        for i, (key, desc, badge_key) in enumerate(entries):
            number, title, _nav = self.tool_numbers[key]
            badge = self.status_badge(badge_key) if badge_key else None
            card = ui.ToolCard(number, title, JP[key], desc, badge)
            card.clicked.connect(lambda k=key: self.show_tool(k))
            cards.addWidget(card, i // 3, i % 3)
        for c in range(3):
            cards.setColumnStretch(c, 1)
        lay.addLayout(cards)
        lay.addStretch(1)
        return body

    # --- MULTICHAT LOGIC ---
    def load_multichat_config(self):
        data = read_config()
        self.mc_inputs['kick'].setText(data.get("kickUsername", ""))
        self.mc_inputs['tiktok'].setText(data.get("tiktokUsername", ""))
        self.mc_inputs['twitch'].setText(data.get("twitchUsername", ""))
        self.mc_inputs['youtube'].setText(data.get("youtubeId", ""))
        self.mc_mention.setText(data.get("mentionKeyword", ""))

    def save_and_connect_multichat(self):
        data = read_config()
        data["kickUsername"] = self.mc_inputs['kick'].text().strip()
        data["tiktokUsername"] = self.mc_inputs['tiktok'].text().strip()
        data["twitchUsername"] = self.mc_inputs['twitch'].text().strip()
        data["youtubeId"] = self.mc_inputs['youtube'].text().strip()
        data["mentionKeyword"] = self.mc_mention.text().strip()

        write_config(data)

        # Con el servidor andando no hace falta reiniciarlo: /api/config reconecta las plataformas
        if self.server.state == "running":
            self.server.push_config(data)
        else:
            self.server.restart()

    def append_server_log(self, line):
        if hasattr(self, 'server_console'):
            self.server_console.appendPlainText(line)

    def on_server_state(self, state):
        text, st = {
            "starting": ("Iniciando…", "warn"),
            "running": ("Activo", "ok"),
            "stopped": ("Detenido", "idle"),
            "error": ("Error", "error"),
        }[state]
        self.set_status("server", st, text)

    def on_socket_state(self, connected):
        if connected:
            # El servidor (re)arrancó: recargar las vistas que muestran el chat
            for view in (getattr(self, 'web_chat_view', None), getattr(self, 'floating_web_view', None)):
                if view is not None:
                    view.setUrl(QUrl(obs_url("multichat")))
            if hasattr(self, 'vs_web_view'):
                self.vs_web_view.setUrl(QUrl(obs_url("videoshare") + "?preview=1"))
            if hasattr(self, 'alerts_web_view'):
                self.alerts_web_view.setUrl(QUrl(obs_url("alerts")))
            for view, tool, path in self.preview_views:
                view.setUrl(QUrl(tool_url(tool, path) + "?preview=1"))
            # El servidor arrancó de cero: no tiene el último estado de "Ahora suena"
            self.nowplaying.resend()
            self.emit_socket("casino_state", self.casino.state())
            self.emit_socket("chaos_state", self.chaos.overlay_state())
            self.emit_socket("community_state", self.community.overlay_state())
        else:
            self.update_multichat_status({p: False for p in ("kick", "tiktok", "twitch", "youtube")})

    def update_multichat_status(self, platform_status):
        # platform_status -> {"kick": true, "tiktok": false, ...}
        if platform_status.get("kickChatroomId"):
            self.kick_chatroom_id = platform_status["kickChatroomId"]
        for plat, connected in platform_status.items():
            if plat in ("kick", "tiktok", "twitch", "youtube"):
                if connected:
                    self.set_status(plat, "ok", "Conectado")
                else:
                    self.set_status(plat, "idle", "Desconectado")

    def create_multichat_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Qué hace", "概要")
        doc.paragraph("Junta en un solo chat los mensajes de **Kick**, **TikTok**, **Twitch** y **YouTube**, "
                      "con badges y emotes de Kick y 7TV. El servidor local lo publica como fuente de "
                      "navegador para OBS.")
        doc.heading("Cómo se usa", "使い方")
        doc.steps([
            "En **Panel**, cargá tu usuario de cada plataforma. En YouTube va el `@canal` o el ID del canal.",
            "Tocá **Guardar y conectar**: el servidor reconecta las plataformas sin reiniciarse.",
            "Copiá el **Link para OBS** y agregalo en OBS como *Fuente de navegador*.",
            "En **Chat en vivo** ves el mismo overlay dentro de la app, o en una ventana flotante "
            "siempre visible.",
        ])
        doc.note("El servidor local arranca solo con la app. Si todavía no estás en vivo en TikTok o YouTube, "
                 "reintenta solo; si una plataforma no conecta, mirá la **Consola del servidor** en el Panel.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def create_multichat_dash(self):
        body, lay = ui.page_body()

        accounts = ui.Panel("Cuentas", "アカウント")
        form = ui.FormGrid()
        placeholders = {
            "kick": "usuario de Kick",
            "tiktok": "usuario de TikTok (sin @)",
            "twitch": "usuario de Twitch",
            "youtube": "@canal o ID del canal",
        }
        for key, name, icon in PLATFORMS:
            inp = QLineEdit()
            inp.setPlaceholderText(placeholders[key])
            self.mc_inputs[key] = inp
            form.add_row(ui.icon_label(name, platform_icon(icon)), inp)
        form.add_spacing(4)
        self.mc_mention = QLineEdit()
        self.mc_mention.setPlaceholderText("vacío = tus nombres de cuenta · separadas por coma")
        form.add_row("Resaltar menciones de", self.mc_mention)
        accounts.add(form)
        accounts.add(ui.note("Los mensajes que nombran estas palabras se resaltan en el chat de la app "
                             "(no en OBS)."))
        accounts.add(ui.button_row(
            ui.button("Guardar y conectar", "primary", on_click=self.save_and_connect_multichat), align="right"))

        status = ui.Panel("Estado en vivo", "接続状況")
        status.add(self.status_rows([("server", "Servidor local", None)] + PLATFORMS))

        obs = ui.Panel("Link para OBS", "OBS用URL")
        obs.add(self.obs_link("multichat"))
        obs.add(ui.note("Agregalo en OBS como Fuente de navegador."))

        lay.addLayout(ui.columns([accounts], [status, obs]))

        self.server_console = ui.console()
        self.server_console.setMinimumHeight(170)
        console = ui.Panel("Consola del servidor", "サーバーログ", grow=True, actions=[
            ui.button("Reiniciar servidor", "ghost", "small", on_click=self.server.restart),
        ])
        console.add(self.server_console, 1)
        lay.addWidget(console, 1)
        return body

    def create_multichat_viewer(self):
        body, lay = ui.page_body(scroll=False)
        bar = QHBoxLayout()
        bar.addWidget(ui.label("El overlay del chat, tal como se ve en OBS.", "muted"))
        bar.addStretch(1)
        bar.addWidget(ui.button("Abrir ventana flotante", on_click=self.open_floating_chat,
                                tooltip="Ventana siempre visible con el chat"))
        lay.addLayout(bar)
        self.web_chat_view = self.make_preview_view()
        lay.addWidget(self.preview_frame(self.web_chat_view), 1)
        return body

    def open_floating_chat(self):
        if not hasattr(self, 'floating_chat_win') or not self.floating_chat_win.isVisible():
            self.floating_chat_win = QMainWindow(self)
            self.floating_chat_win.setWindowTitle("Chat flotante · MultiChat")
            self.floating_chat_win.resize(350, 600)

            # Mantener siempre por encima (Always on Top)
            self.floating_chat_win.setWindowFlags(Qt.Window | Qt.WindowStaysOnTopHint)

            cw = QWidget()
            cl = QVBoxLayout(cw)
            cl.setContentsMargins(0,0,0,0)

            self.floating_web_view = self.make_preview_view()
            if sio.connected:
                self.floating_web_view.setUrl(QUrl(obs_url("multichat")))
            cl.addWidget(self.floating_web_view)

            self.floating_chat_win.setCentralWidget(cw)
            self.floating_chat_win.show()

    # --- VIDEOSHARE ---
    def create_videoshare_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa", "使い方")
        doc.steps([
            "En el chat: `!play <link>` (YouTube, Shorts, YouTube Music, TikTok y links cortos vm.tiktok.com).",
            "En OBS: agregá una *Fuente de navegador* con el link del **Panel** y tildá "
            "*Controlar audio a través de OBS*.",
            "Con *Reproducción automática*, cuando termina un video arranca el siguiente de la cola.",
            "La pestaña **Reproductor** es una vista previa sin sonido de lo que se ve en OBS.",
        ])
        doc.heading("Duración por tipo", "再生時間")
        doc.paragraph("Antes de entrar a la cola, la app busca el título y la duración de cada video. "
                      "Así sabe si es un **corto** (Shorts y TikTok), **música** (videos de la categoría "
                      "Música de YouTube) o un **video** común, y cada tipo se reproduce entero o "
                      "recortado a los segundos que elijas en **Configuración**.")
        doc.bullets([
            "Si el link trae un minuto de inicio (`?t=1m30s`), el video arranca ahí y el recorte se cuenta desde ese punto.",
            "Los videos que se reproducen enteros y superan la *duración máxima* se rechazan.",
            "Los directos y los videos que el autor no deja reproducir fuera de YouTube se rechazan.",
        ])
        doc.note("Si YouTube o TikTok no responden, el video entra igual como *video* común.")
        doc.heading("Saltar y moderación", "スキップ")
        doc.bullets([
            "`!skip`: los mods y el streamer saltan el video al instante; el que lo pidió puede saltar el suyo.",
            "El resto del chat vota: al llegar a los votos configurados, se pasa al siguiente.",
            "Los mods y el streamer no tienen límite de pedidos ni cooldown.",
        ])
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def _vs_save(self, key, value):
        self.settings["videoshare"][key] = value
        self.schedule_settings_save()

    def _vs_spin(self, key, lo, hi, suffix, special=None):
        spin = QSpinBox()
        spin.setRange(lo, hi)
        spin.setSuffix(suffix)
        if special:
            spin.setSpecialValueText(special)
        spin.setValue(int(self.settings["videoshare"].get(key, lo)))
        spin.valueChanged.connect(lambda v: self._vs_save(key, v))
        return spin

    def _vs_check(self, text, key, default=True):
        cb = QCheckBox(text)
        cb.setChecked(bool(self.settings["videoshare"].get(key, default)))
        cb.toggled.connect(lambda v: self._vs_save(key, v))
        return cb

    def _vs_list_field(self, key, placeholder="separados por coma"):
        inp = QLineEdit(", ".join(self.settings["videoshare"].get(key, [])))
        inp.setPlaceholderText(placeholder)
        inp.editingFinished.connect(lambda: self._vs_save(
            key, [w.strip() for w in inp.text().split(",") if w.strip()]))
        return inp

    def create_videoshare_config(self):
        cfg = self.settings["videoshare"]
        body, lay = ui.page_body()

        # Pedidos
        req = ui.Panel("Pedidos", "リクエスト")
        form = ui.FormGrid()
        self.cb_vs_enabled = QCheckBox("Aceptar pedidos de videos por chat")
        self.cb_vs_enabled.setChecked(bool(cfg.get("enabled", True)))
        self.cb_vs_enabled.toggled.connect(lambda v: (
            self._vs_save("enabled", v),
            self.deck_controller._notify_toggle_changed("videoshare.enabled", v),
            self.update_deck_grid_states()
        ))
        form.add_full(self.cb_vs_enabled)
        form.add_spacing(2)

        inp_cmd = QLineEdit(cfg["command"])
        inp_cmd.editingFinished.connect(lambda: self._vs_save("command", inp_cmd.text().strip() or "!play"))
        form.add_row("Comando", inp_cmd)

        cmb_perm = QComboBox()
        for text, value in (("Todos", "all"), ("Solo subs, VIPs y mods", "subs"), ("Solo mods", "mods")):
            cmb_perm.addItem(text, value)
        cmb_perm.setCurrentIndex(max(0, cmb_perm.findData(cfg.get("permission", "all"))))
        cmb_perm.currentIndexChanged.connect(lambda _: self._vs_save("permission", cmb_perm.currentData()))
        form.add_row("Quién puede pedir", cmb_perm)

        plats = [self._vs_check(name, key) for key, name in (("youtube", "YouTube"), ("tiktok", "TikTok"))]
        form.add_row("Plataformas", ui.inline(*plats, spacing=18))
        form.add_row("Por usuario", self._vs_spin("max_per_user", 1, 20, " en cola"))
        form.add_row("Cola máxima", self._vs_spin("max_queue", 1, 200, " videos"))
        form.add_row("Cooldown por usuario", self._vs_spin("user_cooldown", 0, 3600, " s", "Sin cooldown"))
        form.add_spacing(2)
        form.add_full(self._vs_check("Reproducción automática", "autoplay"))
        form.add_row("Pausa entre videos", self._vs_spin("gap", 0, 60, " s", "Sin pausa"))
        req.add(form)

        # Duración por tipo
        dur = ui.Panel("Duración", "再生時間")
        grid = QGridLayout()
        grid.setHorizontalSpacing(12)
        grid.setVerticalSpacing(8)
        for col, text in enumerate(("Tipo", "Aceptar", "Se reproduce", "Recortar a")):
            grid.addWidget(ui.field_label(text), 0, col)
        limits = cfg.setdefault("limits", {})
        allowed = cfg.setdefault("allowed_kinds", {})
        rows = (("short", "Cortos", "Shorts y TikTok"),
                ("music", "Música", "Videos de la categoría Música de YouTube"),
                ("video", "Videos", "Todo lo demás"))
        for row, (kind, name, hint) in enumerate(rows, start=1):
            rule = limits.setdefault(kind, {"mode": "full", "seconds": 60})
            name_lbl = ui.label(name)
            name_lbl.setToolTip(hint)
            grid.addWidget(name_lbl, row, 0)

            cb = QCheckBox()
            cb.setChecked(bool(allowed.get(kind, True)))
            cb.setToolTip(f"Aceptar pedidos de {name.lower()}")
            grid.addWidget(cb, row, 1)

            seg = ui.Segmented([("full", "Entero"), ("limit", "Recortado")], rule.get("mode", "full"))
            grid.addWidget(seg, row, 2)

            spin = QSpinBox()
            spin.setRange(5, 3600)
            spin.setSuffix(" s")
            spin.setValue(int(rule.get("seconds", 60)))
            grid.addWidget(spin, row, 3)

            def refresh(k=kind, sg=seg, sp=spin):
                on = bool(allowed.get(k, True))
                sg.setEnabled(on)
                sp.setEnabled(on and limits[k].get("mode") == "limit")

            def set_allowed(v, k=kind, r=refresh):
                allowed[k] = v
                r()
                self.schedule_settings_save()

            def set_mode(mode, k=kind, r=refresh):
                limits[k]["mode"] = mode
                r()
                self.schedule_settings_save()

            def set_seconds(v, k=kind):
                limits[k]["seconds"] = v
                self.schedule_settings_save()

            cb.toggled.connect(set_allowed)
            seg.changed.connect(set_mode)
            spin.valueChanged.connect(set_seconds)
            refresh()
        grid.setColumnStretch(2, 1)
        dur.add(grid)
        dur.add(ui.hrule())
        form = ui.FormGrid()
        form.add_row("Duración máxima", self._vs_spin("max_length", 0, 600, " min", "Sin límite"))
        form.add_full(ui.note("Para los tipos que se reproducen enteros: lo que dure más se rechaza."))
        form.add_spacing(2)
        form.add_full(self._vs_check("Respetar el minuto de inicio del link (?t=)", "respect_start"))
        form.add_full(self._vs_check("Aceptar directos (no terminan solos)", "allow_live", False))
        form.add_full(self._vs_check("Bajar el volumen al final de los videos recortados", "fade_out"))
        dur.add(form)

        # Saltar y moderación
        mod = ui.Panel("Saltar y moderación", "スキップ・管理")
        form = ui.FormGrid()
        inp_skip = QLineEdit(cfg.get("skip_command", "!skip"))
        inp_skip.setPlaceholderText("vacío = desactivado")
        inp_skip.editingFinished.connect(lambda: self._vs_save("skip_command", inp_skip.text().strip()))
        form.add_row("Comando para saltar", inp_skip)
        form.add_row("Votos para saltar", self._vs_spin("skip_votes", 0, 100, " votos", "Solo mods"))
        form.add_full(self._vs_check("El que pidió el video puede saltarlo", "requester_can_skip"))
        form.add_spacing(2)
        form.add_row("Usuarios bloqueados", self._vs_list_field("blocked_users"))
        form.add_row("Palabras bloqueadas", self._vs_list_field("blocked_words"))
        form.add_full(ui.note("Las palabras bloqueadas se buscan en el título y el canal del video."))
        mod.add(form)

        # En pantalla
        screen = ui.Panel("En pantalla", "表示")
        form = ui.FormGrid()
        seg_tag = ui.Segmented([("always", "Siempre"), ("start", "Al empezar"), ("never", "Nunca")],
                               cfg.get("tag_mode", "always"))
        spin_tag = self._vs_spin("tag_seconds", 2, 120, " s")
        spin_tag.setEnabled(cfg.get("tag_mode") == "start")

        def set_tag(mode):
            self._vs_save("tag_mode", mode)
            spin_tag.setEnabled(mode == "start")

        seg_tag.changed.connect(set_tag)
        form.add_row("Rótulo «pedido por»", seg_tag)
        form.add_row("Mostrar durante", spin_tag)
        form.add_full(self._vs_check("Mostrar el título del video en el rótulo", "show_title"))
        screen.add(form)
        screen.add(ui.note("El volumen y la pausa están en el Panel."))

        lay.addLayout(ui.columns([req, mod], [dur, screen], stretches=[1, 1]))
        return body

    def create_videoshare_dash(self):
        cfg = self.settings["videoshare"]
        body, lay = ui.page_body()

        # Reproducción
        queue = ui.Panel("Cola de reproducción", "再生待ち")
        self.vs_now = ui.NowPlaying("Detenido", "Reproduciendo", "Nada en reproducción")
        queue.add(self.vs_now)
        self.btn_vs_pause = ui.button("Pausar", on_click=self.videoshare.toggle_pause)
        self.btn_vs_pause.setEnabled(False)
        queue.add(ui.button_row(
            ui.button("Siguiente", "primary", on_click=self.videoshare.play_next),
            self.btn_vs_pause,
            ui.button("Detener", on_click=self.videoshare.stop),
        ))

        sl_vol = QSlider(Qt.Horizontal)
        sl_vol.setRange(0, 100)
        sl_vol.setValue(int(cfg.get("volume", 100)))
        lbl_vol = ui.label(f"{sl_vol.value()}%", "muted")
        lbl_vol.setMinimumWidth(40)
        sl_vol.valueChanged.connect(lambda v: lbl_vol.setText(f"{v}%"))
        sl_vol.sliderReleased.connect(lambda: (self.videoshare.set_volume(sl_vol.value()),
                                               self.schedule_settings_save()))
        vol_form = ui.FormGrid()
        vol_form.add_row("Volumen", ui.inline(sl_vol, lbl_vol, stretch_end=False))
        queue.add(vol_form)
        queue.add(ui.note("Solo YouTube; el volumen de TikTok se maneja desde OBS."))

        self.list_vs_queue = QListWidget()
        self.list_vs_queue.setMinimumHeight(180)
        queue.add(self.list_vs_queue)

        def move(delta):
            row = self.videoshare.move(self.list_vs_queue.currentRow(), delta)
            self.list_vs_queue.setCurrentRow(row)

        queue.add(ui.button_row(
            ui.button("Subir", "ghost", "small", on_click=lambda: move(-1)),
            ui.button("Bajar", "ghost", "small", on_click=lambda: move(1)),
            ui.button("Quitar", "danger", "small",
                      on_click=lambda: self.videoshare.remove(self.list_vs_queue.currentRow())),
            ui.button("Vaciar cola", "danger", "small", on_click=self.videoshare.clear),
        ))

        # Agregar un video a mano (sin límites, como un mod)
        add = ui.Panel("Agregar un video", "追加")
        inp_url = QLineEdit()
        inp_url.setPlaceholderText("Link de YouTube o TikTok")

        def add_manual():
            url = inp_url.text().strip()
            if url and self.videoshare.add_url(url, "streamer", privileged=True):
                inp_url.clear()

        inp_url.returnPressed.connect(add_manual)
        add.add(ui.inline(inp_url, ui.button("Agregar", on_click=add_manual), stretch_end=False))
        add.add(ui.note("Pasa los mismos filtros de duración, sin límite de cola."))

        # Link para OBS
        obs = ui.Panel("Link para OBS", "OBS用URL")
        obs.add(self.obs_link("videoshare"))
        obs.add(ui.note("Fuente de navegador en OBS (sugerido 1280×720)."))

        self.list_vs_log = ui.log_list(150)
        log = ui.Panel("Actividad", "履歴", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_vs_log.clear),
        ])
        log.add(self.list_vs_log)

        lay.addLayout(ui.columns([queue, add], [obs, log], stretches=[3, 2]))
        return body

    def create_videoshare_viewer(self):
        body, lay = ui.page_body(scroll=False)
        lay.addWidget(ui.label("Vista previa sin sonido de lo que se ve en OBS.", "muted"))
        self.vs_web_view = self.make_preview_view(autoplay=True)
        lay.addWidget(self.preview_frame(self.vs_web_view), 1)
        return body

    def on_vs_queue_changed(self, items):
        row = self.list_vs_queue.currentRow()
        self.list_vs_queue.clear()
        for idx, text in enumerate(items):
            self.list_vs_queue.addItem(f"{idx + 1}. {text}")
        if 0 <= row < len(items):
            self.list_vs_queue.setCurrentRow(row)

    def on_vs_now_playing(self, text):
        self.vs_now.set_text(text)
        if hasattr(self, "btn_vs_pause"):
            self.btn_vs_pause.setEnabled(bool(text))

    def on_vs_paused(self, paused):
        self.btn_vs_pause.setText("Reanudar" if paused else "Pausar")

    def append_vs_log(self, line):
        ui.append_log(self.list_vs_log, line, limit=300)

    # --- TTS ---
    def create_tts_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Cómo se usa", "使い方")
        doc.bullets([
            "En el chat: `!tts hola` lee con la voz por defecto (o con tu voz personal).",
            "Cada voz tiene su propio comando (ej.: `!helena hola`), editable en el **Panel**.",
            "Voz personal: `!voz` lista las voces disponibles, `!voz <n|nombre>` fija tu voz preferida "
            "para `!tts` y `!voz reset` la borra.",
            "Moderación por chat (mods y streamer): `!ttsskip` omite el actual, `!ttsclear` vacía la cola, "
            "`!ttspause` / `!ttsresume` pausan o reanudan.",
            "Canjes de Kick: poné el título exacto del canje en **Reglas** y se lee el texto del viewer.",
            "Alertas del stream: activá **Lectura de alertas** para escuchar follows, subs, bits, etc.",
        ])
        doc.heading("Voces", "音声")
        doc.paragraph("Usa las voces SAPI instaladas en Windows. Las voces viejas de 32 bits (Loquendo: Jorge, "
                      "Carmen…) también funcionan: instalalas y reiniciá la app.")
        doc.heading("Audio en OBS", "OBSの音声")
        doc.paragraph("Por defecto suena por la salida predeterminada (OBS la captura como *Audio del escritorio*). "
                      "En **Salida de audio** podés mandarlo a otro dispositivo para tenerlo en su propio canal.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def create_tts_dash(self):
        cfg = self.settings["tts"]
        body, lay = ui.page_body()

        # Columna izquierda: voces
        voices = ui.Panel("Voces disponibles", "音声一覧")
        self.tts_voice_list = QListWidget()
        self.tts_voice_list.setFixedHeight(150)
        self.tts_voice_list.addItem("Buscando voces instaladas…")
        self.tts_voice_list.itemChanged.connect(self.on_tts_voice_toggled)
        self.tts_voice_list.currentItemChanged.connect(self.on_tts_voice_selected)
        voices.add(self.tts_voice_list)
        voices.add(ui.note("Tildá las voces que se pueden usar desde el chat y elegí una para editarla."))

        voice_cfg = ui.Panel("Configuración de voz", "音声設定")
        self.lbl_tts_editing = ui.label("Elegí una voz de la lista.", "muted", wrap=True)
        voice_cfg.add(self.lbl_tts_editing)
        form = ui.FormGrid()
        self.inp_tts_voice_cmd = QLineEdit()
        self.inp_tts_voice_cmd.editingFinished.connect(self.on_tts_voice_edited)
        form.add_row("Comando de chat", self.inp_tts_voice_cmd)

        self.sld_tts_volume = QSlider(Qt.Horizontal)
        self.sld_tts_volume.setRange(0, 100)
        self.sld_tts_volume.valueChanged.connect(self.on_tts_voice_edited)
        self.lbl_tts_volume = ui.label("100", "muted")
        self.lbl_tts_volume.setFixedWidth(30)
        self.lbl_tts_volume.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        form.add_row("Volumen", ui.inline(self.sld_tts_volume, self.lbl_tts_volume, stretch_end=False))

        self.sld_tts_rate = QSlider(Qt.Horizontal)
        self.sld_tts_rate.setRange(-10, 10)
        self.sld_tts_rate.valueChanged.connect(self.on_tts_voice_edited)
        self.lbl_tts_rate = ui.label("0", "muted")
        self.lbl_tts_rate.setFixedWidth(30)
        self.lbl_tts_rate.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        form.add_row("Velocidad", ui.inline(self.sld_tts_rate, self.lbl_tts_rate, stretch_end=False))

        self.inp_tts_test = QLineEdit("Hola, esto es una prueba de voz.")
        form.add_row("Texto de prueba", self.inp_tts_test)
        voice_cfg.add(form)
        btn_test = ui.button("Probar voz", "primary", on_click=self.test_tts_voice)
        voice_cfg.add(ui.button_row(btn_test, align="right"))
        self._tts_voice_editor = [self.inp_tts_voice_cmd, self.sld_tts_volume, self.sld_tts_rate, btn_test]
        for w in self._tts_voice_editor:
            w.setEnabled(False)

        dictionary = ui.Panel("Diccionario de pronunciación", "読み方辞書")
        dictionary.add(ui.label("Un reemplazo por línea, con el formato origen=reemplazo.", "muted", wrap=True))
        rep_lines = "\n".join(f"{k}={v}" for k, v in cfg.get("replacements", {}).items())
        txt_rep = QPlainTextEdit(rep_lines)
        txt_rep.setFont(theme.font("mono", 12))
        txt_rep.setFixedHeight(96)
        txt_rep.setPlaceholderText("xd=jajá\ngg=gé gé")
        def on_rep_changed():
            reps = {}
            for line in txt_rep.toPlainText().splitlines():
                line = line.strip()
                if "=" in line:
                    k, v = line.split("=", 1)
                    if k.strip():
                        reps[k.strip()] = v.strip()
            self._set_tts("replacements", reps)
        txt_rep.textChanged.connect(on_rep_changed)
        dictionary.add(txt_rep)

        # Columna derecha: cola + reglas
        queue = ui.Panel("Cola de mensajes", "読み上げ待ち")
        self.tts_now = ui.NowPlaying("En silencio", "Leyendo", "Nada en lectura")
        queue.add(self.tts_now)
        self.tts_queue_list = QListWidget()
        self.tts_queue_list.setFixedHeight(150)
        queue.add(self.tts_queue_list)
        self.btn_tts_pause = ui.button("Pausar", checkable=True)
        self.btn_tts_pause.toggled.connect(self.on_tts_pause_toggled)
        queue.add(ui.button_row(
            ui.button("Omitir actual", on_click=self.tts_engine.skip),
            ui.button("Quitar", on_click=lambda: self.tts_engine.remove(self.tts_queue_list.currentRow())),
            ui.button("Vaciar", "danger", on_click=self.tts_engine.clear),
            self.btn_tts_pause,
        ))

        def bind_check(text, key):
            cb = QCheckBox(text)
            cb.setChecked(cfg[key])
            cb.toggled.connect(lambda v: self._set_tts(key, v))
            return cb

        def bind_spin(key, minimum, maximum, suffix=""):
            sp = QSpinBox()
            sp.setRange(minimum, maximum)
            sp.setSuffix(suffix)
            sp.setValue(int(cfg[key]))
            sp.valueChanged.connect(lambda v: self._set_tts(key, v))
            return sp

        def bind_line(key):
            inp = QLineEdit(cfg[key])
            inp.editingFinished.connect(lambda: self._set_tts(key, inp.text().strip()))
            return inp

        rules_panel = ui.Panel("Reglas", "ルール")
        rules = ui.FormGrid()
        self.cb_tts_enabled = bind_check("TTS activado", "enabled")
        self.cb_tts_enabled.toggled.connect(lambda _: self.update_deck_grid_states())
        rules.add_full(ui.inline(self.cb_tts_enabled, bind_check("Leer el nombre de usuario", "read_username"),
                                 spacing=24))
        rules.add_spacing(2)
        rules.add_row("Comando general", bind_line("default_command"))

        self.cmb_tts_default_voice = QComboBox()
        self.cmb_tts_default_voice.currentIndexChanged.connect(
            lambda _: self._set_tts("default_voice", self.cmb_tts_default_voice.currentData() or ""))
        rules.add_row("Voz por defecto", self.cmb_tts_default_voice)

        self.cmb_tts_output = QComboBox()
        self.cmb_tts_output.addItem("Predeterminada de Windows", "")
        self.cmb_tts_output.currentIndexChanged.connect(
            lambda _: self._set_tts("output", self.cmb_tts_output.currentData() or ""))
        rules.add_row("Salida de audio", self.cmb_tts_output)

        cmb_perm = QComboBox()
        cmb_perm.addItem("Todos", "all")
        cmb_perm.addItem("Solo subs, VIPs y mods", "subs")
        cmb_perm.addItem("Solo mods", "mods")
        perm_curr = cfg.get("permission", "all")
        if perm_curr in ("mods", "solo mods"):
            idx_perm = 2
        elif perm_curr in ("subs", "subs_vips_mods", "solo subs+vips+mods", "sub_vip_mod"):
            idx_perm = 1
        else:
            idx_perm = 0
        cmb_perm.setCurrentIndex(idx_perm)
        cmb_perm.currentIndexChanged.connect(lambda _: self._set_tts("permission", cmb_perm.currentData()))
        rules.add_row("Quién puede usarlo", cmb_perm)

        rules.add_row("Largo máximo", bind_spin("max_length", 0, 1000, " caracteres"))
        rules.add_row("Cooldown por usuario", bind_spin("cooldown", 0, 3600, " s"))
        rules.add_row("Máximo en cola", bind_spin("max_queue", 1, 200, " mensajes"))
        rules.add_row("Máx. por usuario", bind_spin("max_per_user", 1, 50, " mensajes"))

        plat_checks = []
        for key, name in (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")):
            cb = QCheckBox(name)
            cb.setChecked(cfg["platforms"].get(key, True))
            cb.toggled.connect(lambda v, k=key: (cfg["platforms"].__setitem__(k, v), self.schedule_settings_save()))
            plat_checks.append(cb)
        rules.add_row("Plataformas", ui.inline(*plat_checks, spacing=14))

        inp_reward = bind_line("kick_reward")
        inp_reward.setPlaceholderText("Título exacto del canje (vacío = desactivado)")
        rules.add_row("Canje de Kick", inp_reward)

        inp_banned = QLineEdit(", ".join(cfg["banned_words"]))
        inp_banned.setPlaceholderText("separadas por coma")
        inp_banned.editingFinished.connect(lambda: self._set_tts(
            "banned_words", [w.strip() for w in inp_banned.text().split(",") if w.strip()]))
        rules.add_row("Palabras prohibidas", inp_banned)

        inp_blocked = QLineEdit(", ".join(cfg.get("blocked_users", [])))
        inp_blocked.setPlaceholderText("separados por coma")
        inp_blocked.editingFinished.connect(lambda: self._set_tts(
            "blocked_users", [u.strip() for u in inp_blocked.text().split(",") if u.strip()]))
        rules.add_row("Usuarios bloqueados", inp_blocked)

        inp_mod_prefix = QLineEdit(cfg.get("mod_prefix", "!tts"))
        inp_mod_prefix.setPlaceholderText("ej.: !tts")
        inp_mod_prefix.editingFinished.connect(lambda: self._set_tts("mod_prefix", inp_mod_prefix.text().strip() or "!tts"))
        rules.add_row("Prefijo de comandos mods", inp_mod_prefix)

        # Los nombres de dispositivos de audio son larguísimos: que no estiren la columna
        for combo in (self.cmb_tts_default_voice, self.cmb_tts_output, cmb_perm):
            combo.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
            combo.setMinimumContentsLength(12)
        rules_panel.add(rules)

        alerts_panel = ui.Panel("Lectura de alertas", "通知の読み上げ")
        cb_alerts = QCheckBox("Leer las alertas del stream en voz alta")
        cb_alerts.setChecked(cfg.get("read_alerts", False))
        cb_alerts.toggled.connect(lambda v: (self._set_tts("read_alerts", v), self.update_deck_grid_states()))
        self.cb_tts_read_alerts = cb_alerts
        alerts_panel.add(cb_alerts)
        alerts_panel.add(ui.DocText("Plantillas por tipo de evento. Variables: `{user}`, `{amount}`, `{platform}`.",
                                    role="muted"))

        tmpl = ui.FormGrid()

        def add_tmpl_field(event_key, label_str):
            val = cfg.get("alert_templates", {}).get(event_key, "")
            inp = QLineEdit(val)
            def _save_tmpl():
                if "alert_templates" not in cfg:
                    cfg["alert_templates"] = {}
                cfg["alert_templates"][event_key] = inp.text().strip()
                self.schedule_settings_save()
            inp.editingFinished.connect(_save_tmpl)
            tmpl.add_row(label_str, inp)

        add_tmpl_field("follow", "Follow")
        add_tmpl_field("sub", "Sub")
        add_tmpl_field("resub", "Resub")
        add_tmpl_field("gift", "Regalo")
        add_tmpl_field("bits", "Bits")
        add_tmpl_field("donation", "Donación")
        add_tmpl_field("raid", "Raid")
        add_tmpl_field("other", "Otros")
        alerts_panel.add(tmpl)

        lay.addLayout(ui.columns([voices, voice_cfg, dictionary], [queue, rules_panel, alerts_panel]))
        return body

    def create_tts_viewer(self):
        body, lay = ui.page_body(scroll=False)
        self.tts_log_list = ui.log_list()
        panel = ui.Panel("Registro en vivo", "ログ", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.tts_log_list.clear),
        ])
        panel.add(self.tts_log_list, 1)
        lay.addWidget(panel, 1)
        return body

    def _set_tts(self, key, value):
        self.settings["tts"][key] = value
        self.schedule_settings_save()

    def on_tts_voices_changed(self, voices):
        cfg = self.settings["tts"]
        self.tts_voice_list.blockSignals(True)
        self.tts_voice_list.clear()
        for v in voices:
            label = short_voice_name(v["name"]) + ("  (32 bits)" if v["arch"] == "32" else "")
            item = QListWidgetItem(f"{label} — {cfg['voices'][v['name']]['command']}")
            item.setToolTip(v["name"])
            item.setData(Qt.UserRole, v["name"])
            item.setFlags(item.flags() | Qt.ItemIsUserCheckable)
            item.setCheckState(Qt.Checked if cfg["voices"][v["name"]]["enabled"] else Qt.Unchecked)
            self.tts_voice_list.addItem(item)
        self.tts_voice_list.blockSignals(False)
        if not voices:
            self.tts_voice_list.addItem("No se encontraron voces SAPI instaladas")

        self.cmb_tts_default_voice.blockSignals(True)
        self.cmb_tts_default_voice.clear()
        for v in voices:
            self.cmb_tts_default_voice.addItem(short_voice_name(v["name"]), v["name"])
        self.cmb_tts_default_voice.setCurrentIndex(max(0, self.cmb_tts_default_voice.findData(cfg["default_voice"])))
        self.cmb_tts_default_voice.blockSignals(False)
        self.schedule_settings_save()  # guarda los comandos por defecto de voces nuevas

    def on_tts_outputs_changed(self, outputs):
        self.cmb_tts_output.blockSignals(True)
        while self.cmb_tts_output.count() > 1:
            self.cmb_tts_output.removeItem(1)
        for name in outputs:
            self.cmb_tts_output.addItem(name, name)
        self.cmb_tts_output.setCurrentIndex(max(0, self.cmb_tts_output.findData(self.settings["tts"]["output"])))
        self.cmb_tts_output.blockSignals(False)

    def on_tts_voice_toggled(self, item):
        name = item.data(Qt.UserRole)
        if name:
            self.settings["tts"]["voices"][name]["enabled"] = item.checkState() == Qt.Checked
            self.schedule_settings_save()

    def on_tts_voice_selected(self, item, _previous=None):
        name = item.data(Qt.UserRole) if item else None
        self._tts_editing = name
        for w in self._tts_voice_editor:
            w.setEnabled(bool(name))
        if not name:
            return
        vcfg = self.settings["tts"]["voices"][name]
        self.lbl_tts_editing.setText(f"Editando: <b>{name}</b>")
        for w in (self.inp_tts_voice_cmd, self.sld_tts_volume, self.sld_tts_rate):
            w.blockSignals(True)
        self.inp_tts_voice_cmd.setText(vcfg["command"])
        self.sld_tts_volume.setValue(vcfg["volume"])
        self.sld_tts_rate.setValue(vcfg["rate"])
        for w in (self.inp_tts_voice_cmd, self.sld_tts_volume, self.sld_tts_rate):
            w.blockSignals(False)
        self.lbl_tts_volume.setText(str(vcfg['volume']))
        self.lbl_tts_rate.setText(str(vcfg['rate']))

    def on_tts_voice_edited(self, *_):
        name = getattr(self, '_tts_editing', None)
        if not name:
            return
        vcfg = self.settings["tts"]["voices"][name]
        cmd = self.inp_tts_voice_cmd.text().strip().lower()
        if cmd and not cmd.startswith("!"):
            cmd = "!" + cmd
        vcfg["command"] = cmd
        vcfg["volume"] = self.sld_tts_volume.value()
        vcfg["rate"] = self.sld_tts_rate.value()
        self.lbl_tts_volume.setText(str(vcfg['volume']))
        self.lbl_tts_rate.setText(str(vcfg['rate']))
        item = self.tts_voice_list.currentItem()
        if item:
            self.tts_voice_list.blockSignals(True)
            item.setText(f"{short_voice_name(name)} — {cmd}")
            self.tts_voice_list.blockSignals(False)
        self.schedule_settings_save()

    def test_tts_voice(self):
        name = getattr(self, '_tts_editing', None)
        text = self.inp_tts_test.text().strip()
        if name and text:
            self.tts_engine.speak_test(name, text)

    def on_tts_pause_toggled(self, paused):
        self.btn_tts_pause.setText("Reanudar" if paused else "Pausar")
        self.tts_engine.set_paused(paused)

    def on_tts_queue_changed(self, items):
        self.tts_queue_list.clear()
        for idx, text in enumerate(items):
            self.tts_queue_list.addItem(f"{idx + 1}. {text}")

    def on_tts_now_playing(self, text):
        self.tts_now.set_text(text)

    def append_tts_log(self, line):
        ui.append_log(self.tts_log_list, line, limit=500)

    # --- ALERTAS ---
    def create_alerts_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Qué es", "概要")
        doc.paragraph("Una fuente de navegador animada para OBS que muestra en pantalla los eventos en vivo "
                      "de Twitch, TikTok, Kick y YouTube.")
        doc.heading("Cómo se usa en OBS", "使い方")
        doc.steps([
            "Agregá una *Fuente de navegador* en tu escena de OBS.",
            "Pegá el link que aparece en el **Panel** de Alertas.",
            "Resolución recomendada: **1920×1080** (o el tamaño de tu lienzo).",
            "Tildá *Controlar audio a través de OBS* para escuchar los efectos de sonido.",
        ])
        doc.heading("Características", "特長")
        doc.bullets([
            "**Cola:** las alertas salen de a una, sin superponerse en pantalla.",
            "**Por tipo** (follow, sub, resub, regalo, bits, donación, raid y otros): mostrar u ocultar, "
            "sello, color, mensaje propio, sonido, imagen o GIF en lugar del sello, duración y mínimo.",
            "**Tarjeta:** papel o laca, animación, posición, tamaño, firma del canal y pie.",
            "**Mensaje del usuario:** lo que escribe en un resub, en los bits o en un Super Chat.",
            "**Regalos masivos de Twitch:** sale una sola alerta con el total, no una por sub.",
            "**Sincronización:** los cambios de la app llegan a OBS al instante, sin recargar.",
        ])
        doc.heading("Mensajes propios", "メッセージ")
        doc.paragraph("En **Personalización** podés escribir el mensaje de cada tipo con variables: "
                      "`{user}` (quién), `{amount}` (cantidad o monto), `{platform}` y `{message}` "
                      "(lo que escribió). Los sonidos e imágenes que elijas se copian a la carpeta del "
                      "overlay, así OBS los encuentra.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def create_alerts_dash(self):
        cfg = self.settings["alerts"]
        body, lay = ui.page_body()

        def save_alert_setting(key, val):
            cfg[key] = val
            self.schedule_settings_save()
            if sio.connected:
                sio.emit('update_alerts_config', cfg)

        def save_plat_toggle(pkey, val):
            cfg.setdefault("platforms", {})[pkey] = val
            self.schedule_settings_save()
            if sio.connected:
                sio.emit('update_alerts_config', cfg)

        # 1. Configuración general
        general = ui.Panel("Configuración general", "基本設定")
        form = ui.FormGrid()

        self.cb_alerts_enabled = QCheckBox("Overlay de alertas habilitado")
        self.cb_alerts_enabled.setChecked(bool(cfg.get("enabled", True)))
        self.cb_alerts_enabled.toggled.connect(lambda v: (
            save_alert_setting("enabled", v),
            self.deck_controller._notify_toggle_changed("alerts.enabled", v),
            self.update_deck_grid_states()
        ))
        form.add_full(self.cb_alerts_enabled)
        form.add_spacing(2)

        sp_duration = QSpinBox()
        sp_duration.setRange(2, 30)
        sp_duration.setSuffix(" s")
        sp_duration.setValue(int(cfg.get("duration", 5)))
        sp_duration.valueChanged.connect(lambda v: save_alert_setting("duration", v))
        form.add_row("Duración en pantalla", sp_duration)

        sld_vol = QSlider(Qt.Horizontal)
        sld_vol.setRange(0, 100)
        sld_vol.setValue(int(cfg.get("volume", 80)))
        lbl_vol_val = ui.label(f"{sld_vol.value()}%", "muted")
        lbl_vol_val.setFixedWidth(38)
        lbl_vol_val.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        sld_vol.valueChanged.connect(lambda v: (lbl_vol_val.setText(f"{v}%"), save_alert_setting("volume", v)))
        form.add_row("Volumen del sonido", ui.inline(sld_vol, lbl_vol_val, stretch_end=False))

        cb_sound = QCheckBox("Efectos de sonido habilitados")
        cb_sound.setChecked(bool(cfg.get("sound_enabled", True)))
        cb_sound.toggled.connect(lambda v: save_alert_setting("sound_enabled", v))
        form.add_full(cb_sound)

        general.add(form)
        general.add(ui.note("Qué tipos se muestran, sus mínimos, sonidos e imágenes: pestaña Personalización."))

        # 3. Plataformas
        plats = ui.Panel("Plataformas", "配信先")
        plat_checks = []
        for pkey, pname in (("twitch", "Twitch"), ("tiktok", "TikTok"), ("kick", "Kick"), ("youtube", "YouTube")):
            cb = QCheckBox(pname)
            cb.setChecked(bool(cfg.get("platforms", {}).get(pkey, True)))
            cb.toggled.connect(lambda v, k=pkey: save_plat_toggle(k, v))
            plat_checks.append(cb)
        plats.add(ui.inline(*plat_checks, spacing=18))

        # 4. Link para OBS
        obs = ui.Panel("Link para OBS", "OBS用URL")
        obs.add(self.obs_link("alerts"))
        obs.add(ui.note("Fuente de navegador en OBS (1920×1080)."))

        # Columna derecha: probar alerta y actividad
        test = ui.Panel("Probar alerta", "テスト送信")
        test_form = ui.FormGrid()
        self.cmb_test_type = QComboBox()
        self.cmb_test_type.addItem("Suscripción", "sub")
        self.cmb_test_type.addItem("Resub", "resub")
        self.cmb_test_type.addItem("Follow", "follow")
        self.cmb_test_type.addItem("Regalo", "gift")
        self.cmb_test_type.addItem("Bits", "bits")
        self.cmb_test_type.addItem("Donación (Super Chat)", "donation")
        self.cmb_test_type.addItem("Raid", "raid")
        self.cmb_test_type.addItem("Otro / canje", "other")
        test_form.add_row("Tipo de evento", self.cmb_test_type)

        self.cmb_test_plat = QComboBox()
        self.cmb_test_plat.addItem("Twitch", "twitch")
        self.cmb_test_plat.addItem("TikTok", "tiktok")
        self.cmb_test_plat.addItem("Kick", "kick")
        self.cmb_test_plat.addItem("YouTube", "youtube")
        test_form.add_row("Plataforma", self.cmb_test_plat)

        self.inp_test_user = QLineEdit("ViewerEstrella")
        test_form.add_row("Usuario", self.inp_test_user)

        self.sp_test_amount = QSpinBox()
        self.sp_test_amount.setRange(1, 10000)
        self.sp_test_amount.setValue(5)
        test_form.add_row("Cantidad", self.sp_test_amount)

        self.inp_test_msg = QLineEdit()
        self.inp_test_msg.setPlaceholderText("opcional: lo que escribió el usuario")
        test_form.add_row("Mensaje", self.inp_test_msg)
        test.add(test_form)
        test.add(ui.button_row(ui.button("Enviar alerta de prueba", "primary", on_click=self.trigger_test_alert),
                               align="right"))

        self.list_alerts_log = ui.log_list()
        self.list_alerts_log.setMinimumHeight(220)
        activity = ui.Panel("Actividad", "通知履歴", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_alerts_log.clear),
        ])
        activity.add(self.list_alerts_log, 1)

        lay.addLayout(ui.columns([general, plats, obs], [test, activity]))
        lay.addStretch(1)
        return body

    def trigger_test_alert(self):
        event = sample_event(
            self.cmb_test_type.currentData(), self.cmb_test_plat.currentData(),
            self.inp_test_user.text().strip() or "ViewerEstrella", self.sp_test_amount.value(),
            self.inp_test_msg.text().strip())
        if not self.alerts_ui.send_test(event):
            self.append_alert_log_text(
                f"{time.strftime('%H:%M:%S')}  {ui.MARK_ERROR}  Sin conexión con el servidor local: "
                "la alerta no se envió.")

    def append_alert_log(self, data, is_test=False):
        if not hasattr(self, 'list_alerts_log'):
            return
        tag = "TEST " if is_test else ""
        plat = str(data.get("platform", "")).upper()
        ev_type = str(data.get("type", "")).upper()
        user = data.get("username", "Alguien")
        title = data.get("title", "")
        line = f"{time.strftime('%H:%M:%S')}  {ui.MARK_OK}  {tag}{plat:<7} {ev_type:<6}  {user}: {title}"
        self.append_alert_log_text(line)

    def append_alert_log_text(self, text):
        if not hasattr(self, 'list_alerts_log'):
            return
        ui.append_log(self.list_alerts_log, text, limit=500)

    def create_alerts_viewer(self):
        body, lay = ui.page_body(scroll=False)
        lay.addWidget(ui.label("Así se ve el overlay en OBS. Probá una alerta desde el Panel.", "muted"))
        self.alerts_web_view = self.make_preview_view(autoplay=True)
        if sio.connected:
            self.alerts_web_view.setUrl(QUrl(obs_url("alerts")))
        lay.addWidget(self.preview_frame(self.alerts_web_view), 1)
        return body

    # --- AJUSTES ---
    def create_settings_page(self):
        body, lay = ui.page_body()

        profile = ui.Panel("Perfil de Kick", "プロフィール")
        profile.add(ui.label("Tu usuario de Kick: se usa para la foto y el nombre de la barra lateral.", "muted",
                             wrap=True))
        self.input_userid = QLineEdit()
        self.input_userid.setPlaceholderText("ej.: uplifto")
        saved_user = self.settings.get("kick_profile", "")
        if saved_user:
            self.input_userid.setText(saved_user)
            QTimer.singleShot(500, self.fetch_kick_profile)
        self.btn_search = ui.button("Buscar", "primary", on_click=self.fetch_kick_profile)
        self.input_userid.returnPressed.connect(self.fetch_kick_profile)
        profile.add(ui.inline(self.input_userid, self.btn_search, spacing=6, stretch_end=False))
        self.lbl_status = ui.status_text()
        profile.add(self.lbl_status)

        appearance = ui.Panel("Apariencia", "外観")
        appearance.add(ui.label("Claro: papel y tinta. Oscuro: laca negra y bermellón.", "muted", wrap=True))
        appearance.add(ui.inline(ui.field_label("Tema"), self.theme_selector()))

        backup = ui.Panel("Copia de seguridad", "バックアップ")
        backup.add(ui.label("Guarda en un .zip tus ajustes de todas las herramientas, los usuarios de cada "
                            "plataforma, los emotes de 7TV y los sonidos e imágenes propios de las alertas. "
                            "Sirve para no perderlos o para pasarlos a otra PC.", "muted", wrap=True))
        backup.add(ui.button_row(
            ui.button("Exportar…", "primary", on_click=self.export_settings_backup),
            ui.button("Importar…", on_click=self.import_settings_backup),
        ))
        self.lbl_backup_status = ui.status_text()
        backup.add(self.lbl_backup_status)
        backup.add(ui.note("La copia incluye la contraseña de OBS si la cargaste: guardala en un lugar "
                           "privado. Al importar, lo que había antes queda en _archive."))

        lay.addLayout(ui.columns([profile, appearance, backup], [self.create_ports_window()], stretches=[2, 3]))
        return body

    def export_settings_backup(self):
        name = f"streamer-hub-ajustes-{time.strftime('%Y%m%d')}.zip"
        path, _ = QFileDialog.getSaveFileName(self, "Exportar ajustes", os.path.join(os.path.expanduser("~"), name),
                                              "Copia de Streamer Hub (*.zip)")
        if not path:
            return
        try:
            files = export_backup(path, BASE_DIR, settings=self.settings)
        except OSError as e:
            ui.set_status_text(self.lbl_backup_status, "error", f"× No se pudo guardar la copia: {e}")
            return
        ui.set_status_text(self.lbl_backup_status, "ok",
                           f"○ Copia guardada ({len(files)} archivos): {os.path.basename(path)}")

    def import_settings_backup(self):
        path, _ = QFileDialog.getOpenFileName(self, "Importar ajustes", os.path.expanduser("~"),
                                              "Copia de Streamer Hub (*.zip)")
        if not path:
            return
        try:
            manifest = read_backup(path)
        except ValueError as e:
            ui.set_status_text(self.lbl_backup_status, "error", f"× {e}")
            return
        answer = QMessageBox.question(
            self, "Importar ajustes",
            f"Se van a reemplazar tus ajustes por los de la copia del {manifest.get('created', '?')} "
            f"({len(manifest['files'])} archivos).\n\nLo que tenés ahora queda guardado en la carpeta "
            "_archive. La app se va a cerrar para aplicarlos: después abrila de nuevo.")
        if answer != QMessageBox.Yes:
            return
        self._settings_save_timer.stop()
        try:
            import_backup(path, BASE_DIR)
        except (OSError, ValueError) as e:
            ui.set_status_text(self.lbl_backup_status, "error", f"× No se pudo importar: {e}")
            return
        self._settings_imported = True
        QMessageBox.information(self, "Ajustes importados", "Listo. Abrí la app de nuevo para usarlos.")
        self.close()

    def create_ports_window(self):
        """Un puerto por herramienta con fuente de navegador (las de backend/tools.json)."""
        panel = ui.Panel("Puertos locales", "ローカルポート")
        panel.add(ui.label("Cada herramienta usa su propio puerto local. Si cambiás uno, "
                           "actualizá también el link de esa fuente en OBS.", "muted", wrap=True))

        grid = QGridLayout()
        grid.setHorizontalSpacing(14)
        grid.setVerticalSpacing(8)
        grid.setColumnStretch(2, 1)
        self.port_spins = {}
        self.port_url_labels = {}
        for row, (tool_id, tool) in enumerate(TOOLS.items()):
            grid.addWidget(ui.field_label(tool['name']), row, 0)
            spin = QSpinBox()
            spin.setRange(1024, 65535)
            spin.setValue(PORTS[tool_id])
            spin.setMinimumWidth(96)
            self.port_spins[tool_id] = spin
            grid.addWidget(spin, row, 1)
            url_lbl = ui.label(obs_url(tool_id), "url", selectable=True)
            self.port_url_labels[tool_id] = url_lbl
            grid.addWidget(url_lbl, row, 2)
        panel.add(grid)

        panel.add(ui.button_row(
            ui.button("Guardar y reiniciar servidor", "primary", on_click=self.save_ports),
            ui.button("Restaurar predeterminados", on_click=self.reset_ports),
        ))

        self.lbl_ports_status = ui.status_text()
        panel.add(self.lbl_ports_status)
        return panel

    def reset_ports(self):
        for tool_id, spin in self.port_spins.items():
            spin.setValue(TOOLS[tool_id]["defaultPort"])

    def save_ports(self):
        new_ports = {tool_id: spin.value() for tool_id, spin in self.port_spins.items()}

        seen = {}
        for tool_id, port in new_ports.items():
            if port in seen:
                ui.set_status_text(self.lbl_ports_status, "error",
                    f"{TOOLS[tool_id]['name']} y {TOOLS[seen[port]]['name']} no pueden usar el mismo puerto ({port}).")
                return
            seen[port] = tool_id

        if new_ports == PORTS:
            ui.set_status_text(self.lbl_ports_status, "idle", "Los puertos no cambiaron.")
            return

        # Los puertos que ya usa nuestro servidor se liberan al reiniciarlo; el resto tiene que estar libre
        busy = [p for p in new_ports.values() if p not in PORTS.values() and not port_is_free(p)]
        if busy:
            ui.set_status_text(self.lbl_ports_status, "error",
                f"Otro programa está usando el puerto {', '.join(map(str, busy))}. Elegí otro.")
            return

        data = read_config()
        data["ports"] = new_ports
        write_config(data)
        PORTS.update(new_ports)

        for tool_id, fields in self.obs_link_fields.items():
            for field, path in fields:
                field.setText(tool_url(tool_id, path) if path else obs_url(tool_id))
        for tool_id, lbl in self.port_url_labels.items():
            lbl.setText(obs_url(tool_id))
        self.lbl_ports_summary.setText(self.ports_summary())

        ui.set_status_text(self.lbl_ports_status, "ok", "Puertos guardados. Reiniciando el servidor…")
        self.server.restart()

    def fetch_kick_profile(self):
        username = self.input_userid.text().strip()
        if not username:
            ui.set_status_text(self.lbl_status, "warn", "Ingresá un usuario.")
            return
        ui.set_status_text(self.lbl_status, "idle", f"Buscando a «{username}» en Kick…")
        self.btn_search.setEnabled(False)

        self.fetch_thread = KickFetchThread(username)
        self.fetch_thread.finished.connect(self.on_profile_fetched)
        self.fetch_thread.error.connect(self.on_profile_error)
        self.fetch_thread.start()

    def on_profile_fetched(self, data):
        self.btn_search.setEnabled(True)
        username = data.get('username', 'Desconocido')
        if username != 'Desconocido':
            self.settings["kick_profile"] = username
            self.schedule_settings_save()
        img_bytes = data.get('image_bytes', b'')

        self.lbl_name.setText(username)
        self.lbl_handle.setText(f"@{username.lower()}")
        self.avatar.set_initial(username)
        ui.set_status_text(self.lbl_status, "ok", f"Perfil de {username} vinculado.")

        pixmap = QPixmap()
        if img_bytes and pixmap.loadFromData(img_bytes):
            self.avatar.set_image(pixmap)
        else:
            self.avatar.set_image(None)

    def on_profile_error(self, err):
        self.btn_search.setEnabled(True)
        ui.set_status_text(self.lbl_status, "error", f"No se pudo buscar el perfil: {err}")

    # --- CONTROL DECK & OBS METHODS ---
    def on_deck_sound_feedback(self, toggle_id, state):
        if not self.settings.get("deck", {}).get("sound_feedback", False):
            return
        if sys.platform == "win32":
            try:
                import winsound
                freq = 900 if state else 450
                winsound.Beep(freq, 75)
            except Exception:
                pass

    def on_deck_toggle_synced(self, toggle_id, state):
        if toggle_id == "tts.enabled" and hasattr(self, "cb_tts_enabled"):
            self.cb_tts_enabled.blockSignals(True)
            self.cb_tts_enabled.setChecked(state)
            self.cb_tts_enabled.blockSignals(False)
        elif toggle_id == "alerts.enabled" and hasattr(self, "cb_alerts_enabled"):
            self.cb_alerts_enabled.blockSignals(True)
            self.cb_alerts_enabled.setChecked(state)
            self.cb_alerts_enabled.blockSignals(False)
        elif toggle_id == "videoshare.enabled" and hasattr(self, "cb_vs_enabled"):
            self.cb_vs_enabled.blockSignals(True)
            self.cb_vs_enabled.setChecked(state)
            self.cb_vs_enabled.blockSignals(False)
        elif toggle_id == "tts.read_alerts" and hasattr(self, "cb_tts_read_alerts"):
            self.cb_tts_read_alerts.blockSignals(True)
            self.cb_tts_read_alerts.setChecked(state)
            self.cb_tts_read_alerts.blockSignals(False)
        self.update_deck_grid_states()

    def update_deck_grid_states(self):
        self.refresh_tool_states()
        if not hasattr(self, "deck_btn_widgets"):
            return
        for btn_id, widget in self.deck_btn_widgets.items():
            state = self.deck_controller.get_button_state(btn_id)
            widget.update_view(state)

    def on_deck_button_clicked(self, button_id):
        self.deck_controller.execute_button(button_id)
        self.update_deck_grid_states()

    def on_deck_button_configure(self, button_id):
        buttons = self.settings.get("deck", {}).get("buttons", [])
        btn_data = next((b for b in buttons if b.get("id") == button_id), None)
        if not btn_data:
            return

        actions = self.deck_controller.registry.list_actions()
        dlg = DeckButtonDialog(
            button_data=btn_data,
            actions_list=actions,
            all_buttons=buttons,
            known_scenes=getattr(self, "known_scenes", []),
            known_sources_map=getattr(self, "known_sources_map", {}),
            known_inputs=getattr(self, "known_inputs", []),
            parent=self,
        )
        if dlg.exec() == QDialog.Accepted:
            for idx, b in enumerate(buttons):
                if b.get("id") == button_id:
                    buttons[idx] = dlg.button_data
                    break
            self.schedule_settings_save()
            warnings = self.deck_controller.reload_hotkeys()
            if warnings:
                for w in warnings:
                    self.append_deck_log(w, False)
            if button_id in self.deck_btn_widgets:
                self.deck_btn_widgets[button_id].button_data = dlg.button_data
                self.deck_btn_widgets[button_id].update_view(self.deck_controller.get_button_state(button_id))
            self.append_deck_log(f"Botón #{button_id + 1} actualizado", True)

    def append_deck_log(self, msg, ok=True):
        # Puede llamarse desde hilos del Deck: la señal lo pasa al hilo de la interfaz
        self.deck_log_requested.emit(str(msg), bool(ok))

    def _append_deck_log_now(self, msg, ok):
        if not hasattr(self, "list_deck_log"):
            return
        mark = ui.MARK_OK if ok else ui.MARK_ERROR
        ui.append_log(self.list_deck_log, f"{time.strftime('%H:%M:%S')}  {mark}  {msg}",
                      limit=100, newest_first=True)

    def on_obs_connection_changed(self, ok, msg):
        if ok:
            self.set_status("obs", "ok", "Conectado")
        else:
            self.set_status("obs", "idle", "Desconectado")
        self.append_deck_log(f"[OBS] {msg}", ok)

    def on_obs_data_refreshed(self, scenes, sources_map, inputs):
        self.known_scenes = scenes
        self.known_sources_map = sources_map
        self.known_inputs = inputs

        if hasattr(self, "list_obs_scenes"):
            self.list_obs_scenes.clear()
            for s in scenes:
                self.list_obs_scenes.addItem(s)

        if hasattr(self, "list_obs_inputs"):
            self.list_obs_inputs.clear()
            for i in inputs:
                self.list_obs_inputs.addItem(i)

    def create_deck_dash(self):
        body, lay = ui.page_body()

        top_bar = QHBoxLayout()
        top_bar.setSpacing(10)
        top_bar.addWidget(ui.field_label("OBS"))
        top_bar.addWidget(self.status_badge("obs"))
        top_bar.addWidget(ui.button("Reconectar", size="small", on_click=self.obs_worker.connect_now))
        top_bar.addStretch(1)
        cb_sound = QCheckBox("Aviso sonoro al alternar con hotkey")
        cb_sound.setChecked(bool(self.settings.get("deck", {}).get("sound_feedback", False)))
        cb_sound.toggled.connect(lambda v: (self.settings.setdefault("deck", {}).update({"sound_feedback": v}), self.schedule_settings_save()))
        top_bar.addWidget(cb_sound)
        lay.addLayout(top_bar)

        keys = ui.Panel("Botonera", "操作盤")
        grid_host = QWidget()
        grid_layout = QGridLayout(grid_host)
        grid_layout.setContentsMargins(0, 0, 0, 0)
        grid_layout.setSpacing(10)

        buttons_cfg = self.settings.get("deck", {}).get("buttons", [])
        self.deck_btn_widgets = {}

        for idx in range(12):
            b_data = next((b for b in buttons_cfg if b.get("id") == idx), None)
            if not b_data:
                b_data = {"id": idx, "label": f"Botón {idx + 1}", "action_id": "", "hotkey": "", "params": {}}
                buttons_cfg.append(b_data)

            w = DeckButtonWidget(idx, b_data)
            w.clicked.connect(self.on_deck_button_clicked)
            w.configure_requested.connect(self.on_deck_button_configure)
            self.deck_btn_widgets[idx] = w
            row = idx // 4
            col = idx % 4
            grid_layout.addWidget(w, row, col)
        keys.add(grid_host)
        keys.add(ui.note("Clic para ejecutar. Clic derecho (o el engranaje de la tecla) para elegir la acción "
                         "y la hotkey; las hotkeys funcionan aunque la app esté en segundo plano."))
        lay.addWidget(keys)

        self.list_deck_log = ui.log_list()
        self.list_deck_log.setMinimumHeight(130)
        log_panel = ui.Panel("Registro de acciones", "実行履歴", grow=True, actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_deck_log.clear),
        ])
        log_panel.add(self.list_deck_log, 1)
        lay.addWidget(log_panel, 1)
        self.update_deck_grid_states()
        return body

    def create_deck_obs_dash(self):
        body, lay = ui.page_body()

        conn = ui.Panel("Conexión WebSocket", "接続設定")
        form = ui.FormGrid()
        inp_host = QLineEdit(self.settings.get("obs_host", "localhost"))
        form.add_row("Host", inp_host)

        sp_port = QSpinBox()
        sp_port.setRange(1, 65535)
        sp_port.setValue(int(self.settings.get("obs_port", 4455)))
        form.add_row("Puerto", sp_port)

        inp_pwd = QLineEdit(self.settings.get("obs_password", ""))
        inp_pwd.setEchoMode(QLineEdit.Password)
        inp_pwd.setPlaceholderText("vacío si no tiene contraseña")
        form.add_row("Contraseña", inp_pwd)

        cb_auto = QCheckBox("Reconexión automática")
        cb_auto.setChecked(True)
        cb_auto.toggled.connect(lambda v: setattr(self.obs_worker, "auto_reconnect", v))
        form.add_row("", cb_auto)
        form.add_row("Estado", ui.inline(self.status_badge("obs")))
        conn.add(form)

        def save_and_conn():
            self.settings["obs_host"] = inp_host.text().strip() or "localhost"
            self.settings["obs_port"] = sp_port.value()
            self.settings["obs_password"] = inp_pwd.text()
            self.schedule_settings_save()
            self.obs_worker.connect_now()

        conn.add(ui.button_row(
            ui.button("Guardar y conectar", "primary", on_click=save_and_conn),
            ui.button("Desconectar", on_click=self.obs_worker.disconnect_now),
            ui.button("Refrescar datos", on_click=self.obs_worker.refresh_data),
        ))
        conn.add(ui.note("Habilitá el WebSocket en OBS: Herramientas → Ajustes del servidor WebSocket "
                         "(puerto predeterminado 4455, OBS 28 o posterior)."))

        scenes = ui.Panel("Escenas", "シーン")
        self.list_obs_scenes = QListWidget()
        self.list_obs_scenes.setMinimumHeight(150)
        for s in getattr(self, "known_scenes", []):
            self.list_obs_scenes.addItem(s)
        scenes.add(self.list_obs_scenes)

        inputs = ui.Panel("Fuentes de audio", "音声ソース")
        self.list_obs_inputs = QListWidget()
        self.list_obs_inputs.setMinimumHeight(150)
        for i in getattr(self, "known_inputs", []):
            self.list_obs_inputs.addItem(i)
        inputs.add(self.list_obs_inputs)

        lay.addLayout(ui.columns([conn], [scenes, inputs]))
        return body

    def create_deck_rules_dash(self):
        body, lay = ui.page_body()

        top_row = QHBoxLayout()
        top_row.addWidget(ui.label("Ejecutan una acción cuando llega un evento del stream (sub, raid, regalo…).",
                                   "muted"))
        top_row.addStretch(1)
        top_row.addWidget(ui.button("Nueva regla", "primary", on_click=self.add_new_rule))
        lay.addLayout(top_row)

        self.tbl_deck_rules = QTableWidget()
        self.tbl_deck_rules.setColumnCount(7)
        self.tbl_deck_rules.setHorizontalHeaderLabels([
            "Activa", "Nombre", "Evento", "Plataforma", "Mínimo", "Acción", ""
        ])
        self.tbl_deck_rules.verticalHeader().setVisible(False)
        self.tbl_deck_rules.verticalHeader().setDefaultSectionSize(40)
        self.tbl_deck_rules.setShowGrid(False)
        self.tbl_deck_rules.setSelectionBehavior(QAbstractItemView.SelectRows)
        self.tbl_deck_rules.setEditTriggers(QAbstractItemView.NoEditTriggers)
        self.tbl_deck_rules.horizontalHeader().setHighlightSections(False)
        self.tbl_deck_rules.horizontalHeader().setDefaultAlignment(Qt.AlignLeft | Qt.AlignVCenter)
        header = self.tbl_deck_rules.horizontalHeader()
        for col, mode in enumerate([QHeaderView.ResizeToContents, QHeaderView.Stretch, QHeaderView.ResizeToContents,
                                    QHeaderView.ResizeToContents, QHeaderView.ResizeToContents, QHeaderView.Stretch,
                                    QHeaderView.Fixed]):
            header.setSectionResizeMode(col, mode)

        self.lbl_rules_empty = ui.empty_state("Todavía no hay reglas. Creá una con «Nueva regla»: por ejemplo, "
                                              "cambiar de escena cuando llega una raid.")
        panel = ui.Panel("Reglas", "自動化ルール", grow=True)
        panel.add(self.lbl_rules_empty)
        panel.add(self.tbl_deck_rules, 1)
        lay.addWidget(panel, 1)

        self.refresh_rules_table()
        return body

    def refresh_rules_table(self):
        if not hasattr(self, "tbl_deck_rules"):
            return
        rules = self.settings.get("deck", {}).get("rules", [])
        self.tbl_deck_rules.setRowCount(len(rules))
        self.tbl_deck_rules.setVisible(bool(rules))
        self.lbl_rules_empty.setVisible(not rules)

        for row, r in enumerate(rules):
            cb_active = QCheckBox()
            cb_active.setChecked(bool(r.get("enabled", True)))
            cb_active.toggled.connect(lambda v, idx=row: self._toggle_rule(idx, v))
            cb_widget = QWidget()
            cb_layout = QHBoxLayout(cb_widget)
            cb_layout.addWidget(cb_active)
            cb_layout.setAlignment(Qt.AlignCenter)
            cb_layout.setContentsMargins(0, 0, 0, 0)
            self.tbl_deck_rules.setCellWidget(row, 0, cb_widget)

            min_amount = r.get("min_amount", 1)
            if isinstance(min_amount, (int, float)):
                min_amount = f"{min_amount:g}"
            self.tbl_deck_rules.setItem(row, 1, QTableWidgetItem(r.get("name", "")))
            self.tbl_deck_rules.setItem(row, 2, QTableWidgetItem(EVENT_NAMES.get(r.get("event_type", "any"), r.get("event_type", ""))))
            self.tbl_deck_rules.setItem(row, 3, QTableWidgetItem(PLATFORM_NAMES.get(r.get("platform", "any"), r.get("platform", ""))))
            self.tbl_deck_rules.setItem(row, 4, QTableWidgetItem(str(min_amount)))

            action_id = r.get("action_id", "")
            action = self.deck_controller.registry.get(action_id)
            action_desc = action.name if action else action_id
            scene = (r.get("action_params") or {}).get("scene_name")
            if scene:
                action_desc += f" → {scene}"
            if r.get("revert_delay", 0) > 0:
                action_desc += f" (revierte a los {r.get('revert_delay'):g} s)"
            self.tbl_deck_rules.setItem(row, 5, QTableWidgetItem(action_desc))

            op_widget = QWidget()
            op_layout = QHBoxLayout(op_widget)
            op_layout.setContentsMargins(6, 2, 6, 2)
            op_layout.setSpacing(4)
            for btn in (
                ui.button("Editar", size="small", on_click=lambda _=False, idx=row: self.edit_rule(idx)),
                ui.button("Probar", size="small", tooltip="Probar la regla ahora",
                          on_click=lambda _=False, idx=row: self.test_rule(idx)),
                ui.button("Borrar", "danger", "small", on_click=lambda _=False, idx=row: self.delete_rule(idx)),
            ):
                op_layout.addWidget(btn)
                btn.ensurePolished()
            self.tbl_deck_rules.setCellWidget(row, 6, op_widget)
            # Las columnas con widgets no se autoajustan: el ancho se fija a mano (+ relleno de la celda)
            self.tbl_deck_rules.setColumnWidth(6, op_widget.sizeHint().width() + 14)

    def _toggle_rule(self, idx, enabled):
        rules = self.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            rules[idx]["enabled"] = enabled
            self.schedule_settings_save()
            self.deck_controller.rule_engine.load_from_dicts(rules)

    def add_new_rule(self):
        actions = self.deck_controller.registry.list_actions()
        dlg = EventRuleDialog(None, actions_list=actions, known_scenes=getattr(self, "known_scenes", []), parent=self)
        if dlg.exec() == QDialog.Accepted:
            rules = self.settings.setdefault("deck", {}).setdefault("rules", [])
            rules.append(dlg.rule_data)
            self.schedule_settings_save()
            self.deck_controller.rule_engine.load_from_dicts(rules)
            self.refresh_rules_table()
            self.append_deck_log(f"Regla '{dlg.rule_data.get('name')}' añadida", True)

    def edit_rule(self, idx):
        rules = self.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            actions = self.deck_controller.registry.list_actions()
            dlg = EventRuleDialog(rules[idx], actions_list=actions, known_scenes=getattr(self, "known_scenes", []), parent=self)
            if dlg.exec() == QDialog.Accepted:
                rules[idx] = dlg.rule_data
                self.schedule_settings_save()
                self.deck_controller.rule_engine.load_from_dicts(rules)
                self.refresh_rules_table()
                self.append_deck_log(f"Regla '{dlg.rule_data.get('name')}' actualizada", True)

    def delete_rule(self, idx):
        rules = self.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            r_name = rules[idx].get("name", "Regla")
            del rules[idx]
            self.schedule_settings_save()
            self.deck_controller.rule_engine.load_from_dicts(rules)
            self.refresh_rules_table()
            self.append_deck_log(f"Regla '{r_name}' eliminada", True)

    def test_rule(self, idx):
        rules = self.settings.get("deck", {}).get("rules", [])
        if 0 <= idx < len(rules):
            r = rules[idx]
            test_ev = {
                "type": r.get("event_type", "sub") if r.get("event_type") != "any" else "sub",
                "platform": r.get("platform", "twitch") if r.get("platform") != "any" else "twitch",
                "amount": max(1, r.get("min_amount", 1)),
                "username": "UsuarioTest",
            }
            self.deck_controller.handle_stream_event(test_ev)


if __name__ == "__main__":
    app = QApplication(sys.argv)
    window = StreamerHub()
    window.show()
    sys.exit(app.exec())
