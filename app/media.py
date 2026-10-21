"""Ahora suena: muestra en OBS el tema que se está reproduciendo.

- MediaWatcher: corre media_worker.ps1 (PowerShell) que lee lo que se reproduce en Windows,
  lo mismo que muestra el panel de volumen: Spotify, YouTube en el navegador, etc. No hace
  falta iniciar sesión en nada.
- NowPlaying: elige qué sesión mostrar (o el video de VideoShare), decide cuándo aparece el
  overlay (fijo, al cambiar de tema o con un comando del chat) y le manda el estado al
  servidor con "nowplaying_state". El servidor guarda el último estado para los overlays que
  se conectan después.
"""
from __future__ import annotations

import json
import os
import time

from PySide6.QtCore import QObject, QProcess, QTimer, Signal

from tts import is_mod

WORKER_SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "media_worker.ps1")
POWERSHELL = os.path.join(os.environ.get("SystemRoot", r"C:\Windows"),
                          r"System32\WindowsPowerShell\v1.0\powershell.exe")
BROWSERS = ("chrome", "msedge", "edge", "firefox", "opera", "brave", "vivaldi", "arc")
APP_NAMES = {"spotify": "Spotify", "chrome": "Chrome", "msedge": "Edge", "edge": "Edge",
             "firefox": "Firefox", "opera": "Opera", "brave": "Brave", "vivaldi": "Vivaldi",
             "applemusic": "Apple Music", "itunes": "iTunes", "deezer": "Deezer", "tidal": "Tidal",
             "zunemusic": "Reproductor multimedia", "foobar": "foobar2000", "vlc": "VLC"}


def app_kind(app_id: str) -> str:
    low = (app_id or "").lower()
    if "spotify" in low:
        return "spotify"
    if any(b in low for b in BROWSERS):
        return "browser"
    return "other"


def app_name(app_id: str) -> str:
    low = (app_id or "").lower()
    for key, name in APP_NAMES.items():
        if key in low:
            return name
    base = (app_id or "").split("!")[-1].split("\\")[-1]
    return base[:-4] if base.lower().endswith(".exe") else (base or "Reproductor")


def pick_session(sessions: list, settings: dict):
    """La sesión a mostrar: la que suena, entre las fuentes permitidas; None si no hay."""
    allowed = settings.get("sources", {})
    candidates = []
    for s in sessions or []:
        if not allowed.get(app_kind(s.get("app", "")), True):
            continue
        if not (s.get("title") or "").strip():
            continue
        # Pestañas de directos (Kick, Twitch) y videos sin canal: no tienen artista
        if settings.get("skip_no_artist", True) and not (s.get("artist") or "").strip():
            continue
        candidates.append(s)
    playing = [s for s in candidates if s.get("status") == "Playing"]
    if not playing:
        return None
    playing.sort(key=lambda s: (not s.get("current"), app_kind(s.get("app", "")) != "spotify"))
    return playing[0]


