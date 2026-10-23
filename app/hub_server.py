"""Base de la app: rutas al backend, puertos, cliente de Socket.IO y el servidor Node.

Antes vivía al principio de streamer_hub.pyw.
"""
import json
import os
import secrets
import socket
import subprocess
import threading

import socketio
from PySide6.QtCore import QTimer, QProcess, QProcessEnvironment, Signal, QObject, QThread, QUrl
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest, QNetworkReply

from ui_theme import theme
from hub_paths import ROOT


# --- RUTAS AL PROYECTO BACKEND ---
BASE_DIR = ROOT
MULTICHAT_DIR = os.path.join(BASE_DIR, "backend")
CONFIG_PATH = os.path.join(MULTICHAT_DIR, "config.json")
NODE_SCRIPT = os.path.join(MULTICHAT_DIR, "server.js")
SERVER_PID_PATH = os.path.join(MULTICHAT_DIR, ".server.pid")

# Token de esta sesión: Node lo recibe al arrancar (HUB_TOKEN) y solo acepta alertas, videos y voces
# de quien lo tenga (la app). Así ni una web ni otro programa de la PC pueden mandar cosas al aire.
SESSION_TOKEN = secrets.token_urlsafe(32)

def read_config():
    try:
        with open(CONFIG_PATH, 'r', encoding='utf-8') as f:
            return json.load(f)
    except (OSError, json.JSONDecodeError):
        return {}

def write_config(data):
    """Escribe config.json de una vez (a un temporal y después lo reemplaza): nunca queda a medias.

    Con el servidor andando, el que escribe config.json es Node: la app le manda los cambios por la API
    (push_config / push_filters) en vez de escribir el archivo (A-3). Esto se usa con el servidor parado."""
    tmp = CONFIG_PATH + ".tmp"
    with open(tmp, 'w', encoding='utf-8') as f:
        json.dump(data, f, indent=2, ensure_ascii=False)
    os.replace(tmp, CONFIG_PATH)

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

def platform_icon(path):
    return os.path.join(BASE_DIR, path)

def waiting_html():
    """Página de las vistas previas mientras el servidor local no responde."""
    t = theme.tokens
    jp = ""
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
    aichar_done = Signal(dict)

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

@sio.on('aichar_done')
def on_aichar_done(data):
    sio_signals.aichar_done.emit(data or {})


