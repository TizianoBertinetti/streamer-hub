"""VideoShare: los viewers piden videos de YouTube/TikTok por chat y se reproducen en OBS.

La cola vive acá; la reproducción ocurre en backend/public_videoshare/index.html (fuente de
navegador de OBS). La comunicación va por Socket.IO a través del servidor Node:
  app -> videoshare_play / videoshare_stop -> página
  página -> videoshare_ended -> app (para pasar al siguiente)
"""
import re
from datetime import datetime

from PySide6.QtCore import QObject, QUrl, Signal
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest, QNetworkReply

YT_RE = re.compile(
    r"(?:https?://)?(?:www\.|m\.)?(?:youtube\.com/(?:watch\?\S*?v=|embed/|v/|shorts/|live/)|youtu\.be/)"
    r"([A-Za-z0-9_-]{11})")
TT_RE = re.compile(r"(?:https?://)?(?:www\.)?tiktok\.com/@[\w.-]+/video/(\d+)")
TT_SHORT_RE = re.compile(r"(?:https?://)?(?:vm\.tiktok\.com/\w+|vt\.tiktok\.com/\w+|(?:www\.)?tiktok\.com/t/\w+)/?")
PRIVILEGED_BADGES = ("broadcaster", "moderator", "owner")


class VideoShareManager(QObject):
    queue_changed = Signal(list)   # [texto para mostrar]
    now_playing = Signal(str)      # "" cuando no hay nada
    log = Signal(str)

    def __init__(self, settings, sio, parent=None):
        super().__init__(parent)
        self.settings = settings  # sección "videoshare" de hub_settings
        self.sio = sio
        self.queue = []
        self.current = None
        self._play_id = 0
        self.net = QNetworkAccessManager(self)

    # --- Entrada desde el chat ---
    def handle_chat(self, data):
        cmd = (self.settings["command"].strip() or "!play").lower()
        msg = (data.get("message") or "").strip()
        if not msg.lower().startswith(cmd + " "):
            return
        user = data.get("username", "alguien")
        url = msg[len(cmd):].strip().split()[0]
        privileged = any(p in str(b.get("type", "")).lower()
                         for b in data.get("badges") or [] if isinstance(b, dict)
                         for p in PRIVILEGED_BADGES)
        self.add_url(url, user, privileged)

    def add_url(self, url, user, privileged=False):
        yt = YT_RE.search(url)
        tt = TT_RE.search(url)
        if yt:
            self._add("youtube", yt.group(1), user, privileged)
        elif tt:
            self._add("tiktok", tt.group(1), user, privileged)
        elif TT_SHORT_RE.search(url):
            self._resolve_tiktok_short(url, user, privileged)
        else:
            self._log(f"❓ Link no reconocido de @{user}: {url}")

    def _resolve_tiktok_short(self, url, user, privileged):
        """vm.tiktok.com/XXXX redirige al link largo con el ID numérico del video."""
        if not url.startswith("http"):
            url = "https://" + url
        req = QNetworkRequest(QUrl(url))
        req.setAttribute(QNetworkRequest.RedirectPolicyAttribute, QNetworkRequest.NoLessSafeRedirectPolicy)
        req.setHeader(QNetworkRequest.UserAgentHeader, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        reply = self.net.head(req)

        def done():
            final_url = reply.url().toString()
            match = TT_RE.search(final_url)
            if match:
                self._add("tiktok", match.group(1), user, privileged)
            else:
                self._log(f"❓ No se pudo resolver el link corto de TikTok de @{user}")
            reply.deleteLater()

        reply.finished.connect(done)

    def _add(self, vtype, vid, user, privileged):
        cfg = self.settings
        if not cfg.get(vtype, True):
            self._log(f"🚫 {vtype} está desactivado (pedido de @{user})")
            return
        if any(v["id"] == vid for v in self.queue) or (self.current and self.current["id"] == vid):
            self._log(f"🔁 Ese video ya está en la cola (@{user})")
            return
        if not privileged:
            per_user = sum(1 for v in self.queue if v["user"].lower() == user.lower())
            if per_user >= int(cfg["max_per_user"]):
                self._log(f"📛 @{user} ya tiene {per_user} video(s) en la cola")
                return
            if len(self.queue) >= int(cfg["max_queue"]):
                self._log(f"📛 Cola llena, descartado pedido de @{user}")
                return
        self.queue.append({"type": vtype, "id": vid, "user": user})
        self._log(f"➕ @{user} pidió un video de {vtype} ({vid})")
        self._emit_queue()
        if cfg["autoplay"] and self.current is None:
            self.play_next()

    # --- Control ---
    def play_next(self):
        if not self.queue:
            self.stop()
            return
        if not self.sio.connected:
            self._log("⚠️ El servidor no está conectado, no se puede reproducir")
            return
        video = self.queue.pop(0)
        self._play_id += 1
        self.current = dict(video, playId=self._play_id)
        self.sio.emit("videoshare_play", self.current)
        self.now_playing.emit(self._describe(video))
        self._log(f"▶️ Reproduciendo pedido de @{video['user']}")
        self._emit_queue()

    def stop(self):
        self.current = None
        if self.sio.connected:
            self.sio.emit("videoshare_stop")
        self.now_playing.emit("")

    def remove(self, index):
        if 0 <= index < len(self.queue):
            self.queue.pop(index)
            self._emit_queue()

    def on_video_ended(self, data):
        # Puede llegar repetido (OBS + vista previa): solo cuenta el del video actual
        if not self.current or (data or {}).get("playId") != self.current["playId"]:
            return
        self.current = None
        self.now_playing.emit("")
        if self.settings["autoplay"]:
            self.play_next()

    def _describe(self, v):
        plat = "YT" if v["type"] == "youtube" else "TK"
        return f"[{plat}] {v['id']} (pedido por @{v['user']})"

    def _emit_queue(self):
        self.queue_changed.emit([self._describe(v) for v in self.queue])

    def _log(self, msg):
        self.log.emit(f"[{datetime.now():%H:%M:%S}] {msg}")
