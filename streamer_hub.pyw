import sys
import os
import json
import socket
import subprocess
import threading
import socketio
from PySide6.QtWidgets import (
    QApplication, QMainWindow, QWidget, QVBoxLayout, QHBoxLayout,
    QLabel, QLineEdit, QPushButton, QStackedWidget, QFrame,
    QGridLayout, QCheckBox, QListWidget, QListWidgetItem, QSlider,
    QSizePolicy, QPlainTextEdit, QComboBox, QSpinBox, QScrollArea
)
from PySide6.QtCore import Qt, QTimer, QProcess, Signal, QObject, QThread, QUrl
from PySide6.QtGui import QFont
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest, QNetworkReply
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWebEngineCore import QWebEngineSettings

from hub_settings import load_settings, save_settings
from tts import TtsEngine, short_voice_name
from videoshare import VideoShareManager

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
    return f"http://localhost:{PORTS[tool_id]}{path}"

def obs_url(tool_id):
    return tool_url(tool_id, TOOLS[tool_id]["obsPath"])

def port_is_free(port):
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        try:
            s.bind(("", port))
            return True
        except OSError:
            return False

WAITING_HTML = """
<body style="background:#2a2a2a;color:#f8e4c8;font-family:'Comic Sans MS',sans-serif;
             display:flex;align-items:center;justify-content:center;height:100vh;margin:0">
  <h2>⏳ Esperando al servidor...</h2>
</body>
"""

# --- SOCKET.IO SIGNALS ---
class SocketSignals(QObject):
    status_updated = Signal(dict)
    chat_received = Signal(dict)
    socket_state = Signal(bool)
    video_ended = Signal(dict)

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

def get_stylesheet(is_dark=False):
    if is_dark:
        bg_main = "#2a2734"
        bg_sidebar = "#1e1c26"
        bg_window = "#312e3d"
        text_color = "#e0e0e0"
        text_dim = "#aaaaaa"
        border = "#111111"
        btn_base = "#454157"
        btn_hover = "#57526b"
        btn_active = "#c46c24"
        c_orange = "#b45c14"
        c_red = "#982c1c"
        c_blue = "#3c6494"
        c_pink = "#885070"
    else:
        bg_main = "#d8a0c0"
        bg_sidebar = "#f8e4c8"
        bg_window = "#f8e4c8"
        text_color = "#2a2a2a"
        text_dim = "#666666"
        border = "#2a2a2a"
        btn_base = "#f8e4c8"
        btn_hover = "#fcdab4"
        btn_active = "#f4b46c"
        c_orange = "#f48c44"
        c_red = "#e84c3c"
        c_blue = "#7cb4f4"
        c_pink = "#d8a0c0"

    return f"""
    QWidget {{
        font-family: "Comic Sans MS", "Comic Neue", cursive, sans-serif;
        font-size: 14px;
        color: {text_color};
    }}
    QMainWindow {{ background-color: {bg_main}; }}
    #sidebar {{ background-color: {bg_sidebar}; border-right: 2px solid {border}; }}
    #profileName {{ font-size: 16px; font-weight: bold; color: {text_color}; }}
    #profileHandle {{ color: {text_dim}; font-size: 12px; }}

    QPushButton.sidebar-category {{
        background-color: transparent; color: {text_color}; text-align: left;
        padding: 8px 10px; border: none; font-weight: bold; font-size: 15px; margin-top: 5px;
    }}
    QPushButton.sidebar-category:hover {{ background-color: {btn_hover}; border: 2px solid {border}; }}

    QPushButton.sidebar-subbtn {{
        background-color: transparent; color: {text_dim}; text-align: left;
        padding: 6px 15px; border: none; font-size: 14px; margin-left: 20px; border-left: 2px solid {text_dim};
    }}
    QPushButton.sidebar-subbtn:hover {{ color: {text_color}; background-color: {btn_hover}; border-left: 2px solid {c_orange}; }}
    QPushButton.sidebar-subbtn:checked {{ color: #2a2a2a; background-color: {c_orange}; border: 2px solid {border}; font-weight: bold; }}

    QPushButton.sidebar-btn {{
        background-color: transparent; color: {text_color}; text-align: left;
        padding: 10px 15px; border: 2px solid transparent; font-weight: bold; font-size: 15px;
    }}
    QPushButton.sidebar-btn:hover {{ background-color: {btn_hover}; border: 2px solid {border}; }}
    QPushButton.sidebar-btn:checked {{ background-color: {c_orange}; color: #2a2a2a; border: 2px solid {border}; }}

    #retroWindow {{ background-color: {bg_window}; border: 2px solid {border}; margin-top: 5px; margin-bottom: 5px; }}
    #retroTitleBar {{ border-bottom: 2px solid {border}; }}
    #retroTitleBar.orange {{ background-color: {c_orange}; }}
    #retroTitleBar.red {{ background-color: {c_red}; }}
    #retroTitleBar.blue {{ background-color: {c_blue}; }}
    #retroTitleBar.pink {{ background-color: {c_pink}; }}
    #retroTitleText {{ font-size: 15px; font-weight: bold; color: #2a2a2a; }}
    #retroControlBtn {{ background-color: {bg_window}; border: 2px solid {border}; font-weight: bold; font-size: 12px; padding: 0px; color: {text_color}; }}
    #retroControlBtn:hover {{ background-color: {c_red}; color: #fff; }}
    #retroContent {{ background-color: transparent; }}

    QLineEdit {{ background-color: {"#222" if is_dark else "#fff"}; color: {"#fff" if is_dark else "#000"}; border: 2px solid {border}; padding: 8px; font-size: 14px; }}
    QLineEdit:focus {{ background-color: {"#333" if is_dark else "#fffde7"}; }}
    QPushButton.primary-btn {{ background-color: {c_orange}; color: #2a2a2a; border: 2px solid {border}; padding: 8px 16px; font-weight: bold; font-size: 14px; }}
    QPushButton.primary-btn:hover {{ background-color: {btn_hover}; }}
    QPushButton.primary-btn:pressed {{ background-color: {btn_active}; padding: 10px 14px 6px 18px; }}

    QSpinBox {{ background-color: {"#222" if is_dark else "#fff"}; color: {"#fff" if is_dark else "#000"}; border: 2px solid {border}; padding: 8px; font-size: 14px; }}
    QSpinBox:focus {{ background-color: {"#333" if is_dark else "#fffde7"}; }}
    QSpinBox::up-button, QSpinBox::down-button {{ width: 0px; height: 0px; border: none; background: transparent; }}
    
    QListWidget {{ background-color: {"#222" if is_dark else "#fff"}; border: 2px solid {border}; outline: none; }}
    QListWidget::item {{ border-bottom: 1px solid {border}; padding: 8px; }}
    QListWidget::item:selected {{ background-color: {c_orange}; color: #2a2a2a; }}
    
    #chatViewer {{ background-color: {"#111" if is_dark else "#fdf5e6"}; border: 3px solid {border}; font-size: 16px; }}
    #chatViewer::item {{ border-bottom: 1px dashed {text_dim}; padding: 10px; }}
    
    QCheckBox::indicator {{ width: 18px; height: 18px; border: 2px solid {border}; background: {"#222" if is_dark else "#fff"}; }}
    QCheckBox::indicator:checked {{ background: {c_orange}; }}

    QComboBox, QSpinBox {{ background-color: {"#222" if is_dark else "#fff"}; color: {"#fff" if is_dark else "#000"}; border: 2px solid {border}; padding: 6px; font-size: 14px; }}
    QComboBox QAbstractItemView {{ background-color: {"#222" if is_dark else "#fff"}; color: {"#fff" if is_dark else "#000"}; selection-background-color: {c_orange}; selection-color: #2a2a2a; }}
    QScrollArea, #scrollPage {{ background: transparent; border: none; }}
    #ttsNowPlaying {{ background-color: {"#222" if is_dark else "#fff"}; border: 2px dashed {border}; padding: 8px; font-weight: bold; }}

    #serverConsole {{ background-color: #1a1a1a; color: #c8f8c8; border: 2px solid {border}; font-family: Consolas, monospace; font-size: 12px; }}
    """