class KickFetchThread(QThread):
    finished = Signal(dict)
    error = Signal(str)

    def __init__(self, username):
        super().__init__()
        self.username = username

    def run(self):
        import urllib.request
        import urllib.parse
        import json
        try:
            safe_user = urllib.parse.quote(str(self.username or ""), safe="")
            req = urllib.request.Request(
                f'https://kick.com/api/v1/channels/{safe_user}',
                headers={'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)'}
            )
            with urllib.request.urlopen(req, timeout=15) as response:
                data = json.loads(response.read().decode('utf-8'))

            user_data = data.get('user', {})
            profile_url = user_data.get('profile_pic')

            img_data = b""
            if profile_url:
                req_img = urllib.request.Request(profile_url, headers={'User-Agent': 'Mozilla/5.0'})
                with urllib.request.urlopen(req_img, timeout=15) as response_img:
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
        self._pending_config = None   # config que se mandó a Node; si no llega, se guarda acá
        self._kick_relay = ("", "")     # (url, sesión) del relay oficial de Kick
        self._config_after_stop = None
        self.net = QNetworkAccessManager(self)

        self.process = QProcess(self)
        self.process.setWorkingDirectory(MULTICHAT_DIR)
        self.process.setProcessChannelMode(QProcess.MergedChannels)
        env = QProcessEnvironment.systemEnvironment()
        env.insert("HUB_TOKEN", SESSION_TOKEN)
        self._env = env
        self.process.setProcessEnvironment(env)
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
        url, session = self._kick_relay
        self._env.insert("KICK_RELAY_URL", url)
        self._env.insert("KICK_RELAY_SESSION", session)
        self.process.setProcessEnvironment(self._env)
        # Ruta absoluta para poder reconocer este proceso después (ver _is_our_server)
        self.process.start("node", [NODE_SCRIPT])

    def stop(self):
        if self.is_running():
            self._stopping = True
            # En Windows terminate() manda WM_CLOSE, que node ignora: hay que usar kill()
            self.process.kill()
            self.process.waitForFinished(2000)
        self._remove_pid_file()

    def set_kick_relay(self, url, session):
        """Kick por el relay oficial: Node lo usa al arrancar; si ya anda, se le avisa en caliente."""
        self._kick_relay = (url or "", session or "")
        if self.state == "running":
            req = QNetworkRequest(QUrl(tool_url("multichat", "/api/kick-relay")))
            req.setHeader(QNetworkRequest.ContentTypeHeader, "application/json")
            req.setRawHeader(b"X-Hub-Token", SESSION_TOKEN.encode())
            reply = self.net.post(req, json.dumps({"url": url or "", "session": session or ""}).encode("utf-8"))
            reply.finished.connect(reply.deleteLater)

    def save_config(self, data):
        """Guarda la config de las plataformas: con el servidor andando la manda a Node (que la guarda y
        reconecta sin reiniciar); si no, la escribe y arranca el servidor."""
        if self.state == "running":
            self.push_config(data)
        else:
            write_config(data)
            self.restart()

    def save_filters(self, data, filters):
        """Filtros del chat: con el servidor andando los guarda Node; si no, se escriben acá."""
        if self.state == "running":
            self.push_filters(filters)
        else:
            write_config(data)

    def restart_with_config(self, data):
        """Para cambios que Node no acepta por la API (los puertos): se escribe con el servidor parado."""
        if self.is_running():
            self._config_after_stop = data
            self.restart()
        else:
            write_config(data)
            self.start()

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
                sio.connect(lambda: tool_url("multichat"), auth={"token": SESSION_TOKEN}, retry=True)
            except Exception as e:
                self.log_line.emit(f"[Hub] Error de Socket.IO: {e}")

        self._socket_thread = threading.Thread(target=run, daemon=True)
        self._socket_thread.start()

    def push_config(self, data):
        """Manda la config en caliente: el servidor reconecta las plataformas sin reiniciar Node."""
        req = QNetworkRequest(QUrl(tool_url("multichat", "/api/config")))
        req.setHeader(QNetworkRequest.ContentTypeHeader, "application/json")
        req.setRawHeader(b"X-Hub-Token", SESSION_TOKEN.encode())
        self._pending_config = data
        reply = self.net.post(req, json.dumps(data).encode('utf-8'))
        reply.finished.connect(lambda: self._on_config_pushed(reply))

    def push_filters(self, data):
        """Manda los filtros del chat y los minutos de historial: no reconecta las plataformas."""
        req = QNetworkRequest(QUrl(tool_url("multichat", "/api/chat-filters")))
        req.setHeader(QNetworkRequest.ContentTypeHeader, "application/json")
        req.setRawHeader(b"X-Hub-Token", SESSION_TOKEN.encode())
        reply = self.net.post(req, json.dumps(data).encode('utf-8'))
        reply.finished.connect(reply.deleteLater)

    def _on_config_pushed(self, reply):
        if reply.error() == QNetworkReply.NoError:
            self.log_line.emit("[Hub] Configuración enviada. Reconectando plataformas...")
        else:
            self.log_line.emit(f"[Hub] No se pudo enviar la config ({reply.errorString()}). Reiniciando servidor...")
            # Que no se pierda: se escribe con el servidor parado y arranca con ella
            self.restart_with_config(self._pending_config) if self._pending_config else self.restart()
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
        if self._config_after_stop is not None:
            write_config(self._config_after_stop)   # Node ya no corre: no hay quién la pise
            self._config_after_stop = None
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