class MediaWatcher(QObject):
    """Proceso de PowerShell que lee las sesiones multimedia de Windows."""

    sessions_changed = Signal(list)
    log = Signal(str, bool)

    def __init__(self, parent=None):
        super().__init__(parent)
        self.sessions: list = []
        self.thumbs: dict[str, str] = {}
        self.clock_offset = 0.0   # diferencia entre el reloj del worker y time.time()
        self._buffer = ""
        self._stopping = False
        self._restarts = 0
        self.process = QProcess(self)
        self.process.readyReadStandardOutput.connect(self._read)
        self.process.finished.connect(self._on_finished)
        self._restart_timer = QTimer(self)
        self._restart_timer.setSingleShot(True)
        self._restart_timer.timeout.connect(self.start)

    @property
    def running(self) -> bool:
        return self.process.state() != QProcess.NotRunning

    def start(self):
        if self.running:
            return
        self._stopping = False
        exe = POWERSHELL if os.path.exists(POWERSHELL) else "powershell"
        self.process.start(exe, ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                                 "-File", WORKER_SCRIPT])

    def stop(self):
        self._stopping = True
        self._restart_timer.stop()
        if self.running:
            self.process.kill()
            self.process.waitForFinished(2000)
        self.sessions = []
        self.sessions_changed.emit([])

    def _read(self):
        self._buffer += bytes(self.process.readAllStandardOutput()).decode("utf-8", "replace")
        while "\n" in self._buffer:
            line, self._buffer = self._buffer.split("\n", 1)
            self.feed(line.strip())

    def feed(self, line: str):
        if not line.startswith("{"):
            return
        try:
            msg = json.loads(line)
        except ValueError:
            return
        if msg.get("type") == "thumb":
            if msg.get("data"):
                self.thumbs[msg["key"]] = msg["data"]
                if len(self.thumbs) > 30:
                    self.thumbs.pop(next(iter(self.thumbs)))
            return
        if msg.get("type") == "state":
            if msg.get("now"):
                self.clock_offset = time.time() - msg["now"] / 1000
            self._restarts = 0
            self.sessions = msg.get("sessions") or []
            self.sessions_changed.emit(self.sessions)

    def _on_finished(self, *_):
        if self._stopping:
            return
        self._restarts += 1
        if self._restarts > 5:
            self.log.emit("× El lector de Windows se cerró varias veces seguidas; se detuvo", False)
            return
        self.log.emit("△ El lector de Windows se cerró; se reinicia", False)
        self._restart_timer.start(2000 * self._restarts)