STATUS_BADGE_STYLE = "background-color: {bg}; padding: 4px 10px; border: 1px solid #2a2a2a; border-radius: 12px; font-size: 12px; color: black; font-weight: {weight};"

def set_status_badge(label, text, color="red"):
    bg = {"green": "#a8e6cf", "yellow": "#fce38a", "red": "#f8c8c8"}[color]
    label.setText(text)
    label.setStyleSheet(STATUS_BADGE_STYLE.format(bg=bg, weight="bold" if color == "green" else "normal"))

def create_retro_window(title_text, content_layout, color_class="orange"):
    window = QFrame()
    window.setObjectName("retroWindow")
    window.setSizePolicy(QSizePolicy.Preferred, QSizePolicy.Maximum)
    main_layout = QVBoxLayout(window)
    main_layout.setContentsMargins(0, 0, 0, 0)
    main_layout.setSpacing(0)
    
    title_bar = QFrame()
    title_bar.setObjectName("retroTitleBar")
    title_bar.setProperty("class", color_class)
    title_layout = QHBoxLayout(title_bar)
    title_layout.setContentsMargins(10, 6, 10, 6)
    
    lbl_title = QLabel(title_text)
    lbl_title.setObjectName("retroTitleText")
    
    controls = QFrame()
    controls_layout = QHBoxLayout(controls)
    controls_layout.setContentsMargins(0, 0, 0, 0)
    controls_layout.setSpacing(4)
    btn_min = QPushButton("-")
    btn_min.setObjectName("retroControlBtn")
    btn_min.setFixedSize(22, 22)
    btn_close = QPushButton("X")
    btn_close.setObjectName("retroControlBtn")
    btn_close.setFixedSize(22, 22)
    controls_layout.addWidget(btn_min)
    controls_layout.addWidget(btn_close)
    
    title_layout.addWidget(lbl_title)
    title_layout.addStretch()
    title_layout.addWidget(controls)
    
    main_layout.addWidget(title_bar)
    
    content_area = QWidget()
    content_area.setObjectName("retroContent")
    wrapper_layout = QVBoxLayout(content_area)
    wrapper_layout.setContentsMargins(15, 15, 15, 15)
    
    if isinstance(content_layout, QWidget):
        wrapper_layout.addWidget(content_layout)
    else:
        wrapper_layout.addLayout(content_layout)
    main_layout.addWidget(content_area)
    return window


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
                # Con una función como URL, cada reintento usa el puerto actual (puede cambiar en Settings)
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
    def __init__(self):
        super().__init__()
        self.is_dark_mode = False # Se sobreescribe abajo
        # Se carga más abajo después de load_settings, pero para la UI inicial:
        self.setWindowTitle("MultiChat de Uplifto")
        self.resize(1200, 800)
        
        self.central_widget = QWidget()
        self.setCentralWidget(self.central_widget)
        self.main_layout = QHBoxLayout(self.central_widget)
        self.main_layout.setContentsMargins(0, 0, 0, 0)
        self.main_layout.setSpacing(0)
        
        self.stacked_widget = QStackedWidget()
        self.nav_buttons = []
        
        # --- Lógica MultiChat ---
        self.server = ServerManager(self)

        # UI Elements for Multichat status
        self.mc_status_labels = {}
        self.mc_inputs = {}
        self.obs_link_fields = {}  # herramienta -> QLineEdit con su link para OBS

        # Conectar señales del servidor y de Socket.IO
        self.server.log_line.connect(self.append_server_log)
        self.server.state_changed.connect(self.on_server_state)
        sio_signals.socket_state.connect(self.on_socket_state)
        sio_signals.status_updated.connect(self.update_multichat_status)
        
        # --- Ajustes de la app, VideoShare y TTS ---
        self.settings = load_settings()
        self.is_dark_mode = self.settings.get("dark_mode", False)
        if self.is_dark_mode:
            self.setStyleSheet(get_stylesheet(True))
            # También cambiar texto del botón si existe (se crea después, así que lo dejamos que se cree bien)
        self._settings_save_timer = QTimer(self)
        self._settings_save_timer.setSingleShot(True)
        self._settings_save_timer.setInterval(500)
        self._settings_save_timer.timeout.connect(lambda: save_settings(self.settings))

        self.videoshare = VideoShareManager(self.settings["videoshare"], sio, self)
        sio_signals.chat_received.connect(self.videoshare.handle_chat)
        sio_signals.video_ended.connect(self.videoshare.on_video_ended)

        self.tts_engine = TtsEngine(self.settings["tts"], self)
        sio_signals.chat_received.connect(self.tts_engine.handle_chat)

        self.setup_sidebar()

        self.videoshare.queue_changed.connect(self.on_vs_queue_changed)
        self.videoshare.now_playing.connect(self.on_vs_now_playing)
        self.videoshare.log.connect(self.append_vs_log)

        self.tts_engine.voices_changed.connect(self.on_tts_voices_changed)
        self.tts_engine.outputs_changed.connect(self.on_tts_outputs_changed)
        self.tts_engine.queue_changed.connect(self.on_tts_queue_changed)
        self.tts_engine.now_playing.connect(self.on_tts_now_playing)
        self.tts_engine.log.connect(self.append_tts_log)
        self.tts_engine.start()
        
        main_area = QWidget()
        main_area_layout = QVBoxLayout(main_area)
        main_area_layout.setContentsMargins(30, 30, 30, 30)
        main_area_layout.addWidget(self.stacked_widget)
        self.main_layout.addWidget(main_area)
        
        self.apply_theme()
        self.btn_home.setChecked(True)
        self.switch_page(0, self.btn_home)
        
        self.load_multichat_config()

        # El servidor arranca solo con la app; Socket.IO reintenta hasta que esté listo
        self.server.start()
        self.server.connect_socket()

    def schedule_settings_save(self):
        self._settings_save_timer.start()

    def closeEvent(self, event):
        save_settings(self.settings)
        self.tts_engine.shutdown()
        self.server.stop()
        try:
            sio.shutdown()  # corta también los reintentos de conexión pendientes
        except Exception:
            pass
        event.accept()

    def apply_theme(self):
        self.setStyleSheet(get_stylesheet(self.is_dark_mode))
        self.style().unpolish(self)
        self.style().polish(self)

    def toggle_theme(self):
        self.is_dark_mode = not self.is_dark_mode
        self.apply_theme()

    def setup_sidebar(self):
        self.sidebar = QFrame()
        self.sidebar.setObjectName("sidebar")
        self.sidebar.setFixedWidth(240)
        
        self.sidebar_layout = QVBoxLayout(self.sidebar)
        self.sidebar_layout.setContentsMargins(15, 30, 15, 30)
        self.sidebar_layout.setSpacing(0)
        
        profile_widget = QWidget()
        profile_layout = QHBoxLayout(profile_widget)
        profile_layout.setContentsMargins(5, 0, 5, 0)
        
        self.lbl_avatar = QLabel()
        self.lbl_avatar.setFixedSize(40, 40)
        self.lbl_avatar.setStyleSheet("background-color: #d8a0c0; border: 2px solid #2a2a2a; border-radius: 20px;")
        
        names_layout = QVBoxLayout()
        self.lbl_name = QLabel("No Configurado")
        self.lbl_name.setObjectName("profileName")
        self.lbl_handle = QLabel("@usuario")
        self.lbl_handle.setObjectName("profileHandle")
        names_layout.addWidget(self.lbl_name)
        names_layout.addWidget(self.lbl_handle)
        
        profile_layout.addWidget(self.lbl_avatar)
        profile_layout.addLayout(names_layout)
        profile_layout.addStretch()
        
        self.sidebar_layout.addWidget(profile_widget)
        self.sidebar_layout.addSpacing(30)
        
        self.btn_home = QPushButton("🏠 Home")
        self.btn_home.setProperty("class", "sidebar-btn")
        self.btn_home.setCheckable(True)
        self.btn_home.clicked.connect(lambda _, i=0, b=self.btn_home: self.switch_page(i, b))
        self.sidebar_layout.addWidget(self.btn_home)
        self.nav_buttons.append(self.btn_home)
        
        page_idx = 0
        self.stacked_widget.addWidget(self.create_home_page())
        
        def add_category(icon, name, subpages):
            nonlocal page_idx
            btn_cat = QPushButton(f"{icon} {name}")
            btn_cat.setProperty("class", "sidebar-category")
            self.sidebar_layout.addWidget(btn_cat)
            
            sub_container = QWidget()
            sub_layout = QVBoxLayout(sub_container)
            sub_layout.setContentsMargins(0, 0, 0, 0)
            sub_layout.setSpacing(0)
            
            btn_cat.clicked.connect(lambda _, c=sub_container: c.setVisible(not c.isVisible()))
            
            for sub_name, widget_builder in subpages:
                page_idx += 1
                self.stacked_widget.addWidget(widget_builder())
                btn_sub = QPushButton(sub_name)
                btn_sub.setProperty("class", "sidebar-subbtn")
                btn_sub.setCheckable(True)
                btn_sub.clicked.connect(lambda _, i=page_idx, b=btn_sub: self.switch_page(i, b))
                sub_layout.addWidget(btn_sub)
                self.nav_buttons.append(btn_sub)
                
            self.sidebar_layout.addWidget(sub_container)
            sub_container.setVisible(False)

        add_category("💬", "MultiChat", [
            ("Info / Qué es", self.create_multichat_info),
            ("Dashboard", self.create_multichat_dash),
            ("Chat en Vivo", self.create_multichat_viewer)
        ])
        
        add_category("📺", "VideoShare", [
            ("Info / Qué es", self.create_videoshare_info),
            ("Dashboard", self.create_videoshare_dash),
            ("Reproductor", self.create_videoshare_viewer)
        ])
        
        add_category("🗣️", "Text-to-Speech", [
            ("Info / Qué es", self.create_tts_info),
            ("Dashboard", self.create_tts_dash),
            ("Logs en vivo", self.create_tts_viewer)
        ])

        self.sidebar_layout.addSpacing(20)
        
        page_idx += 1
        self.btn_settings = QPushButton("⚙️ Settings")
        self.btn_settings.setProperty("class", "sidebar-btn")
        self.btn_settings.setCheckable(True)
        self.btn_settings.clicked.connect(lambda _, i=page_idx, b=self.btn_settings: self.switch_page(i, b))
        self.sidebar_layout.addWidget(self.btn_settings)
        self.nav_buttons.append(self.btn_settings)
        self.stacked_widget.addWidget(self.create_settings_page())
        
        self.sidebar_layout.addStretch()
        
        btn_theme = QPushButton("🌓 Toggle Dark Mode")
        btn_theme.setProperty("class", "primary-btn")
        btn_theme.clicked.connect(self.toggle_theme)
        self.sidebar_layout.addWidget(btn_theme)
        
        self.main_layout.addWidget(self.sidebar)

    def switch_page(self, index, active_btn):
        self.stacked_widget.setCurrentIndex(index)
        for btn in self.nav_buttons:
            btn.setChecked(False)
        active_btn.setChecked(True)

    def create_page_wrapper(self, title, description=None, align_top=True):
        page = QWidget()
        layout = QVBoxLayout(page)
        if align_top:
            layout.setAlignment(Qt.AlignTop)
        
        lbl_title = QLabel(title)
        lbl_title.setStyleSheet("font-size: 28px; font-weight: bold; margin-bottom: 5px;")
        layout.addWidget(lbl_title)
        
        if description:
            lbl_desc = QLabel(description)
            lbl_desc.setStyleSheet("font-size: 15px; margin-bottom: 15px;")
            layout.addWidget(lbl_desc)
            
        return page, layout

    def create_home_page(self):
        page = QWidget()
        layout = QVBoxLayout(page)
        layout.setAlignment(Qt.AlignTop | Qt.AlignHCenter)
        layout.addSpacing(50)
        lbl_title = QLabel("MultiChat de Uplifto")
        lbl_title.setStyleSheet("font-size: 38px; font-weight: bold; margin-bottom: 10px;")
        lbl_title.setAlignment(Qt.AlignCenter)
        layout.addWidget(lbl_title)
        lbl_subtitle = QLabel("Panel de Control y Estado de Conexiones")
        lbl_subtitle.setStyleSheet("font-size: 16px;")
        lbl_subtitle.setAlignment(Qt.AlignCenter)
        layout.addWidget(lbl_subtitle)
        return page

    # --- MULTICHAT LOGIC ---
    def load_multichat_config(self):
        data = read_config()
        self.mc_inputs['kick'].setText(data.get("kickUsername", ""))
        self.mc_inputs['tiktok'].setText(data.get("tiktokUsername", ""))
        self.mc_inputs['twitch'].setText(data.get("twitchUsername", ""))
        self.mc_inputs['youtube'].setText(data.get("youtubeId", ""))

    def save_and_connect_multichat(self):
        data = read_config()
        data["kickUsername"] = self.mc_inputs['kick'].text().strip()
        data["tiktokUsername"] = self.mc_inputs['tiktok'].text().strip()
        data["twitchUsername"] = self.mc_inputs['twitch'].text().strip()
        data["youtubeId"] = self.mc_inputs['youtube'].text().strip()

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
        if 'server' not in self.mc_status_labels:
            return
        text, color = {
            "starting": ("Iniciando...", "yellow"),
            "running": ("Activo", "green"),
            "stopped": ("Detenido", "red"),
            "error": ("Error", "red"),
        }[state]
        set_status_badge(self.mc_status_labels['server'], text, color)

    def on_socket_state(self, connected):
        if connected:
            # El servidor (re)arrancó: recargar las vistas que muestran el chat
            for view in (getattr(self, 'web_chat_view', None), getattr(self, 'floating_web_view', None)):
                if view is not None:
                    view.setUrl(QUrl(obs_url("multichat")))
            if hasattr(self, 'vs_web_view'):
                self.vs_web_view.setUrl(QUrl(obs_url("videoshare") + "?preview=1"))
        else:
            self.update_multichat_status({p: False for p in ("kick", "tiktok", "twitch", "youtube")})

    def update_multichat_status(self, platform_status):
        # platform_status -> {"kick": true, "tiktok": false, ...}
        for plat, connected in platform_status.items():
            if plat in self.mc_status_labels and plat != 'server':
                if connected:
                    set_status_badge(self.mc_status_labels[plat], "Conectado", "green")
                else:
                    set_status_badge(self.mc_status_labels[plat], "Desconectado", "red")


    def create_multichat_info(self):
        page, layout = self.create_page_wrapper("💬 MultiChat: Información", "Herramienta que unifica los chats de múltiples plataformas en un solo overlay para OBS.")
        return page

    def create_multichat_dash(self):
        page, layout = self.create_page_wrapper("⚙️ Dashboard - MultiChat", "Configura tus cuentas y conecta.")
        h_layout = QHBoxLayout()
        
        col_left = QVBoxLayout()
        accounts_inner = QVBoxLayout()
        
        mapping = [
            ("Kick Username", "Farfadox", "kick", "assets/kick.ico"),
            ("TikTok Username", "sakadou", "tiktok", "assets/tiktok.ico"),
            ("Twitch Username", "Ej: elxokas", "twitch", "assets/twitch.png"),
            ("YouTube Video ID", "Ej: @PewDiePie", "youtube", "assets/youtube.ico")
        ]
        
        from PySide6.QtGui import QIcon, QPixmap
        
        for name, ph, key, icon_path in mapping:
            lbl_row = QHBoxLayout()
            icon_lbl = QLabel()
            icon_lbl.setPixmap(QPixmap(os.path.join(BASE_DIR, icon_path)).scaled(16, 16, Qt.KeepAspectRatio, Qt.SmoothTransformation))
            lbl_row.addWidget(icon_lbl)
            lbl_row.addWidget(QLabel(name))
            lbl_row.addStretch()
            accounts_inner.addLayout(lbl_row)
            
            inp = QLineEdit()
            inp.setPlaceholderText(ph)
            self.mc_inputs[key] = inp
            accounts_inner.addWidget(inp)
            accounts_inner.addSpacing(10)
            
        btn_connect = QPushButton("Guardar y Conectar")
        btn_connect.setProperty("class", "primary-btn")
        btn_connect.clicked.connect(self.save_and_connect_multichat)
        accounts_inner.addWidget(btn_connect)
        col_left.addWidget(create_retro_window("Cuentas", accounts_inner, "orange"))
        col_left.addStretch()
        
        col_right = QVBoxLayout()
        status_inner = QVBoxLayout()

        server_row = QHBoxLayout()
        server_row.addWidget(QLabel("🖥️ Servidor local"))
        server_row.addStretch()
        lbl_server = QLabel()
        set_status_badge(lbl_server, "Detenido", "red")
        self.mc_status_labels['server'] = lbl_server
        server_row.addWidget(lbl_server)
        status_inner.addLayout(server_row)

        for key, plat, icon_path in [
            ("kick", "Kick", "assets/kick.ico"), 
            ("tiktok", "TikTok", "assets/tiktok.ico"), 
            ("twitch", "Twitch", "assets/twitch.png"), 
            ("youtube", "YouTube", "assets/youtube.ico")
        ]:
            row = QHBoxLayout()
            icon_lbl = QLabel()
            icon_lbl.setPixmap(QPixmap(os.path.join(BASE_DIR, icon_path)).scaled(16, 16, Qt.KeepAspectRatio, Qt.SmoothTransformation))
            row.addWidget(icon_lbl)
            row.addWidget(QLabel(plat))
            row.addStretch()
            lbl_stat = QLabel()
            set_status_badge(lbl_stat, "Desconectado", "red")
            self.mc_status_labels[key] = lbl_stat
            row.addWidget(lbl_stat)
            status_inner.addLayout(row)
        col_right.addWidget(create_retro_window("Estado en Vivo", status_inner, "red"))
        
        obs_inner = QVBoxLayout()
        obs_row = QHBoxLayout()
        inp_obs = QLineEdit(obs_url("multichat"))
        inp_obs.setReadOnly(True)
        self.obs_link_fields["multichat"] = inp_obs
        btn_copy = QPushButton("Copiar")
        btn_copy.setProperty("class", "primary-btn")
        btn_copy.clicked.connect(lambda: QApplication.clipboard().setText(inp_obs.text()))
        obs_row.addWidget(inp_obs)
        obs_row.addWidget(btn_copy)
        obs_inner.addLayout(obs_row)
        obs_help = QLabel("Añade este link como 'Fuente de Navegador' en OBS.")
        obs_inner.addWidget(obs_help)
        col_right.addWidget(create_retro_window("Link para OBS", obs_inner, "pink"))
        col_right.addStretch()
        
        h_layout.addLayout(col_left, 1)
        h_layout.addLayout(col_right, 1)
        layout.addLayout(h_layout)

        console_inner = QVBoxLayout()
        self.server_console = QPlainTextEdit()
        self.server_console.setObjectName("serverConsole")
        self.server_console.setReadOnly(True)
        self.server_console.setMaximumBlockCount(500)
        self.server_console.setFixedHeight(160)
        console_inner.addWidget(self.server_console)

        btn_restart = QPushButton("🔄 Reiniciar Servidor")
        btn_restart.setProperty("class", "primary-btn")
        btn_restart.clicked.connect(self.server.restart)
        console_inner.addWidget(btn_restart, alignment=Qt.AlignRight)
        layout.addWidget(create_retro_window("Consola del Servidor", console_inner, "blue"))
        return page

    def create_multichat_viewer(self):
        page, layout = self.create_page_wrapper("📺 Chat en Vivo", align_top=False)
        
        # Popout Button Header
        h_layout = QHBoxLayout()
        btn_popout = QPushButton("🔗 Abrir Ventana Flotante")
        btn_popout.setProperty("class", "primary-btn")
        btn_popout.clicked.connect(self.open_floating_chat)
        h_layout.addStretch()
        h_layout.addWidget(btn_popout)
        layout.addLayout(h_layout)
        
        self.web_chat_view = QWebEngineView()
        self.web_chat_view.setHtml(WAITING_HTML)
        
        view_wrapper = QFrame()
        view_wrapper.setStyleSheet("border: 2px solid #2a2a2a; background: #2a2a2a;")
        vw_layout = QVBoxLayout(view_wrapper)
        vw_layout.setContentsMargins(0,0,0,0)
        vw_layout.addWidget(self.web_chat_view)
        
        layout.addWidget(view_wrapper, 1)
        return page

    def open_floating_chat(self):
        if not hasattr(self, 'floating_chat_win') or not self.floating_chat_win.isVisible():
            self.floating_chat_win = QMainWindow(self)
            self.floating_chat_win.setWindowTitle("Chat Flotante")
            self.floating_chat_win.resize(350, 600)
            
            # Mantener siempre por encima (Always on Top)
            self.floating_chat_win.setWindowFlags(Qt.Window | Qt.WindowStaysOnTopHint)
            
            cw = QWidget()
            cl = QVBoxLayout(cw)
            cl.setContentsMargins(0,0,0,0)
            
            self.floating_web_view = QWebEngineView()
            if sio.connected:
                self.floating_web_view.setUrl(QUrl(obs_url("multichat")))
            else:
                self.floating_web_view.setHtml(WAITING_HTML)
            cl.addWidget(self.floating_web_view)
            
            self.floating_chat_win.setCentralWidget(cw)
            self.floating_chat_win.show()

    # --- VIDEOSHARE ---
    def create_videoshare_info(self):
        page, layout = self.create_page_wrapper("📺 VideoShare: Información", "Permite a tus viewers compartir videos de YouTube o TikTok en vivo.")
        lbl = QLabel(
            "<b>Cómo se usa</b><br>"
            "• En el chat: <code>!play &lt;link&gt;</code> (YouTube, Shorts, TikTok y links cortos vm.tiktok.com).<br>"
            "• En OBS: agregá una <i>Fuente de Navegador</i> con el link del Dashboard "
            "y tildá <i>Controlar audio a través de OBS</i>.<br>"
            "• Con <i>Reproducción automática</i>, cuando termina un video arranca el siguiente de la cola.<br>"
            "• La pestaña <i>Reproductor</i> es una vista previa sin sonido de lo que se ve en OBS.<br><br>"
            "<b>Anti-spam</b><br>"
            "Los mods y el streamer no tienen límite; el resto tiene un máximo de videos en cola por usuario."
        )
        lbl.setWordWrap(True)
        lbl.setTextFormat(Qt.RichText)
        layout.addWidget(create_retro_window("Guía rápida", lbl, "orange"))
        return page

    def create_videoshare_dash(self):
        page, layout = self.create_page_wrapper("⚙️ Dashboard - VideoShare")
        cfg = self.settings["videoshare"]

        h_layout = QHBoxLayout()
        col_left = QVBoxLayout()

        def save(key, value):
            cfg[key] = value
            self.schedule_settings_save()

        # Configuración
        cfg_inner = QGridLayout()
        cfg_inner.setColumnStretch(1, 1)
        cfg_inner.addWidget(QLabel("Comando:"), 0, 0)
        inp_cmd = QLineEdit(cfg["command"])
        inp_cmd.editingFinished.connect(lambda: save("command", inp_cmd.text().strip() or "!play"))
        cfg_inner.addWidget(inp_cmd, 0, 1)

        cfg_inner.addWidget(QLabel("Por usuario:"), 1, 0)
        sp_user = QSpinBox()
        sp_user.setRange(1, 20)
        sp_user.setSuffix(" en cola")
        sp_user.setValue(int(cfg["max_per_user"]))
        sp_user.valueChanged.connect(lambda v: save("max_per_user", v))
        cfg_inner.addWidget(sp_user, 1, 1)

        cfg_inner.addWidget(QLabel("Cola máxima:"), 2, 0)
        sp_queue = QSpinBox()
        sp_queue.setRange(1, 200)
        sp_queue.setSuffix(" videos")
        sp_queue.setValue(int(cfg["max_queue"]))
        sp_queue.valueChanged.connect(lambda v: save("max_queue", v))
        cfg_inner.addWidget(sp_queue, 2, 1)

        cb_auto = QCheckBox("Reproducción automática")
        cb_auto.setChecked(cfg["autoplay"])
        cb_auto.toggled.connect(lambda v: save("autoplay", v))
        cfg_inner.addWidget(cb_auto, 3, 0, 1, 2)

        plat_row = QHBoxLayout()
        for key, name in (("youtube", "YouTube"), ("tiktok", "TikTok")):
            cb = QCheckBox(name)
            cb.setChecked(cfg[key])
            cb.toggled.connect(lambda v, k=key: save(k, v))
            plat_row.addWidget(cb)
        plat_row.addStretch()
        cfg_inner.addWidget(QLabel("Plataformas:"), 4, 0)
        cfg_inner.addLayout(plat_row, 4, 1)
        col_left.addWidget(create_retro_window("Configuración", cfg_inner, "blue"))

        # Link para OBS
        obs_inner = QVBoxLayout()
        obs_row = QHBoxLayout()
        inp_obs = QLineEdit(obs_url("videoshare"))
        inp_obs.setReadOnly(True)
        self.obs_link_fields["videoshare"] = inp_obs
        btn_copy = QPushButton("Copiar")
        btn_copy.setProperty("class", "primary-btn")
        btn_copy.clicked.connect(lambda: QApplication.clipboard().setText(inp_obs.text()))
        obs_row.addWidget(inp_obs)
        obs_row.addWidget(btn_copy)
        obs_inner.addLayout(obs_row)
        obs_help = QLabel("Fuente de Navegador en OBS (sugerido 1280x720).")
        obs_help.setWordWrap(True)
        obs_inner.addWidget(obs_help)
        col_left.addWidget(create_retro_window("Link para OBS", obs_inner, "pink"))
        col_left.addStretch()

        # Cola de Reproducción
        col_right = QVBoxLayout()
        queue_inner = QVBoxLayout()

        self.lbl_vs_now = QLabel("⏹️ Nada en reproducción")
        self.lbl_vs_now.setObjectName("ttsNowPlaying")
        self.lbl_vs_now.setWordWrap(True)
        queue_inner.addWidget(self.lbl_vs_now)

        self.list_vs_queue = QListWidget()
        queue_inner.addWidget(self.list_vs_queue)

        q_btns = QHBoxLayout()
        btn_play = QPushButton("▶️ Siguiente")
        btn_play.clicked.connect(self.videoshare.play_next)
        btn_stop = QPushButton("⏹️ Detener")
        btn_stop.clicked.connect(self.videoshare.stop)
        btn_remove = QPushButton("🗑️ Eliminar")
        btn_remove.clicked.connect(lambda: self.videoshare.remove(self.list_vs_queue.currentRow()))
        for b in (btn_play, btn_stop, btn_remove):
            q_btns.addWidget(b)
        queue_inner.addLayout(q_btns)
        col_right.addWidget(create_retro_window("Cola de Reproducción", queue_inner, "red"))

        log_inner = QVBoxLayout()
        self.list_vs_log = QListWidget()
        self.list_vs_log.setFixedHeight(140)
        log_inner.addWidget(self.list_vs_log)
        col_right.addWidget(create_retro_window("Actividad", log_inner, "orange"))
        col_right.addStretch()

        h_layout.addLayout(col_left, 1)
        h_layout.addLayout(col_right, 2)
        layout.addLayout(h_layout)
        return page

    def create_videoshare_viewer(self):
        page, layout = self.create_page_wrapper("📺 Reproductor (vista previa sin sonido)", align_top=False)
        self.vs_web_view = QWebEngineView()
        self.vs_web_view.settings().setAttribute(QWebEngineSettings.PlaybackRequiresUserGesture, False)
        self.vs_web_view.setHtml(WAITING_HTML)

        view_wrapper = QFrame()
        view_wrapper.setStyleSheet("border: 2px solid #2a2a2a; background: black;")
        vw_layout = QVBoxLayout(view_wrapper)
        vw_layout.setContentsMargins(0,0,0,0)
        vw_layout.addWidget(self.vs_web_view)

        layout.addWidget(view_wrapper, 1)
        return page

    def on_vs_queue_changed(self, items):
        self.list_vs_queue.clear()
        for idx, text in enumerate(items):
            self.list_vs_queue.addItem(f"{idx + 1}. {text}")

    def on_vs_now_playing(self, text):
        self.lbl_vs_now.setText(f"▶️ {text}" if text else "⏹️ Nada en reproducción")

    def append_vs_log(self, line):
        self.list_vs_log.addItem(line)
        if self.list_vs_log.count() > 300:
            self.list_vs_log.takeItem(0)
        self.list_vs_log.scrollToBottom()

    # --- TTS ---
    def create_tts_info(self):
        page, layout = self.create_page_wrapper("🗣️ TTS: Información", "Lee los mensajes de chat en voz alta con cola interactiva.")
        lbl = QLabel(
            "<b>Cómo se usa</b><br>"
            "• En el chat: <code>!tts hola</code> lee con la voz por defecto.<br>"
            "• Cada voz tiene su propio comando (ej: <code>!helena hola</code>), editable en el Dashboard.<br>"
            "• Canjes de Kick: poné el título exacto del canje en <i>Reglas</i> y se lee el texto del viewer.<br><br>"
            "<b>Voces</b><br>"
            "Usa las voces SAPI instaladas en Windows. Las voces viejas de 32 bits (Loquendo: Jorge, Carmen...) "
            "también funcionan: instalalas y reiniciá la app.<br><br>"
            "<b>Audio en OBS</b><br>"
            "Por defecto suena por la salida predeterminada (OBS la captura como Audio del escritorio). "
            "En <i>Salida de audio</i> podés mandarlo a otro dispositivo para tenerlo en su propio canal."
        )
        lbl.setWordWrap(True)
        lbl.setTextFormat(Qt.RichText)
        layout.addWidget(create_retro_window("Guía rápida", lbl, "orange"))
        return page

    def create_tts_dash(self):
        page, layout = self.create_page_wrapper("⚙️ Dashboard - TTS")
        cfg = self.settings["tts"]

        h_layout = QHBoxLayout()

        # Columna Izquierda: Voces
        col_left = QVBoxLayout()

        voices_inner = QVBoxLayout()
        self.tts_voice_list = QListWidget()
        self.tts_voice_list.setFixedHeight(140)
        self.tts_voice_list.addItem("Buscando voces instaladas...")
        self.tts_voice_list.itemChanged.connect(self.on_tts_voice_toggled)
        self.tts_voice_list.currentItemChanged.connect(self.on_tts_voice_selected)
        voices_inner.addWidget(self.tts_voice_list)
        col_left.addWidget(create_retro_window("Voces Disponibles", voices_inner, "orange"))

        voice_cfg = QVBoxLayout()
        self.lbl_tts_editing = QLabel("Elegí una voz de la lista")
        self.lbl_tts_editing.setWordWrap(True)
        voice_cfg.addWidget(self.lbl_tts_editing)
        voice_cfg.addWidget(QLabel("Comando de chat:"))
        self.inp_tts_voice_cmd = QLineEdit()
        self.inp_tts_voice_cmd.editingFinished.connect(self.on_tts_voice_edited)
        voice_cfg.addWidget(self.inp_tts_voice_cmd)

        self.lbl_tts_volume = QLabel("Volumen: 100")
        voice_cfg.addWidget(self.lbl_tts_volume)
        self.sld_tts_volume = QSlider(Qt.Horizontal)
        self.sld_tts_volume.setRange(0, 100)
        self.sld_tts_volume.valueChanged.connect(self.on_tts_voice_edited)
        voice_cfg.addWidget(self.sld_tts_volume)

        self.lbl_tts_rate = QLabel("Velocidad: 0")
        voice_cfg.addWidget(self.lbl_tts_rate)
        self.sld_tts_rate = QSlider(Qt.Horizontal)
        self.sld_tts_rate.setRange(-10, 10)
        self.sld_tts_rate.valueChanged.connect(self.on_tts_voice_edited)
        voice_cfg.addWidget(self.sld_tts_rate)

        self.inp_tts_test = QLineEdit("Hola, esto es una prueba de voz.")
        voice_cfg.addWidget(self.inp_tts_test)
        btn_test = QPushButton("Probar Voz")
        btn_test.setProperty("class", "primary-btn")
        btn_test.clicked.connect(self.test_tts_voice)
        voice_cfg.addWidget(btn_test)
        self._tts_voice_editor = [self.inp_tts_voice_cmd, self.sld_tts_volume, self.sld_tts_rate, btn_test]
        for w in self._tts_voice_editor:
            w.setEnabled(False)
        col_left.addWidget(create_retro_window("Configuración de Voz", voice_cfg, "blue"))
        col_left.addStretch()

        # Columna Derecha: Cola + Reglas
        col_right = QVBoxLayout()
        queue_inner = QVBoxLayout()

        self.lbl_tts_now = QLabel("🔇 En silencio")
        self.lbl_tts_now.setObjectName("ttsNowPlaying")
        self.lbl_tts_now.setWordWrap(True)
        queue_inner.addWidget(self.lbl_tts_now)

        self.tts_queue_list = QListWidget()
        self.tts_queue_list.setFixedHeight(150)
        queue_inner.addWidget(self.tts_queue_list)

        q_btns = QHBoxLayout()
        btn_q_skip = QPushButton("⏭️ Omitir Actual")
        btn_q_skip.clicked.connect(self.tts_engine.skip)
        btn_q_remove = QPushButton("🗑️ Eliminar")
        btn_q_remove.clicked.connect(lambda: self.tts_engine.remove(self.tts_queue_list.currentRow()))
        btn_q_clear = QPushButton("🧹 Vaciar")
        btn_q_clear.clicked.connect(self.tts_engine.clear)
        self.btn_tts_pause = QPushButton("⏸️ Pausar")
        self.btn_tts_pause.setCheckable(True)
        self.btn_tts_pause.toggled.connect(self.on_tts_pause_toggled)
        for b in (btn_q_skip, btn_q_remove, btn_q_clear, self.btn_tts_pause):
            q_btns.addWidget(b)
        queue_inner.addLayout(q_btns)
        col_right.addWidget(create_retro_window("Cola de Mensajes TTS", queue_inner, "red"))

        rules = QGridLayout()
        rules.setColumnStretch(1, 1)
        row = 0

        def add_rule(label, widget):
            nonlocal row
            rules.addWidget(QLabel(label), row, 0)
            rules.addWidget(widget, row, 1)
            row += 1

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

        rules.addWidget(bind_check("TTS activado", "enabled"), row, 0)
        rules.addWidget(bind_check("Leer el nombre de usuario", "read_username"), row, 1)
        row += 1
        add_rule("Comando general:", bind_line("default_command"))

        self.cmb_tts_default_voice = QComboBox()
        self.cmb_tts_default_voice.currentIndexChanged.connect(
            lambda _: self._set_tts("default_voice", self.cmb_tts_default_voice.currentData() or ""))
        add_rule("Voz por defecto:", self.cmb_tts_default_voice)

        self.cmb_tts_output = QComboBox()
        self.cmb_tts_output.addItem("Predeterminada de Windows", "")
        self.cmb_tts_output.currentIndexChanged.connect(
            lambda _: self._set_tts("output", self.cmb_tts_output.currentData() or ""))
        add_rule("Salida de audio:", self.cmb_tts_output)

        cmb_perm = QComboBox()
        cmb_perm.addItem("Todos", "all")
        cmb_perm.addItem("Solo mods y VIP", "mods")
        cmb_perm.setCurrentIndex(max(0, cmb_perm.findData(cfg["permission"])))
        cmb_perm.currentIndexChanged.connect(lambda _: self._set_tts("permission", cmb_perm.currentData()))
        add_rule("Quién puede usarlo:", cmb_perm)

        add_rule("Largo máximo:", bind_spin("max_length", 0, 1000, " caracteres"))
        add_rule("Cooldown por usuario:", bind_spin("cooldown", 0, 3600, " s"))
        add_rule("Máximo en cola:", bind_spin("max_queue", 1, 200, " mensajes"))

        plat_row = QHBoxLayout()
        for key, name in (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube")):
            cb = QCheckBox(name)
            cb.setChecked(cfg["platforms"].get(key, True))
            cb.toggled.connect(lambda v, k=key: (cfg["platforms"].__setitem__(k, v), self.schedule_settings_save()))
            plat_row.addWidget(cb)
        plat_row.addStretch()
        plat_widget = QWidget()
        plat_widget.setLayout(plat_row)
        plat_row.setContentsMargins(0, 0, 0, 0)
        add_rule("Plataformas:", plat_widget)

        inp_reward = bind_line("kick_reward")
        inp_reward.setPlaceholderText("Título exacto del canje (vacío = desactivado)")
        add_rule("Canje de Kick:", inp_reward)

        inp_banned = QLineEdit(", ".join(cfg["banned_words"]))
        inp_banned.setPlaceholderText("separadas por coma")
        inp_banned.editingFinished.connect(lambda: self._set_tts(
            "banned_words", [w.strip() for w in inp_banned.text().split(",") if w.strip()]))
        add_rule("Palabras prohibidas:", inp_banned)

        # Los nombres de dispositivos de audio son larguísimos: que no estiren la columna
        for combo in (self.cmb_tts_default_voice, self.cmb_tts_output, cmb_perm):
            combo.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
            combo.setMinimumContentsLength(12)

        col_right.addWidget(create_retro_window("Reglas", rules, "pink"))
        col_right.addStretch()

        h_layout.addLayout(col_left, 1)
        h_layout.addLayout(col_right, 1)
        layout.addLayout(h_layout)

        # La página es más alta que la ventana: va dentro de un scroll
        page.setObjectName("scrollPage")
        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        scroll.setWidget(page)
        return scroll

    def create_tts_viewer(self):
        page, layout = self.create_page_wrapper("📜 Logs en vivo", align_top=False)
        self.tts_log_list = QListWidget()
        layout.addWidget(self.tts_log_list)
        btn_clear = QPushButton("🧹 Limpiar Logs")
        btn_clear.setProperty("class", "primary-btn")
        btn_clear.clicked.connect(self.tts_log_list.clear)
        layout.addWidget(btn_clear, alignment=Qt.AlignRight)
        return page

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
        self.lbl_tts_volume.setText(f"Volumen: {vcfg['volume']}")
        self.lbl_tts_rate.setText(f"Velocidad: {vcfg['rate']}")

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
        self.lbl_tts_volume.setText(f"Volumen: {vcfg['volume']}")
        self.lbl_tts_rate.setText(f"Velocidad: {vcfg['rate']}")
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
        self.btn_tts_pause.setText("▶️ Reanudar" if paused else "⏸️ Pausar")
        self.tts_engine.set_paused(paused)

    def on_tts_queue_changed(self, items):
        self.tts_queue_list.clear()
        for idx, text in enumerate(items):
            self.tts_queue_list.addItem(f"{idx + 1}. {text}")

    def on_tts_now_playing(self, text):
        self.lbl_tts_now.setText(f"🔊 {text}" if text else "🔇 En silencio")

    def append_tts_log(self, line):
        self.tts_log_list.addItem(line)
        if self.tts_log_list.count() > 500:
            self.tts_log_list.takeItem(0)
        self.tts_log_list.scrollToBottom()

    def create_settings_page(self):
        page, layout = self.create_page_wrapper("⚙️ Settings Generales")
        
        settings_inner = QVBoxLayout()
        settings_inner.addWidget(QLabel("Ingresa tu Kick Username:"))
        
        row = QHBoxLayout()
        self.input_userid = QLineEdit()
        self.input_userid.setPlaceholderText("Ej: uplifto")
        saved_user = self.settings.get("kick_profile", "")
        if saved_user:
            self.input_userid.setText(saved_user)
            from PySide6.QtCore import QTimer
            QTimer.singleShot(500, self.fetch_kick_profile)
        self.btn_search = QPushButton("Buscar")
        self.btn_search.setProperty("class", "primary-btn")
        self.btn_search.clicked.connect(self.fetch_kick_profile)
        row.addWidget(self.input_userid)
        row.addWidget(self.btn_search)
        
        settings_inner.addLayout(row)
        
        self.lbl_status = QLabel("")
        settings_inner.addWidget(self.lbl_status)
        
        win_settings = create_retro_window("Kick Profile Config", settings_inner, "pink")
        layout.addWidget(win_settings)
        layout.addWidget(self.create_ports_window())
        layout.addStretch()
        return page

    def create_ports_window(self):
        """Un puerto por herramienta con fuente de navegador (las de backend/tools.json)."""
        inner = QVBoxLayout()
        help_lbl = QLabel("Cada herramienta usa su propio puerto local. Si cambiás uno, "
                          "actualizá también el link de esa fuente en OBS.")
        help_lbl.setWordWrap(True)
        inner.addWidget(help_lbl)

        grid = QGridLayout()
        grid.setColumnStretch(2, 1)
        self.port_spins = {}
        self.port_url_labels = {}
        for row, (tool_id, tool) in enumerate(TOOLS.items()):
            grid.addWidget(QLabel(f"{tool['name']}:"), row, 0)
            spin = QSpinBox()
            spin.setRange(1024, 65535)
            spin.setValue(PORTS[tool_id])
            self.port_spins[tool_id] = spin
            grid.addWidget(spin, row, 1)
            url_lbl = QLabel(obs_url(tool_id))
            url_lbl.setTextInteractionFlags(Qt.TextSelectableByMouse)
            self.port_url_labels[tool_id] = url_lbl
            grid.addWidget(url_lbl, row, 2)
        inner.addLayout(grid)

        btn_row = QHBoxLayout()
        btn_save = QPushButton("Guardar y Reiniciar Servidor")
        btn_save.setProperty("class", "primary-btn")
        btn_save.clicked.connect(self.save_ports)
        btn_defaults = QPushButton("Restaurar Predeterminados")
        btn_defaults.clicked.connect(self.reset_ports)
        btn_row.addWidget(btn_save)
        btn_row.addWidget(btn_defaults)
        btn_row.addStretch()
        inner.addLayout(btn_row)

        self.lbl_ports_status = QLabel("")
        self.lbl_ports_status.setWordWrap(True)
        inner.addWidget(self.lbl_ports_status)
        return create_retro_window("Puertos Locales", inner, "blue")

    def reset_ports(self):
        for tool_id, spin in self.port_spins.items():
            spin.setValue(TOOLS[tool_id]["defaultPort"])

    def save_ports(self):
        new_ports = {tool_id: spin.value() for tool_id, spin in self.port_spins.items()}

        seen = {}
        for tool_id, port in new_ports.items():
            if port in seen:
                self.lbl_ports_status.setText(
                    f"⚠️ {TOOLS[tool_id]['name']} y {TOOLS[seen[port]]['name']} no pueden usar el mismo puerto ({port}).")
                return
            seen[port] = tool_id

        if new_ports == PORTS:
            self.lbl_ports_status.setText("Los puertos no cambiaron.")
            return

        # Los puertos que ya usa nuestro servidor se liberan al reiniciarlo; el resto tiene que estar libre
        busy = [p for p in new_ports.values() if p not in PORTS.values() and not port_is_free(p)]
        if busy:
            self.lbl_ports_status.setText(
                f"⚠️ Otro programa está usando el puerto {', '.join(map(str, busy))}. Elegí otro.")
            return

        data = read_config()
        data["ports"] = new_ports
        write_config(data)
        PORTS.update(new_ports)

        for tool_id, field in self.obs_link_fields.items():
            field.setText(obs_url(tool_id))
        for tool_id, lbl in self.port_url_labels.items():
            lbl.setText(obs_url(tool_id))

        self.lbl_ports_status.setText("✅ Puertos guardados. Reiniciando servidor...")
        self.server.restart()

    def fetch_kick_profile(self):
        username = self.input_userid.text().strip()
        if not username:
            self.lbl_status.setText("⚠️ Ingresa un username.")
            return
        self.lbl_status.setText(f"Buscando a '{username}' en Kick...")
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
        self.lbl_status.setText(f"✅ Perfil de '{username}' vinculado con éxito.")
        
        if img_bytes:
            from PySide6.QtGui import QPixmap
            pixmap = QPixmap()
            pixmap.loadFromData(img_bytes)
            # Redimensionar al tamaño del label manteniendo aspecto
            scaled_pixmap = pixmap.scaled(self.lbl_avatar.size(), Qt.KeepAspectRatioByExpanding, Qt.SmoothTransformation)
            self.lbl_avatar.setPixmap(scaled_pixmap)
            # Aplicar border-radius via QSS ya está configurado en el setup_sidebar (border-radius: 20px;)
        else:
            self.lbl_avatar.setPixmap(QPixmap())
            self.lbl_avatar.setText("N/A")

    def on_profile_error(self, err):
        self.btn_search.setEnabled(True)
        self.lbl_status.setText(f"❌ Error al buscar perfil: {err}")

if __name__ == "__main__":
    app = QApplication(sys.argv)
    window = StreamerHub()
    window.show()
    sys.exit(app.exec())
