"""Streamer Hub: la ventana principal.

Arma la ventana (índice lateral, Inicio, barra de estado), crea los motores de cada herramienta y
conecta sus señales. Cada herramienta dibuja sus pestañas en su propio `*_ui.py` (clase XxxUI que
recibe esta ventana como `hub`); la base (servidor Node, Socket.IO, puertos) está en hub_server.py.
"""
import os
import sys
import threading

# El código de la app está en app/: esta carpeta queda solo con lo que se abre o se configura
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "app"))

from PySide6.QtCore import Qt, QEvent, QTimer, Signal, QUrl
from PySide6.QtGui import QAction, QColor, QDesktopServices, QIcon
from PySide6.QtWebEngineCore import QWebEngineSettings
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWidgets import (
    QApplication,
    QMainWindow,
    QWidget,
    QVBoxLayout,
    QHBoxLayout,
    QLabel,
    QStackedWidget,
    QFrame,
    QButtonGroup,
    QGridLayout,
    QStatusBar,
    QScrollArea,
    QMenu,
    QSystemTrayIcon,
)

from aichar import AiCharEngine
from aichar_mic import MicListener
from aichar_ui import AiCharUI
from alert_sources_ui import AlertSourcesUI
from alerts_ui import AlertsUI
from casino import CasinoEngine
from casino_ui import CasinoUI
from chat_mod_ui import ChatModUI
from chaos import ChaosEngine
from clip_library import ClipLibrary
from clipper import ClipperEngine
from clipper_ui import ClipperUI
from community import CommunityEngine
from community_ui import CommunityUI
from deck import DeckController, OBSController, GlobalHotKeyManager, DeckAction, ActionResult
from deck_ui import WinHotKeyFilter, OBSWorker, DeckUI
from emotes import EmoteLibrary, EmoteTracker
from emotes_ui import EmotesUI
from games_ui import GamesUI
from giveaway import Giveaway
from hub_server import (
    TOOLS,
    tool_url,
    platform_icon,
    PORTS,
    sio_signals,
    PLATFORMS,
    sio,
    waiting_html,
    ServerManager,
    obs_url,
)
from hub_server import read_config
from hub_settings import load_settings, save_settings
import hub_log
import requirements_check
from update_check import UpdateCheck, current_version
from tool_status import tool_status
from welcome_ui import WelcomeDialog
from kick_relay_client import KickRelay
from kickplays import KickPlaysEngine
from media import MediaWatcher, NowPlaying
from multichat_ui import MultiChatUI
from nowplaying_ui import NowPlayingUI
from points import PointsEngine
from rewards_ui import RewardsUI
from songs_ui import SongsUI
from settings_ui import SettingsUI
from summary_ui import SummaryUI
from subathon import SubathonEngine
from subathon_ui import SubathonUI
from tts import TtsEngine
from tts_neural_ui import NeuralVoicesUI
from tts_online_ui import OnlineVoicesUI
from tts_ui import TtsUI
from ui_theme import theme
from videoshare import VideoShareManager
from videoshare_ui import VideoShareUI
import ui_kit as ui