class NowPlaying(QObject):
    """Decide qué mostrar y cuándo, y se lo manda al overlay."""

    track_changed = Signal(object)     # dict | None
    visible_changed = Signal(bool)
    log = Signal(str, bool)

    def __init__(self, settings: dict, watcher: MediaWatcher, emit, videoshare=None, parent=None, songs=None):
        super().__init__(parent)
        self.settings = settings
        self.watcher = watcher
        self.emit_socket = emit
        self.videoshare = videoshare
        self.songs = songs          # canciones pedidas por el chat (otro VideoShareManager)
        self.track = None
        self.visible = False
        self._last_sent = None
        self._sent_pos = None
        self._last_command = -1e9
        self._hide_timer = QTimer(self)
        self._hide_timer.setSingleShot(True)
        self._hide_timer.timeout.connect(self.hide)
        watcher.sessions_changed.connect(lambda _: self.update())
        watcher.log.connect(self.log)
        for manager in (videoshare, songs):
            if manager is not None:
                manager.now_playing.connect(lambda _: self.update())

    @property
    def enabled(self) -> bool:
        return bool(self.settings.get("enabled", True))

    def set_enabled(self, value: bool):
        self.settings["enabled"] = bool(value)
        if value:
            self.watcher.start()
            self.update()
        else:
            self.watcher.stop()
            self.hide()

    # --- Tema actual ---
    def current_track(self):
        # Primero el video en pantalla; si no hay, la canción pedida
        for name, manager in (("videoshare", self.videoshare), ("songs", self.songs)):
            vs = manager.current if manager is not None else None
            if vs and self.settings.get("videoshare", True):
                thumb = f"https://i.ytimg.com/vi/{vs['id']}/mqdefault.jpg" if vs["type"] == "youtube" else ""
                return {"key": f"{name}|{vs['playId']}", "title": vs.get("title") or "Pedido por el chat",
                        "artist": f"Pedido por @{vs['user']}", "album": "", "app": "VideoShare",
                        "status": "Paused" if manager.paused else "Playing",
                        "position": 0, "duration": 0, "thumb": thumb}
        s = pick_session(self.watcher.sessions, self.settings)
        if not s:
            return None
        position = float(s.get("position") or 0)
        if s.get("status") == "Playing" and s.get("updated"):
            local_updated = s["updated"] / 1000 + self.watcher.clock_offset
            position += max(0.0, time.time() - local_updated)
        duration = int(s.get("duration") or 0)
        if duration:
            position = min(position, duration)
        return {"key": s.get("key", ""), "title": s.get("title", ""), "artist": s.get("artist", ""),
                "album": s.get("album", ""), "app": app_name(s.get("app", "")),
                "status": s.get("status", ""), "position": round(position, 1), "duration": duration,
                "thumb": self.watcher.thumbs.get(s.get("key", ""), "")}

    def update(self):
        track = self.current_track() if self.enabled else None
        old_key = self.track["key"] if self.track else None
        self.track = track
        new_key = track["key"] if track else None
        if new_key != old_key:
            self.track_changed.emit(track)
            if track:
                self.log.emit(f"○ Suena: {track['title']} — {track['artist']} ({track['app']})", True)
            mode = self.settings.get("mode", "change")
            if track and mode == "change":
                self.show()
                return
        if self.settings.get("mode") == "always":
            self.visible = bool(track)
        elif not track and self.visible:
            self.visible = False
            self._hide_timer.stop()
            self.visible_changed.emit(False)
        self._send()

    def show(self, seconds: int | None = None):
        """Muestra el overlay unos segundos (o fijo, en modo "always")."""
        if not self.track:
            self._send()
            return False
        self.visible = True
        if self.settings.get("mode") != "always":
            secs = int(seconds or self.settings.get("seconds", 10))
            self._hide_timer.start(max(2, secs) * 1000)
        self.visible_changed.emit(True)
        self._send(force=True)
        return True

    def hide(self):
        self._hide_timer.stop()
        if self.settings.get("mode") == "always" and self.track:
            return
        if self.visible:
            self.visible = False
            self.visible_changed.emit(False)
        self._send()

    def handle_chat(self, data: dict):
        if not self.enabled:
            return
        commands = [c.strip().lower() for c in (self.settings.get("commands") or "").split(",") if c.strip()]
        words = (data.get("message") or "").strip().lower().split()
        if not words or words[0] not in commands:
            return
        now = time.monotonic()
        if now - self._last_command < int(self.settings.get("cooldown", 15)) and not is_mod(data.get("badges")):
            return
        self._last_command = now
        user = data.get("username", "alguien")
        if self.track:
            self.log.emit(f"○ @{user} pidió {words[0]}", True)
            self.show()
        else:
            self.log.emit(f"△ @{user} pidió {words[0]}, pero no suena nada", False)

    # --- Envío al overlay ---
    def state(self) -> dict:
        cfg = self.settings
        return {"track": self.track, "visible": bool(self.visible and self.track),
                "style": cfg.get("style", "paper"), "position": cfg.get("position", "bottom-left"),
                "cover": bool(cfg.get("show_cover", True)), "progress": bool(cfg.get("show_progress", True)),
                "sent": time.time()}

    def _send(self, force=False):
        st = self.state()
        track = st["track"] or {}
        # Solo se manda si cambia algo que se ve (el progreso lo calcula el overlay)
        sig = (track.get("key"), track.get("status"), track.get("title"), track.get("artist"),
               bool(track.get("thumb")), st["visible"], st["style"], st["position"], st["cover"], st["progress"],
               round(track.get("position", 0) / 4) if track.get("status") != "Playing" else None)
        seeked = False
        if track.get("status") == "Playing" and self._sent_pos:
            pos, at = self._sent_pos
            seeked = abs(pos + (time.time() - at) - track.get("position", 0)) > 4
        if not force and not seeked and sig == self._last_sent:
            return
        self._last_sent = sig
        self._sent_pos = (track.get("position", 0), time.time()) if track else None
        self.emit_socket("nowplaying_state", st)

    def resend(self):
        """Tras cambiar la configuración o al reconectar con el servidor."""
        self._last_sent = None
        self.update()