class LazyWebView(QWebEngineView):
    """Vista web que no carga nada hasta que se muestra por primera vez.

    La app arma ~10 vistas previas al abrir (una por pestaña de overlay); cada una trae su página de Chromium.
    Así `setUrl` y `setHtml` quedan guardados y recién se aplican al ver la pestaña (después se comporta normal)."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self._live = False
        self._pending = None

    def setUrl(self, url):
        if self._live:
            super().setUrl(url)
        else:
            self._pending = ("url", (url,))

    def setHtml(self, html, *args):
        if self._live:
            super().setHtml(html, *args)
        else:
            self._pending = ("html", (html, *args))

    def showEvent(self, event):
        super().showEvent(event)
        if not self._live:
            self._live = True
            if self._pending:
                kind, args = self._pending
                self._pending = None
                (super().setUrl if kind == "url" else super().setHtml)(*args)


class StreamerHub(QMainWindow):
    # Registro del Deck: los mensajes pueden llegar desde hilos (reversión de reglas)
    deck_log_requested = Signal(str, bool)

    def __init__(self):
        super().__init__()
        self.settings = load_settings()
        self.is_dark_mode = bool(self.settings.get("dark_mode", False))
        theme.text_scale = min(1.5, max(0.8, float(self.settings.get("text_scale", 1.0) or 1.0)))
        theme.apply("dark" if self.is_dark_mode else "light")

        self.setWindowTitle("Streamer Hub")
        self.resize(1240, 820)
        self.setMinimumSize(1080, 680)

        # --- Lógica MultiChat ---
        self.server = ServerManager(self)
        # Kick por el relay oficial, si hay sesión (si no, el servidor sigue con Pusher)
        self.kick_relay = KickRelay(self.settings["kick_relay"])
        self.server.set_kick_relay(self.kick_relay.url, self.kick_relay.session)

        self._init_registries()
        self._create_tool_uis()
        self._connect_server_signals()
        self._init_settings_saver()
        self._create_chat_engines()
        self._create_game_engines()
        self._create_overlay_engines()
        self._create_ai_characters()
        self._create_clipper()
        self._create_deck_and_obs()

        self.build_ui()
        self.clipper.restore(self.obs_controller)
        self.aichar_ui.restart_mic()
        self._start_services()

    def _init_registries(self):
        """Lo que las pantallas registran en la ventana (links, badges, páginas, índice)."""
        self.obs_link_fields = {}  # herramienta -> [CopyField] con su link para OBS
        self.status_badges = {}    # clave -> [StatusBadge] (servidor, plataformas, OBS, herramientas)
        self.problem_labels = []   # dónde se muestra por qué no conecta una plataforma
        self._platform_problems = []
        self._status_cache = {}
        self.tool_pages = {}       # clave -> ToolPage
        self.nav_items = {}        # clave -> NavItem
        self.theme_selectors = []

    def _create_tool_uis(self):
        """Interfaz de cada herramienta (__init__ conecta señales a sus métodos)."""
        self.multichat_ui = MultiChatUI(self)
        self.videoshare_ui = VideoShareUI(self)
        self.songs_ui = SongsUI(self)
        self.tts_ui = TtsUI(self)
        self.neural_voices_ui = NeuralVoicesUI(self)
        self.online_voices_ui = OnlineVoicesUI(self)
        self.settings_ui = SettingsUI(self)
        self.deck_ui = DeckUI(self)
        self.alerts_ui = AlertsUI(self)

    def _connect_server_signals(self):
        """Señales del servidor Node y de Socket.IO."""
        self.server.log_line.connect(self.multichat_ui.append_server_log)
        self.server.log_line.connect(hub_log.write)
        self.server.state_changed.connect(self.on_server_state)
        sio_signals.socket_state.connect(self.on_socket_state)
        sio_signals.status_updated.connect(self.multichat_ui.update_multichat_status)
        self.deck_log_requested.connect(self.deck_ui._append_deck_log_now)

    def _init_settings_saver(self):
        """Los ajustes se guardan medio segundo después del último cambio."""
        self._state_emit = {}
        self._settings_save_timer = QTimer(self)
        self._settings_save_timer.setSingleShot(True)
        self._settings_save_timer.setInterval(500)
        self._settings_save_timer.timeout.connect(lambda: save_settings(self.settings))

    def _create_chat_engines(self):
        """VideoShare, pedidos de canciones y Texto a voz."""
        self.videoshare = VideoShareManager(self.settings["videoshare"], sio, self)
        sio_signals.chat_received.connect(self.videoshare.handle_chat)
        sio_signals.video_ended.connect(self.videoshare.on_video_ended)
        # Canciones pedidas: otra cola con las mismas reglas, que solo suena
        self.songs = VideoShareManager(self.settings["songs"], sio, self, channel="music")
        self.videoshare.mix_settings = self.settings["songs"]
        sio_signals.chat_received.connect(self.songs.handle_chat)
        sio_signals.video_ended.connect(self.songs.on_video_ended)

        self.tts_engine = TtsEngine(self.settings["tts"], self)
        sio_signals.chat_received.connect(self.tts_engine.handle_chat)
        sio_signals.alert_received.connect(self.tts_engine.handle_alert)

    def _create_game_engines(self):
        """El chat juega: Chaos Mod (GTA SA y RDR2) y Kick Plays."""
        self.chaos = ChaosEngine(self.settings["games"]["chaos"], self)
        self.kickplays = KickPlaysEngine(self.settings["games"]["kickplays"], parent=self)
        sio_signals.chat_received.connect(self.chaos.handle_chat)
        sio_signals.alert_received.connect(self.chaos.handle_stream_event)
        self.chaos.state_changed.connect(lambda: self.emit_state_throttled("chaos_state", self.chaos.overlay_state))
        self.chaos.effect_fired.connect(lambda ev: self.emit_socket("chaos_effect", ev))
        sio_signals.chat_received.connect(self.kickplays.handle_chat)

    def _create_overlay_engines(self):
        """Emotes, Ahora suena, Casino, Votaciones y metas, Puntos, Sorteos y Extensible."""
        # --- Emotes (7TV, combos y lluvia) y Ahora suena ---
        self.preview_views = []    # (vista, herramienta): se recargan al reconectar el servidor
        self.emote_library = EmoteLibrary(self.settings["emotes"], self)
        self.emote_tracker = EmoteTracker(self.settings["emotes"], self.emote_library, self)
        sio_signals.chat_received.connect(self.emote_tracker.handle_chat)
        self.emote_tracker.combo.connect(lambda d: self.emit_socket("emote_combo", d))
        self.emote_tracker.rain.connect(lambda d: self.emit_socket("emote_rain", d))
        self.media_watcher = MediaWatcher(self)
        self.nowplaying = NowPlaying(self.settings["nowplaying"], self.media_watcher, self.emit_socket,
                                     self.videoshare, self, songs=self.songs)
        sio_signals.chat_received.connect(self.nowplaying.handle_chat)

        # --- Casino del chat (tragamonedas, ruleta y blackjack, sin puntos) ---
        self.casino = CasinoEngine(
            self.settings["games"]["casino"], self,
            emotes=lambda: [(n, i["url"]) for n, i in self.emote_library.emotes.items()])
        sio_signals.chat_received.connect(self.casino.handle_chat)
        self.casino.state_changed.connect(lambda _st: self.emit_state_throttled("casino_state", self.casino.state))

        # --- Votaciones y metas: encuestas, predicciones, metas y rankings ---
        self.community = CommunityEngine(self.settings["community"], self, save=self.schedule_settings_save,
                                         numbers_blocked=lambda: self.chaos.phase == "voting")
        sio_signals.chat_received.connect(self.community.handle_chat)

        # --- Puntos del canal y sorteos ---
        pts = self.settings["points"]
        self.points = PointsEngine(pts, parent=self,
                                   say=lambda text: pts.get("announce", True) and self.say_in_chat(text))
        sio_signals.chat_received.connect(self.points.handle_chat)
        sio_signals.alert_received.connect(self.points.handle_alert)
        self.community.prediction_hit.connect(
            lambda platform, user: self.points.enabled and self.points.add(platform, user, pts.get("prediction", 0)))
        self.casino.charge = lambda user, platform: self.points.spend(platform, user, pts.get("casino_cost", 0))
        self.casino.won.connect(lambda user: self.points.add_by_name(user, pts.get("casino_win", 0)))
        self.points.start_timer()
        gcfg = self.settings["giveaway"]
        self.giveaway = Giveaway(gcfg, self, charge=self.points.spend,
                                 say=lambda text: gcfg.get("announce", True) and self.say_in_chat(text))
        sio_signals.chat_received.connect(self.giveaway.handle_chat)
        sio_signals.alert_received.connect(self.community.handle_alert)
        self.community.state_changed.connect(
            lambda: self.emit_state_throttled("community_state", self.community.overlay_state))
        self.community.start_timer()

        # --- Extensible: contador del subathon que alargan los eventos del stream ---
        self.subathon = SubathonEngine(self.settings["subathon"], parent=self)
        sio_signals.alert_received.connect(self.subathon.handle_alert)
        sio_signals.chat_received.connect(self.subathon.handle_chat)
        self.subathon.changed.connect(lambda: self.emit_state_throttled("subathon_state", self.subathon.overlay_state))
        sio_signals.socket_state.connect(
            lambda ok: ok and self.emit_socket("subathon_state", self.subathon.overlay_state()))
        self.subathon.start_timer()

    def _create_ai_characters(self):
        """Personajes IA: leen el chat o te escuchan y contestan con voz en OBS."""
        self.aichar = AiCharEngine(self.settings["aichar"], self.tts_engine, self.emit_socket, self,
                                   streamer=lambda: self.settings.get("kick_profile", ""))
        sio_signals.chat_received.connect(self.aichar.handle_chat)
        sio_signals.alert_received.connect(self.aichar.handle_alert)
        sio_signals.aichar_done.connect(self.aichar.on_overlay_done)
        self.aichar_mic = MicListener(self.settings["aichar"]["mic"], self)
        self.aichar.speaking.connect(self.aichar_mic.set_muted)
        self.aichar.start_timer()

    def _create_clipper(self):
        """Clipper: clips de los mejores momentos (canales de Kick y tu stream)."""
        self.clip_library = ClipLibrary(self.settings["clipper"].get("folder"))
        self.clipper = ClipperEngine(self.settings["clipper"], self.clip_library, self,
                                     save=self.schedule_settings_save)
        sio_signals.chat_received.connect(self.clipper.handle_own_chat)
        sio_signals.alert_received.connect(self.clipper.handle_own_alert)
        self.chaos.effect_fired.connect(self.clipper.handle_chaos_effect)
        self.clipper.start_timer()

    def _create_deck_and_obs(self):
        """Control Deck, hotkeys globales y la conexión con OBS."""
        self.obs_controller = OBSController(
            host=self.settings.get("obs_host", "localhost"),
            port=int(self.settings.get("obs_port", 4455)),
            password=self.settings.get("obs_password", "")
        )
        self.hotkey_manager = GlobalHotKeyManager(on_trigger=self.deck_ui.on_deck_button_clicked)
        self.deck_controller = DeckController(
            self.settings,
            obs_client=self.obs_controller,
            hotkey_manager=self.hotkey_manager,
            tts_engine=self.tts_engine,
            videoshare_manager=self.videoshare,
            sio_client=sio,
            save_settings_callback=self.schedule_settings_save,
            log_callback=self.deck_ui.append_deck_log,
            toggle_feedback_callback=self.deck_ui.on_deck_sound_feedback,
        )
        self.deck_controller.add_sync_listener(self.deck_ui.on_deck_toggle_synced)
        # Los pasos encadenados de una tecla esperan con un QTimer: corren en el hilo de la interfaz
        self.deck_controller.schedule = lambda seconds, fn: QTimer.singleShot(int(seconds * 1000), fn)
        self.deck_controller.on_chain_step = self.deck_ui.update_deck_grid_states
        self.deck_ui.run_obs_in_background(self.deck_controller)
        self._register_game_actions()
        sio_signals.alert_received.connect(self.deck_controller.handle_stream_event)

        if sys.platform == "win32":
            self.native_hotkey_filter = WinHotKeyFilter(self.hotkey_manager)
            QApplication.instance().installNativeEventFilter(self.native_hotkey_filter)

        self.obs_worker = OBSWorker(
            self.obs_controller,
            lambda: (self.settings.get("obs_host", "localhost"), int(self.settings.get("obs_port", 4455)), self.settings.get("obs_password", ""))
        )
        self.obs_worker.signals.connection_changed.connect(self.deck_ui.on_obs_connection_changed)
        self.obs_worker.signals.data_refreshed.connect(self.deck_ui.on_obs_data_refreshed)

    def _start_services(self):
        """Hotkeys, OBS, servidor, avisos de versión y primeros pasos: lo que arranca al abrir."""
        # Registrar hotkeys iniciales
        hk_warnings = self.deck_controller.reload_hotkeys()
        if hk_warnings:
            for w in hk_warnings:
                self.deck_ui.append_deck_log(w, False)

        # Iniciar conexión con OBS en hilo
        self.obs_worker.start()

        self._connect_engines_to_screens()

        self.emote_library.refresh()
        if self.nowplaying.enabled:
            self.media_watcher.start()

        self.show_tool("home")
        self.multichat_ui.load_multichat_config()

        # El servidor arranca solo con la app; Socket.IO reintenta hasta que esté listo
        self.server.start()
        self.server.connect_socket()

        self.alert_sources_ui.sources.start()
        self.update_check = UpdateCheck(parent=self)
        self.update_check.found.connect(self.on_update_found)
        self.update_check.start()
        QTimer.singleShot(700, self.maybe_welcome)

    def _connect_engines_to_screens(self):
        """Lo que muestran las pantallas de VideoShare, Canciones, TTS y Alertas."""
        self.videoshare.queue_changed.connect(self.videoshare_ui.on_vs_queue_changed)
        self.videoshare.now_playing.connect(self.videoshare_ui.on_vs_now_playing)
        self.videoshare.log.connect(self.videoshare_ui.append_vs_log)
        self.videoshare.paused_changed.connect(self.videoshare_ui.on_vs_paused)
        self.songs.queue_changed.connect(self.songs_ui.on_queue_changed)
        self.songs.now_playing.connect(self.songs_ui.on_now_playing)
        self.songs.log.connect(self.songs_ui.append_log)
        self.songs.paused_changed.connect(self.songs_ui.on_paused)

        self.tts_engine.voices_changed.connect(self.tts_ui.on_tts_voices_changed)
        self.tts_engine.outputs_changed.connect(self.tts_ui.on_tts_outputs_changed)
        self.tts_engine.queue_changed.connect(self.tts_ui.on_tts_queue_changed)
        self.tts_engine.now_playing.connect(self.tts_ui.on_tts_now_playing)
        self.tts_engine.log.connect(self.tts_ui.append_tts_log)
        self.tts_engine.settings_updated.connect(self.schedule_settings_save)
        self.tts_engine.start()
        sio_signals.alert_received.connect(self.alerts_ui.append_alert_log)

    # --- BANDEJA ---
    def sync_tray(self):
        """Muestra el ícono de la bandeja si está activada (Ajustes → Inicio y bandeja)."""
        on = bool(self.settings.get("tray", False)) and QSystemTrayIcon.isSystemTrayAvailable()
        if on and getattr(self, "tray_icon", None) is None:
            self.tray_icon = QSystemTrayIcon(QIcon(ui.SealMark(64).grab()), self)
            self.tray_icon.setToolTip("Streamer Hub")
            menu = QMenu(self)
            act_open = QAction("Abrir Streamer Hub", self)
            act_open.triggered.connect(self.restore_from_tray)
            act_quit = QAction("Salir", self)
            act_quit.triggered.connect(self.close)
            menu.addAction(act_open)
            menu.addSeparator()
            menu.addAction(act_quit)
            self.tray_icon.setContextMenu(menu)
            self.tray_icon.activated.connect(lambda reason: reason in (
                QSystemTrayIcon.Trigger, QSystemTrayIcon.DoubleClick) and self.restore_from_tray())
        if getattr(self, "tray_icon", None) is not None:
            self.tray_icon.setVisible(on)
            if not on and not self.isVisible():
                self.restore_from_tray()
        return on

    def restore_from_tray(self):
        self.showNormal()
        self.raise_()
        self.activateWindow()

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == QEvent.WindowStateChange and self.isMinimized() and self.sync_tray():
            QTimer.singleShot(0, self.hide)     # a la bandeja: sale de la barra de tareas

    def start_shown(self, minimized=False):
        """Muestra la ventana al abrir: normal, minimizada o directo en la bandeja."""
        if not (minimized or self.settings.get("start_minimized", False)):
            self.show()
        elif not self.sync_tray():
            self.showMinimized()

    def maybe_welcome(self):
        """La primera vez, y solo si no hay ninguna cuenta cargada, abre los primeros pasos."""
        if self.settings.get("welcomed") or not self.isVisible():
            return
        self.settings["welcomed"] = True
        self.schedule_settings_save()
        config = read_config()
        if any(config.get(k) for k in ("kickUsername", "tiktokUsername", "twitchUsername", "youtubeId")):
            return
        WelcomeDialog(self).exec()

    def on_update_found(self, info):
        self._update_url = info.get("url", "")
        text = f"Versión {info.get('version', '')} disponible (tenés la {current_version() or 'anterior'})."
        if info.get("notes"):
            text += f" {info['notes']}"
        self.lbl_update.setText(text)
        self.btn_update.setVisible(self._update_url.startswith("https://"))
        self.update_panel.show()

    def say_in_chat(self, text):
        """Escribe en el chat de Kick con la cuenta conectada en MultiChat → Escribir y moderar (si hay)."""
        mod = getattr(self, "chat_mod_ui", None)
        if mod is None or not mod.account.connected or not mod.broadcaster_id:
            return

        def job():
            try:
                mod.account.send(mod.broadcaster_id, text)
            except Exception as e:  # noqa: BLE001 - un aviso que no sale no tiene que romper nada
                hub_log.write(f"[Kick] No se pudo escribir en el chat: {e}")
        threading.Thread(target=job, daemon=True, name="kick-say").start()

    def schedule_settings_save(self):
        self._settings_save_timer.start()

    def closeEvent(self, event):
        # Tras importar una copia no se guardan los ajustes en memoria: pisarían los importados
        if not getattr(self.settings_ui, "_settings_imported", False):
            save_settings(self.settings)
        if getattr(self, "tray_icon", None) is not None:
            self.tray_icon.hide()
        if hasattr(self, 'deck_ui'):
            self.deck_ui.stop_obs_thread()
        if hasattr(self, 'deck_controller'):
            self.deck_controller.shutdown()
        if hasattr(self, 'native_hotkey_filter'):
            try:
                QApplication.instance().removeNativeEventFilter(self.native_hotkey_filter)
            except Exception:  # noqa: BLE001, S110 - al cerrar la app: si ya no estaba, no importa
                pass
        if hasattr(self, 'obs_worker'):
            self.obs_worker.disconnect_now()
        self.tts_engine.shutdown()
        self.aichar.shutdown()
        self.aichar_mic.stop()
        self.clipper.shutdown()
        self.clipper_ui.shutdown()
        self.alert_sources_ui.sources.shutdown()
        self.points.save()
        self.kickplays.release_all()
        self.chaos.stop()
        self.media_watcher.stop()
        self.server.stop()
        try:
            sio.shutdown()  # corta también los reintentos de conexión pendientes
        except Exception:  # noqa: BLE001, S110 - al cerrar la app: si ya estaba cerrado, no importa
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

    def platform_problems_label(self):
        """Texto que explica por qué no conecta cada plataforma (vacío si todo anda)."""
        lbl = ui.status_text()
        lbl.setWordWrap(True)
        lbl.setMinimumWidth(10)
        self.problem_labels.append(lbl)
        self._paint_problems(lbl)
        return lbl

    def show_platform_problems(self, problems):
        self._platform_problems = list(problems)
        for lbl in self.problem_labels:
            self._paint_problems(lbl)

    def _paint_problems(self, lbl):
        lines = self._platform_problems
        ui.set_status_text(lbl, "warn" if lines else "idle", "\n".join(f"△ {line}" for line in lines))
        lbl.setVisible(bool(lines))

    def refresh_tool_states(self):
        for key, section in (("tts.enabled", "tts"), ("alerts.enabled", "alerts"), ("videoshare.enabled", "videoshare"),
                             ("emotes.enabled", "emotes"), ("nowplaying.enabled", "nowplaying"),
                             ("community.enabled", "community"), ("aichar.enabled", "aichar")):
            self.set_status(key, *tool_status(section, self.settings, sio.connected))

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
            except Exception as e:  # noqa: BLE001 - socket que se cayó justo: se anota y sigue
                hub_log.write(f"[Hub] No se pudo mandar '{event}' al servidor: {type(e).__name__}: {e}")

    STATE_EMIT_MS = 200   # como mucho 5 envíos por segundo de cada estado de overlay

    def emit_state_throttled(self, event, getter):
        """Como emit_socket para los estados de overlay, pero juntando ráfagas (votos, ticks): el primero sale
        enseguida y los siguientes se funden en un solo envío con el estado más reciente (`getter`)."""
        slot = self._state_emit.get(event)
        if slot is None:
            timer = QTimer(self)
            timer.setSingleShot(True)
            timer.setInterval(self.STATE_EMIT_MS)
            slot = self._state_emit[event] = {"timer": timer, "pending": False, "getter": getter}
            timer.timeout.connect(lambda e=event: self._flush_state(e))
        slot["getter"] = getter
        if slot["timer"].isActive():
            slot["pending"] = True
            return
        self.emit_socket(event, getter())
        slot["timer"].start()

    def _flush_state(self, event):
        slot = self._state_emit[event]
        if slot["pending"]:
            slot["pending"] = False
            self.emit_socket(event, slot["getter"]())
            slot["timer"].start()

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
        reg.register(DeckAction(
            id="chat.send", name="Chat: Escribir un mensaje (Kick)", category="Chat",
            action_type="trigger", handler=lambda **p: self._deck_say(p.get("text", ""))))
        reg.register(DeckAction(
            id="subathon.pause", name="Extensible: Pausar / Reanudar", category="Extensible",
            action_type="toggle", handler=lambda **p: self._deck_subathon_pause(),
            get_state=lambda: self.subathon.state == "running"))
        reg.register(DeckAction(
            id="subathon.add5", name="Extensible: Sumar 5 minutos", category="Extensible",
            action_type="trigger", handler=lambda **p: self._deck_subathon_add()))
        reg.register(DeckAction(
            id="aichar.enabled", name="Personajes IA: On/Off", category="Personajes IA",
            action_type="toggle", handler=lambda **p: self._deck_aichar(),
            get_state=lambda: self.aichar.enabled))
        reg.register(DeckAction(
            id="aichar.push", name="Personajes IA: Pulsar para hablar", category="Personajes IA",
            action_type="toggle", handler=lambda **p: self._deck_aichar_push(),
            get_state=lambda: self.aichar_mic.state == "recording"))
        reg.register(DeckAction(
            id="aichar.stop", name="Personajes IA: Callar", category="Personajes IA",
            action_type="trigger", handler=lambda **p: self._deck_aichar_stop()))

    def _deck_aichar(self):
        self.aichar.set_enabled(not self.aichar.enabled)
        self.schedule_settings_save()
        self.refresh_tool_states()
        if hasattr(self, "aichar_ui"):
            self.aichar_ui.sync_enabled()
        return ActionResult(True, f"Personajes IA {'ACTIVADOS' if self.aichar.enabled else 'APAGADOS'}", True,
                            self.aichar.enabled)

    def _deck_aichar_push(self):
        if self.aichar_mic.mode != "push":
            return ActionResult(False, "Personajes IA: elegí «Pulsar para hablar» en el Panel", True, False)
        recording = self.aichar_mic.toggle_push()
        return ActionResult(True, "Personajes IA: grabando" if recording else "Personajes IA: enviado",
                            True, recording)

    def _deck_aichar_stop(self):
        self.aichar.stop()
        return ActionResult(True, "Personajes IA: silencio")

    def _deck_subathon_pause(self):
        if not self.subathon.active:
            return ActionResult(False, "Extensible: primero tocá «Empezar» en la app")
        self.subathon.toggle_pause()
        running = self.subathon.state == "running"
        return ActionResult(True, f"Extensible {'CORRIENDO' if running else 'EN PAUSA'}", True, running)

    def _deck_subathon_add(self):
        if self.subathon.add(300, "Control Deck", manual=True):
            return ActionResult(True, "Extensible: +5 min")
        return ActionResult(False, "Extensible: primero tocá «Empezar» en la app")

    def _deck_say(self, text):
        text = str(text or "").strip()
        mod = getattr(self, "chat_mod_ui", None)
        if not text:
            return ActionResult(False, "Chat: el mensaje está vacío")
        if mod is None or not mod.account.connected:
            return ActionResult(False, "Chat: conectá la cuenta de Kick en MultiChat → Escribir y moderar")
        if not mod.broadcaster_id:
            return ActionResult(False, "Chat: todavía no conectó el chat de Kick")
        self.say_in_chat(text)
        return ActionResult(True, f"Chat: «{text[:40]}»")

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
            return ActionResult(False, "Kick Plays: primero elegí la ventana del juego en Kick Plays")
        self.kickplays.set_enabled(new)
        self.games_ui.sync_enabled()
        self.schedule_settings_save()
        return ActionResult(True, f"Kick Plays {'ACTIVADO' if new else 'DESACTIVADO'}", True, new)

    def _deck_chaos(self):
        if self.chaos.running:
            self.chaos.stop()
        elif not self.chaos.start():
            return ActionResult(False, "Chaos: no se pudo iniciar (mirá el historial en Chaos Mod)", True, False)
        self.games_ui.refresh_chaos()
        return ActionResult(True, f"Chaos {'INICIADO' if self.chaos.running else 'DETENIDO'}", True,
                            self.chaos.running)

    def _deck_rapid_fire(self):
        if self.chaos.trigger_rapid_fire():
            return ActionResult(True, "Chaos: fuego rápido")
        return ActionResult(False, "Chaos: el fuego rápido solo arranca durante una votación")

    def update_deck_grid_states(self):
        """Atajo: otras pestañas avisan que cambió algo que se ve en las teclas del Deck."""
        self.deck_ui.update_deck_grid_states()

    def obs_link(self, tool_id, path=None):
        """Link para OBS de una herramienta, con botón Copiar; se actualiza solo al cambiar el puerto.
        `path` elige otra página de la misma herramienta (Votaciones y metas tiene tres fuentes)."""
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
        self.chat_mod_ui = ChatModUI(self)
        self.alert_sources_ui = AlertSourcesUI(self)
        self.rewards_ui = RewardsUI(self)
        self.summary_ui = SummaryUI(self)
        self.subathon_ui = SubathonUI(self)
        self.aichar_ui = AiCharUI(self)

        tools = self._tool_specs()

        # Los textos sueltos de la lista son rótulos de sección del índice: van antes de su primera herramienta
        self.nav_sections = {}
        section = None
        for entry in tools:
            if isinstance(entry, str):
                section = entry
            elif section:
                self.nav_sections[entry[0]] = section
                section = None
        tools = [entry for entry in tools if not isinstance(entry, str)]
        self.tool_numbers = {key: (number, title, nav_text) for key, number, title, nav_text, *_ in tools}
        for key, number, title, nav_text, desc, tabs, single, help_page, side in tools:
            page = ui.ToolPage(number, title, desc,
                               tabs=[(text, build()) for text, build in tabs] if tabs else None,
                               page=single() if single else None,
                               help=help_page() if help_page else None,
                               side=side() if side else None)
            self.tool_pages[key] = page
            self.pages.addWidget(page)

        # Indicadores a la derecha del título de cada herramienta
        self.tool_pages["multichat"].header.add_right(self.status_badge("server"))
        self.tool_pages["videoshare"].header.add_right(self.status_badge("videoshare.enabled"))
        self.tool_pages["tts"].header.add_right(self.status_badge("tts.enabled"))
        self.tool_pages["alerts"].header.add_right(self.status_badge("alerts.enabled"))
        self.tool_pages["chaos"].header.add_right(self.status_badge("chaos.game"))
        self.tool_pages["emotes"].header.add_right(self.status_badge("emotes.enabled"))
        self.tool_pages["nowplaying"].header.add_right(self.status_badge("nowplaying.enabled"))
        self.tool_pages["community"].header.add_right(self.status_badge("community.enabled"))
        self.tool_pages["clipper"].header.add_right(self.status_badge("clipper"))
        self.tool_pages["subathon"].header.add_right(self.status_badge("subathon"))
        self.tool_pages["aichar"].header.add_right(self.status_badge("aichar.enabled"))

        root.addWidget(self.build_sidebar())
        root.addWidget(self.pages, 1)
        self.build_status_bar()

    def _tool_specs(self):
        # (clave, número, título, texto del índice, descripción, pestañas o None, página única o None,
        #  ayuda o None, vista previa lateral o None). Los textos sueltos son rótulos de sección del índice.
        return [
            ("home", "00", "Inicio", "Inicio",
             "Estado general del hub y accesos a cada herramienta.",
             None, self.create_home_page, None, None),
            "En vivo",
            ("multichat", "01", "Chat", "Chat",
             "Une los chats de Kick, TikTok, Twitch y YouTube; el overlay MultiChat los muestra en OBS.",
             [("Panel", self.multichat_ui.create_multichat_dash), ("Chat en vivo", self.multichat_ui.create_multichat_viewer),
              ("Escribir y moderar", self.chat_mod_ui.create_page)], None,
             self.multichat_ui.create_multichat_info, None),
            ("tts", "02", "Texto a voz", "TTS",
             "Lee en voz alta el chat, los canjes y las alertas, con una cola que se puede moderar.",
             [("Panel", self.tts_ui.create_tts_dash), ("Registro", self.tts_ui.create_tts_viewer)], None,
             self.tts_ui.create_tts_info, None),
            ("deck", "03", "Control Deck", "Control Deck",
             "Botonera estilo Stream Deck con hotkeys globales, control de OBS y automatizaciones.",
             [("Botonera", self.deck_ui.create_deck_dash), ("Conexión OBS", self.deck_ui.create_deck_obs_dash),
              ("Reglas por evento", self.deck_ui.create_deck_rules_dash)], None, None, None),
            ("aichar", "04", "Personajes IA", "Personajes IA",
             "Personajes con personalidad propia que leen el chat o te escuchan y hablan en OBS con Gemini u OpenAI.",
             [("Panel", self.aichar_ui.create_page), ("Personajes", self.aichar_ui.create_characters_page),
              ("IA y chat", self.aichar_ui.create_ai_page)], None,
             self.aichar_ui.create_info_page, self.aichar_ui.create_preview_page),
            "En pantalla",
            ("alerts", "05", "Alertas", "Alertas",
             "Overlay animado de follows, subs, regalos, bits, donaciones y raids, con estilo propio por tipo.",
             [("Panel", self.alerts_ui.create_alerts_dash), ("Personalización", self.alerts_ui.create_custom_page),
              ("Importar", self.alert_sources_ui.create_page)], None,
             self.alerts_ui.create_alerts_info, self.alerts_ui.create_alerts_viewer),
            ("videoshare", "06", "VideoShare", "VideoShare",
             "Tus viewers comparten videos de YouTube y TikTok desde el chat.",
             [("Panel", self.videoshare_ui.create_videoshare_dash), ("Configuración", self.videoshare_ui.create_videoshare_config),
              ("Canciones", self.songs_ui.create_page),
              ("Reproductor", self.videoshare_ui.create_videoshare_viewer)], None,
             self.videoshare_ui.create_videoshare_info, None),
            ("emotes", "07", "Emotes", "Emotes",
             "Emotes de 7TV para el chat y efectos en pantalla: combos y lluvia de emotes.",
             [("Panel", self.emotes_ui.create_effects_page), ("Emotes 7TV", self.emotes_ui.create_library_page)], None,
             self.emotes_ui.create_info_page, self.emotes_ui.create_preview_page),
            ("nowplaying", "08", "Ahora suena", "Ahora suena",
             "Muestra en OBS lo que suena en Spotify, YouTube u otro reproductor de Windows.",
             None, self.nowplaying_ui.create_page,
             self.nowplaying_ui.create_info_page, self.nowplaying_ui.create_preview_page),
            ("community", "09", "Votaciones y metas", "Votaciones y metas",
             "Encuestas, predicciones, metas y rankings del chat, en pantalla.",
             [("Votaciones", self.community_ui.create_votes_page), ("Metas", self.community_ui.create_goals_page),
              ("Ranking", self.community_ui.create_board_page),
              ("Pantalla", self.community_ui.create_display_page)], None,
             self.community_ui.create_info_page, None),
            ("subathon", "10", "Extensible", "Extensible",
             "Contador del stream extensible: arranca con un tiempo base y lo alargan follows, subs, raids y canjes.",
             [("Panel", self.subathon_ui.create_dash_page), ("Tiempos", self.subathon_ui.create_times_page),
              ("Pantalla", self.subathon_ui.create_display_page)], None,
             self.subathon_ui.create_info_page, self.subathon_ui.create_preview_page),
            "El chat juega",
            ("chaos", "11", "Chaos Mod", "Chaos Mod",
             "El chat vota efectos en GTA San Andreas y Red Dead Redemption 2.",
             [("Ronda", self.games_ui.create_chaos_page), ("Reglas", self.games_ui.create_rules_page),
              ("Efectos", self.games_ui.create_effects_page), ("Pantalla", self.games_ui.create_display_page)], None,
             self.games_ui.create_info_page, None),
            ("kickplays", "12", "Kick Plays", "Kick Plays",
             "El chat juega: cada comando aprieta teclas en el juego, en anarquía o democracia.",
             None, self.games_ui.create_kickplays_page, self.games_ui.create_kickplays_info, None),
            ("points", "13", "Puntos del chat", "Puntos del chat",
             "Puntos propios del canal, el casino y los sorteos.",
             [("Puntos", self.rewards_ui.create_points_page), ("Casino", self.casino_ui.create_page),
              ("Sorteos", self.rewards_ui.create_giveaway_page)], None,
             self.rewards_ui.create_info_page, None),
            "Después del directo",
            ("clipper", "14", "Clipper", "Clipper",
             "Corta los mejores momentos de directos y VODs de Kick, los edita para TikTok, Shorts o Reels "
             "y los sube a YouTube.",
             [("En vivo", self.clipper_ui.create_live_page), ("VODs", self.clipper_ui.create_vod_page),
              ("Clips", self.clipper_ui.create_library_page), ("Editor", self.clipper_ui.create_editor_page),
              ("Preferencias", self.clipper_ui.create_settings_page)], None,
             self.clipper_ui.create_info_page, None),
            ("summary", "15", "Resumen", "Resumen",
             "Lo que pasó en el directo: mensajes, eventos y los que más escribieron.",
             None, self.summary_ui.create_page, None, None),
            ("settings", "16", "Ajustes", "Ajustes",
             "Perfil de Kick, apariencia, copia de seguridad, puertos y fuentes para OBS.",
             None, self.settings_ui.create_settings_page, None, None),
        ]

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
        title = QLabel("Streamer Hub")
        title.setObjectName("brandTitle")
        sub = QLabel("de Uplifto")
        sub.setObjectName("brandSub")
        names.addWidget(title)
        names.addWidget(sub)
        brand.addLayout(names, 1)
        lay.addLayout(brand)
        lay.addSpacing(12)

        # El índice va en un scroll por si la ventana queda más baja que la lista
        nav = QWidget()
        nav.setObjectName("navList")
        nav_lay = QVBoxLayout(nav)
        nav_lay.setContentsMargins(0, 0, 0, 0)
        nav_lay.setSpacing(0)
        self.nav_group = QButtonGroup(self)
        self.nav_group.setExclusive(True)
        for key, (number, _title, nav_text) in self.tool_numbers.items():
            if key in self.nav_sections:
                nav_lay.addSpacing(9)
                nav_lay.addWidget(self._nav_section(self.nav_sections[key]))
                nav_lay.addSpacing(2)
            item = ui.NavItem(number, nav_text)
            item.clicked.connect(lambda _=False, k=key: self.show_tool(k))
            self.nav_group.addButton(item)
            self.nav_items[key] = item
            if key == "settings":
                nav_lay.addSpacing(8)
                nav_lay.addWidget(self._nav_separator())
                nav_lay.addSpacing(8)
            nav_lay.addWidget(item)
        nav_lay.addStretch(1)
        self.nav_scroll = QScrollArea()
        self.nav_scroll.setObjectName("navScroll")
        self.nav_scroll.setWidget(nav)
        self.nav_scroll.setWidgetResizable(True)
        self.nav_scroll.setFrameShape(QFrame.NoFrame)
        self.nav_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        lay.addWidget(self.nav_scroll, 1)

        lay.addWidget(self._nav_separator())
        profile = QHBoxLayout()
        profile.setContentsMargins(18, 10, 14, 10)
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
    def _nav_section(text):
        holder = QWidget()
        hl = QHBoxLayout(holder)
        hl.setContentsMargins(18, 0, 18, 0)
        hl.addWidget(ui.caption(text))
        return holder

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
        # El micrófono de Personajes IA se ve desde cualquier pantalla mientras está abierto
        self.mic_badge = self.status_badge("aichar_mic", plain=True, label="Micrófono IA")
        self.mic_badge.hide()
        hl.addWidget(self.mic_badge)
        bar.addWidget(holder)
        self.lbl_ports_summary = QLabel(self.ports_summary())
        self.lbl_ports_summary.setContentsMargins(0, 0, 14, 0)
        bar.addPermanentWidget(self.lbl_ports_summary)
        self.setStatusBar(bar)

    def show_tool(self, key, tab=None):
        page = self.tool_pages[key]
        self.pages.setCurrentWidget(page)
        self.nav_items[key].setChecked(True)
        if self.nav_scroll.isVisible():
            self.nav_scroll.ensureWidgetVisible(self.nav_items[key], 0, 0)
        if tab is not None and page.tabs is not None:
            page.tabs.setCurrentIndex(tab)

    def make_preview_view(self, autoplay=False):
        view = LazyWebView()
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

        self.update_panel = ui.Panel("Hay una versión nueva")
        self.lbl_update = ui.label("", wrap=True)
        self.btn_update = ui.button("Abrir la descarga", "primary",
                                    on_click=lambda: QDesktopServices.openUrl(QUrl(self._update_url)))
        self.update_panel.add(self.lbl_update)
        self.update_panel.add(ui.button_row(self.btn_update))
        self.update_panel.hide()
        lay.addWidget(self.update_panel)

        status = ui.Panel("Estado general")
        status.add(self.status_rows(
            [("server", "Servidor local", None)]
            + [(key, name, icon) for key, name, icon in PLATFORMS]
            + [("obs", "OBS Studio", None)]
        ))
        status.add(self.platform_problems_label())

        needs = ui.Panel("Requisitos")
        rows = QVBoxLayout()
        rows.setSpacing(7)
        items = requirements_check.check()
        for item in items:
            row = QHBoxLayout()
            row.addWidget(ui.label(item["name"]))
            row.addStretch(1)
            badge = ui.StatusBadge()
            badge.set_state(item["state"], item["text"])
            row.addWidget(badge)
            rows.addLayout(row)
        needs.add(rows)
        for item in requirements_check.problems(items):
            needs.add(ui.note(item["fix"]))
        for item in requirements_check.problems(items):
            hub_log.write(f"[App] Requisito: {item['name']} — {item['text']}")

        lay.addLayout(ui.columns([status], [needs]))

        # Tarjetas de las herramientas, agrupadas como en el índice lateral
        descriptions = {
            "multichat": ("Chat unificado de Kick, TikTok, Twitch y YouTube.", "server"),
            "tts": ("Lectura en voz alta del chat, los canjes y las alertas.", "tts.enabled"),
            "deck": ("Botonera con hotkeys globales y control de OBS.", None),
            "aichar": ("Personajes con IA que leen el chat, te escuchan y hablan en OBS.", "aichar.enabled"),
            "alerts": ("Overlay animado de los eventos del stream.", "alerts.enabled"),
            "videoshare": ("Videos de YouTube y TikTok pedidos desde el chat.", "videoshare.enabled"),
            "emotes": ("Emotes de 7TV, combos y lluvia de emotes en pantalla.", "emotes.enabled"),
            "nowplaying": ("Lo que suena en Spotify o YouTube, en OBS.", "nowplaying.enabled"),
            "community": ("Encuestas, predicciones, metas y rankings del chat.", "community.enabled"),
            "subathon": ("Contador del extensible: follows, subs, raids y canjes suman tiempo.", "subathon"),
            "chaos": ("El chat vota efectos en GTA San Andreas y RDR2.", "chaos.game"),
            "kickplays": ("Los comandos del chat aprietan teclas en el juego.", None),
            "points": ("Puntos del canal, casino y sorteos.", None),
            "clipper": ("Clips de los mejores momentos de directos y VODs, con editor.", "clipper"),
            "summary": ("Mensajes, eventos y los que más escribieron en el directo.", None),
        }
        cards = None
        i = 0
        for key, (desc, badge_key) in descriptions.items():
            if key in self.nav_sections:
                lay.addSpacing(4)
                lay.addWidget(ui.caption(self.nav_sections[key]))
                cards = QGridLayout()
                cards.setSpacing(ui.GAP)
                for c in range(3):
                    cards.setColumnStretch(c, 1)
                lay.addLayout(cards)
                i = 0
            number, title, _nav = self.tool_numbers[key]
            badge = self.status_badge(badge_key) if badge_key else None
            card = ui.ToolCard(number, title, desc, badge)
            card.clicked.connect(lambda k=key: self.show_tool(k))
            cards.addWidget(card, i // 3, i % 3)
            i += 1
        lay.addStretch(1)
        return body


    def on_server_state(self, state):
        text, st = {
            "starting": ("Iniciando…", "warn"),
            "running": ("Activo", "ok"),
            "stopped": ("Detenido", "idle"),
            "error": ("Error", "error"),
        }[state]
        self.set_status("server", st, text)

    def on_socket_state(self, connected):
        self.refresh_tool_states()   # las que se ven en OBS dependen del servidor
        if connected:
            # El servidor (re)arrancó: recargar las vistas que muestran el chat
            for view in (getattr(self.multichat_ui, 'web_chat_view', None), getattr(self.multichat_ui, 'floating_web_view', None)):
                if view is not None:
                    view.setUrl(QUrl(obs_url("multichat")))
            if hasattr(self.videoshare_ui, 'vs_web_view'):
                self.videoshare_ui.vs_web_view.setUrl(QUrl(obs_url("videoshare") + "?preview=1"))
            if hasattr(self.alerts_ui, 'alerts_web_view'):
                self.alerts_ui.alerts_web_view.setUrl(QUrl(obs_url("alerts")))
            for view, tool, path in self.preview_views:
                view.setUrl(QUrl(tool_url(tool, path) + "?preview=1"))
            # El servidor arrancó de cero: no tiene el último estado de "Ahora suena"
            self.nowplaying.resend()
            self.emit_socket("casino_state", self.casino.state())
            self.emit_socket("chaos_state", self.chaos.overlay_state())
            self.emit_socket("community_state", self.community.overlay_state())
            self.aichar.send_state()
        else:
            self.multichat_ui.update_multichat_status({p: False for p in ("kick", "tiktok", "twitch", "youtube")})


if __name__ == "__main__":
    hub_log.start(current_version())
    app = QApplication(sys.argv)
    window = StreamerHub()
    window.sync_tray()
    window.start_shown(minimized="--minimized" in sys.argv)
    sys.exit(app.exec())
