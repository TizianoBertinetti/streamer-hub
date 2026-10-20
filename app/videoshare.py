"""VideoShare: los viewers piden videos de YouTube/TikTok por chat y se reproducen en OBS.

La cola vive acá; la reproducción ocurre en backend/public_videoshare/index.html (fuente de
navegador de OBS). La comunicación va por Socket.IO a través del servidor Node:
  app -> videoshare_play / videoshare_stop / videoshare_pause / videoshare_resume -> página
  página -> videoshare_ended -> app (para pasar al siguiente)

Antes de encolar un video se buscan sus datos (título, duración, si es Short, música o directo):
YouTube desde la página del video (sin API key) y TikTok desde su oEmbed. Con eso se decide
cuánto se reproduce: cada tipo (cortos, música, videos) se reproduce entero o hasta N segundos.
El corte lo hace la página del reproductor, que es la que sabe en qué segundo va.

Los pedidos de canciones son otro VideoShareManager con `channel="music"` y sus propios ajustes
(sección "songs"): cola aparte, se pide con un link o por nombre (se busca en YouTube) y la página
lo reproduce sin mostrar el video. Un video pedido pausa la canción y después sigue.
"""
import json
import re
import time
from datetime import datetime
from urllib.parse import parse_qs, quote, urlparse

from PySide6.QtCore import QObject, QTimer, QUrl, Signal
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest

from tts import has_permission, is_mod

YT_RE = re.compile(
    r"(?:https?://)?(?:www\.|m\.|music\.)?(?:youtube\.com/(?:watch\?\S*?v=|embed/|v/|shorts/|live/)|youtu\.be/)"
    r"([A-Za-z0-9_-]{11})")
TT_RE = re.compile(r"(?:https?://)?(?:www\.)?tiktok\.com/@[\w.-]+/video/(\d+)")
TT_SHORT_RE = re.compile(r"(?:https?://)?(?:vm\.tiktok\.com/\w+|vt\.tiktok\.com/\w+|(?:www\.)?tiktok\.com/t/\w+)/?")
YT_ID_RE = re.compile(r"^[A-Za-z0-9_-]{11}$")
TIME_RE = re.compile(r"^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s?)?$")
USER_AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36"
META_TIMEOUT_MS = 8000

SEARCH_URL = "https://www.youtube.com/results?sp=EgIQAQ%253D%253D&hl=es&search_query="    # sp: solo videos
# Cómo se le dice a lo pedido en cada canal: (varios, "ese ... ya está", "el ...")
NOUNS = {"video": ("videos", "Ese video", "el video"), "music": ("canciones", "Esa canción", "la canción")}

KINDS = {
    "short": "Corto",
    "music": "Música",
    "video": "Video",
}


# --- Utilidades (sin estado, se prueban en tests/test_videoshare_logic.py) ---
def parse_start(url):
    """Segundo de inicio de un link de YouTube (?t=90, ?t=1m30s, &start=90). 0 si no tiene."""
    try:
        parsed = urlparse(url if "://" in url else "https://" + url)
    except ValueError:
        return 0
    params = parse_qs(parsed.query)
    if parsed.fragment.startswith("t="):
        params.setdefault("t", [parsed.fragment[2:]])
    raw = (params.get("t") or params.get("start") or [""])[0].strip().lower()
    match = TIME_RE.match(raw)
    if not raw or not match:
        return 0
    h, m, s = (int(x) if x else 0 for x in match.groups())
    return h * 3600 + m * 60 + s


def parse_youtube_page(html):
    """Datos del video desde el HTML de youtube.com/watch (ytInitialPlayerResponse)."""
    marker = "ytInitialPlayerResponse = "
    idx = html.find(marker)
    if idx < 0:
        return None
    try:
        data, _ = json.JSONDecoder().raw_decode(html[idx + len(marker):])
    except ValueError:
        return None
    details = data.get("videoDetails") or {}
    micro = (data.get("microformat") or {}).get("playerMicroformatRenderer") or {}
    playability = data.get("playabilityStatus") or {}
    if not details:
        return None
    try:
        duration = int(details.get("lengthSeconds") or micro.get("lengthSeconds") or 0)
    except ValueError:
        duration = 0
    live_details = micro.get("liveBroadcastDetails") or {}
    return {
        "title": details.get("title", ""),
        "author": details.get("author", ""),
        "duration": duration or None,
        "category": micro.get("category", ""),
        "short": bool(micro.get("isShortsEligible")),
        "live": bool(details.get("isLive") or live_details.get("isLiveNow")),
        "was_live": bool(details.get("isLiveContent")),
        "embeddable": playability.get("playableInEmbed", True) is not False,
        "playable": playability.get("status", "OK") == "OK",
    }


def parse_clock(text):
    """«3:45» -> 225, «1:02:03» -> 3723. 0 si no es una duración."""
    parts = str(text or "").strip().split(":")
    if not 1 <= len(parts) <= 3 or not all(p.isdigit() for p in parts):
        return 0
    seconds = 0
    for part in parts:
        seconds = seconds * 60 + int(part)
    return seconds


def parse_youtube_search(html):
    """Resultados de youtube.com/results (ytInitialData) -> [{"id", "title", "duration"}], en orden.
    Los directos no traen duración: salen con 0."""
    marker = "ytInitialData = "
    idx = html.find(marker)
    if idx < 0:
        return []
    try:
        data, _ = json.JSONDecoder().raw_decode(html[idx + len(marker):])
        sections = data["contents"]["twoColumnSearchResultsRenderer"]["primaryContents"][
            "sectionListRenderer"]["contents"]
    except (ValueError, KeyError, TypeError):
        return []
    out = []
    for section in sections:
        for item in (section.get("itemSectionRenderer") or {}).get("contents") or []:
            video = item.get("videoRenderer") or {}
            if not YT_ID_RE.match(str(video.get("videoId") or "")):
                continue
            runs = (video.get("title") or {}).get("runs") or [{}]
            out.append({"id": video["videoId"], "title": runs[0].get("text", ""),
                        "duration": parse_clock((video.get("lengthText") or {}).get("simpleText"))})
    return out


def pick_result(results, max_seconds=0):
    """El primer resultado que no sea un directo ni se pase de `max_seconds` (0 = sin tope)."""
    for result in results:
        if result["duration"] and (not max_seconds or result["duration"] <= max_seconds):
            return result
    return None


VERTICAL_ASPECT = round(9 / 16, 4)


def video_aspect(width, height):
    """Ancho / alto del video según la miniatura; None si no viene o es un valor raro."""
    try:
        aspect = float(width) / float(height)
    except (TypeError, ValueError, ZeroDivisionError):
        return None
    return round(aspect, 4) if 0.4 <= aspect <= 2.4 else None


def classify(video):
    """short / music / video según el tipo y los datos que se pudieron obtener."""
    if video["type"] == "tiktok" or video.get("short") or "/shorts/" in video.get("url", ""):
        return "short"
    if (video.get("category") or "").lower() == "music" or (video.get("author") or "").endswith(" - Topic"):
        return "music"
    return "video"


def play_limit(cfg, video):
    """Segundos que se reproduce el video (0 = entero) según el tipo y la configuración."""
    rule = (cfg.get("limits") or {}).get(video.get("kind", "video")) or {}
    if rule.get("mode", "full") != "limit":
        return 0
    seconds = max(5, int(rule.get("seconds", 60)))
    remaining = (video.get("duration") or 0) - video.get("start", 0)
    if video.get("duration") and remaining <= seconds:
        return 0
    return seconds


def format_duration(seconds):
    if not seconds:
        return "?"
    seconds = int(seconds)
    h, rest = divmod(seconds, 3600)
    m, s = divmod(rest, 60)
    return f"{h}:{m:02d}:{s:02d}" if h else f"{m}:{s:02d}"


class VideoShareManager(QObject):
    queue_changed = Signal(list)   # [texto para mostrar]
    now_playing = Signal(str)      # "" cuando no hay nada
    paused_changed = Signal(bool)
    log = Signal(str)

    channel = "video"
    nouns, that, the = NOUNS["video"]
    mix_settings = None   # sección de la que sale cómo se mezclan música y video (la de "songs"); sin ella, la propia

    def __init__(self, settings, sio, parent=None, channel="video"):
        super().__init__(parent)
        self.settings = settings  # sección "videoshare" de hub_settings ("songs" en el canal de música)
        self.sio = sio
        self.channel = channel    # "video" (se ve en pantalla) o "music" (solo suena)
        self.nouns, self.that, self.the = NOUNS[channel]
        self.queue = []
        self.current = None
        self.paused = False
        self._play_id = 0
        self._pending = set()          # (tipo, id) buscando datos
        self._last_request = {}        # (plataforma, usuario) -> monotonic
        self._skip_votes = set()
        self.net = QNetworkAccessManager(self)
        self._next_timer = QTimer(self)
        self._next_timer.setSingleShot(True)
        self._next_timer.timeout.connect(self.play_next)

    # --- Entrada desde el chat ---
    def handle_chat(self, data):
        cfg = self.settings
        if not cfg.get("enabled", True):
            return
        msg = (data.get("message") or "").strip()
        lower = msg.lower()
        user = data.get("username", "alguien")
        platform = data.get("platform", "")
        badges = data.get("badges") or []

        skip_cmd = (cfg.get("skip_command") or "").strip().lower()
        if skip_cmd and lower == skip_cmd:
            self._vote_skip(platform, user, badges)
            return

        cmd = (cfg["command"].strip() or "!play").lower()
        if not lower.startswith(cmd + " "):
            return
        if self.is_user_blocked(user):
            self._log(f"🚫 Ignorado pedido de @{user} (usuario bloqueado)")
            return
        if not has_permission(cfg.get("permission", "all"), badges):
            self._log(f"🚫 @{user} no tiene permiso para pedir {self.nouns}")
            return
        privileged = is_mod(badges)
        key = (platform, user.lower())
        now = time.monotonic()
        wait = int(cfg.get("user_cooldown", 0)) - (now - self._last_request.get(key, -1e9))
        if wait > 0 and not privileged:
            self._log(f"⏱️ @{user} en cooldown ({int(wait) + 1}s restantes)")
            return
        if self.add_request(msg[len(cmd):].strip(), user, privileged):
            self._last_request[key] = now

    def is_user_blocked(self, username):
        blocked = {u.strip().lower() for u in self.settings.get("blocked_users", []) if u.strip()}
        return username.strip().lower() in blocked

    def _vote_skip(self, platform, user, badges):
        if not self.current:
            return
        if is_mod(badges):
            self._log(f"⏭️ @{user} (mod) saltó {self.the}")
            self.play_next()
            return
        if self.settings.get("requester_can_skip", True) and user.lower() == self.current["user"].lower():
            self._log(f"⏭️ @{user} saltó su pedido")
            self.play_next()
            return
        needed = int(self.settings.get("skip_votes", 0))
        if needed <= 0:
            return
        self._skip_votes.add((platform, user.lower()))
        count = len(self._skip_votes)
        if count >= needed:
            self._log(f"⏭️ El chat saltó {self.the} ({count}/{needed} votos)")
            self.play_next()
        else:
            self._log(f"🗳️ @{user} votó saltar ({count}/{needed})")

    def add_request(self, text, user, privileged=False):
        """Lo que viene después del comando: un link o, si se permite buscar, el nombre."""
        if not text:
            return False
        first = text.split()[0]
        if YT_RE.search(first) or TT_RE.search(first) or TT_SHORT_RE.search(first) \
                or not self.settings.get("search", False):
            return self.add_url(first, user, privileged)
        if not self.settings.get("youtube", True):
            self._log(f"🚫 youtube está desactivado (pedido de @{user})")
            return False
        self._search(text[:120], user, privileged)
        return True

    def _search(self, query, user, privileged):
        reply = self.net.get(self._web_request(SEARCH_URL + quote(query, safe="")))

        def done():
            results = []
            if reply.error() == reply.NetworkError.NoError:
                results = parse_youtube_search(bytes(reply.readAll()).decode("utf-8", "replace"))
            reply.deleteLater()
            self._on_search(query, results, user, privileged)

        reply.finished.connect(done)

    def _on_search(self, query, results, user, privileged):
        # Si se reproduce entera, que no elija una versión de una hora
        rule = (self.settings.get("limits") or {}).get("music") or {}
        cap = int(self.settings.get("max_length", 0)) * 60 if rule.get("mode", "full") == "full" else 0
        found = pick_result(results, cap)
        if not found:
            self._log(f"❓ No se encontró nada para «{query}» (@{user})")
            return
        self._request("youtube", found["id"], user, privileged, f"https://youtu.be/{found['id']}")

    def add_url(self, url, user, privileged=False):
        """Devuelve True si el link es válido y se va a procesar (aunque después se rechace)."""
        yt = YT_RE.search(url)
        tt = TT_RE.search(url)
        if yt:
            self._request("youtube", yt.group(1), user, privileged, url)
        elif tt:
            self._request("tiktok", tt.group(1), user, privileged, url)
        elif TT_SHORT_RE.search(url):
            self._resolve_tiktok_short(url, user, privileged)
        else:
            self._log(f"❓ Link no reconocido de @{user}: {url}")
            return False
        return True

    def _resolve_tiktok_short(self, url, user, privileged):
        """vm.tiktok.com/XXXX redirige al link largo con el ID numérico del video."""
        if not url.startswith("http"):
            url = "https://" + url
        req = QNetworkRequest(QUrl(url))
        req.setAttribute(QNetworkRequest.RedirectPolicyAttribute, QNetworkRequest.NoLessSafeRedirectPolicy)
        req.setHeader(QNetworkRequest.UserAgentHeader, USER_AGENT)
        reply = self.net.head(req)

        def done():
            final_url = reply.url().toString()
            match = TT_RE.search(final_url)
            if match:
                self._request("tiktok", match.group(1), user, privileged, final_url)
            else:
                self._log(f"❓ No se pudo resolver el link corto de TikTok de @{user}")
            reply.deleteLater()

        reply.finished.connect(done)

    # --- Validación y datos del video ---
    def _request(self, vtype, vid, user, privileged, url):
        cfg = self.settings
        if not cfg.get(vtype, True):
            self._log(f"🚫 {vtype} está desactivado (pedido de @{user})")
            return
        if (any(v["id"] == vid for v in self.queue) or (self.current and self.current["id"] == vid)
                or (vtype, vid) in self._pending):
            self._log(f"🔁 {self.that} ya está en la cola (@{user})")
            return
        if not privileged and not self._has_room(user):
            return
        video = {"type": vtype, "id": vid, "user": user, "url": url, "privileged": privileged,
                 "start": parse_start(url) if vtype == "youtube" and cfg.get("respect_start", True) else 0,
                 "title": "", "author": "", "duration": None}
        self._pending.add((vtype, vid))
        self._fetch_meta(video)

    def _has_room(self, user):
        cfg = self.settings
        per_user = sum(1 for v in self.queue if v["user"].lower() == user.lower())
        if per_user >= int(cfg["max_per_user"]):
            self._log(f"📛 @{user} ya tiene {per_user} en la cola")
            return False
        if len(self.queue) >= int(cfg["max_queue"]):
            self._log(f"📛 Cola llena, descartado pedido de @{user}")
            return False
        return True

    def _fetch_meta(self, video):
        if video["type"] == "youtube":
            url = f"https://www.youtube.com/watch?v={video['id']}&hl=es"
        else:
            full = TT_RE.search(video["url"])
            canonical = ("https://" + full.group(0).split("://")[-1]) if full                 else f"https://www.tiktok.com/@_/video/{video['id']}"
            url = "https://www.tiktok.com/oembed?url=" + quote(canonical, safe="")
        reply = self.net.get(self._web_request(url))

        def done():
            meta = None
            if reply.error() == reply.NetworkError.NoError:
                body = bytes(reply.readAll()).decode("utf-8", "replace")
                meta = self._parse_meta(video["type"], body)
            reply.deleteLater()
            self._on_meta(video, meta)

        reply.finished.connect(done)

    @staticmethod
    def _web_request(url):
        req = QNetworkRequest(QUrl(url))
        req.setHeader(QNetworkRequest.UserAgentHeader, USER_AGENT)
        req.setRawHeader(b"Accept-Language", b"es-AR,es;q=0.9")
        req.setRawHeader(b"Cookie", b"SOCS=CAI; CONSENT=YES+1")  # evita la página de consentimiento
        req.setAttribute(QNetworkRequest.RedirectPolicyAttribute, QNetworkRequest.NoLessSafeRedirectPolicy)
        req.setTransferTimeout(META_TIMEOUT_MS)
        return req

    @staticmethod
    def _parse_meta(vtype, body):
        if vtype == "youtube":
            return parse_youtube_page(body)
        try:
            data = json.loads(body)
        except ValueError:
            return None
        meta = {"title": data.get("title", ""), "author": data.get("author_name", "")}
        aspect = video_aspect(data.get("thumbnail_width"), data.get("thumbnail_height"))
        if aspect:
            meta["aspect"] = aspect
        return meta

    def _on_meta(self, video, meta):
        self._pending.discard((video["type"], video["id"]))
        if meta:
            video.update({k: meta[k] for k in ("title", "author", "duration", "category", "short", "aspect")
                          if k in meta})
        video["kind"] = classify(video)
        reason = self.reject_reason(video, meta)
        if reason:
            self._log(f"🚫 Rechazado pedido de @{video['user']}: {reason}")
            return
        # Mientras se buscaban los datos pudo llenarse la cola
        if not video["privileged"] and not self._has_room(video["user"]):
            return
        video["limit"] = play_limit(self.settings, video)
        self.queue.append(video)
        name = video["title"] or f"{video['type']} {video['id']}"
        self._log(f"➕ @{video['user']} pidió «{name}» ({KINDS[video['kind']].lower()}, "
                  f"{format_duration(video['duration'])})")
        if not meta:
            self._log("⚠️ No se pudieron obtener los datos; se reproduce igual")
        self._emit_queue()
        if self.settings["autoplay"] and self.current is None and not self._next_timer.isActive():
            self.play_next()

    def reject_reason(self, video, meta):
        cfg = self.settings
        if meta and video["type"] == "youtube":
            # Un directo en curso puede figurar como "no reproducible" o con una duración absurda
            if meta.get("live") or (meta.get("was_live") and (not meta.get("duration") or not meta.get("playable", True))):
                if not cfg.get("allow_live", False):
                    return "es un directo"
            if not meta.get("embeddable", True):
                return "el autor no permite reproducirlo fuera de YouTube"
            if not meta.get("playable", True) and not meta.get("live"):
                return "el video no está disponible"
        kind = video.get("kind", "video")
        if cfg.get("only_music", False) and kind != "music":
            return "no es música"
        if not (cfg.get("allowed_kinds") or {}).get(kind, True):
            return f"no se aceptan {KINDS[kind].lower()}s" if kind != "music" else "no se acepta música"
        rule = (cfg.get("limits") or {}).get(kind) or {}
        max_len = int(cfg.get("max_length", 0)) * 60
        if max_len and video.get("duration") and rule.get("mode", "full") == "full" \
                and video["duration"] - video.get("start", 0) > max_len:
            return f"dura {format_duration(video['duration'])} (máximo {cfg['max_length']} min)"
        haystack = f"{video.get('title', '')} {video.get('author', '')}".lower()
        for word in cfg.get("blocked_words", []):
            word = word.strip().lower()
            if word and word in haystack:
                return f"contiene una palabra bloqueada ({word})"
        return ""

    # --- Control ---
    def play_next(self):
        self._next_timer.stop()
        if not self.queue:
            self.stop()
            return
        if not self.sio.connected:
            self._log("⚠️ El servidor no está conectado, no se puede reproducir")
            return
        video = self.queue.pop(0)
        self._play_id += 1
        self._skip_votes.clear()
        self._set_paused(False)
        # Los límites se recalculan por si se cambió la configuración con el video en la cola
        video["limit"] = play_limit(self.settings, video)
        self.current = dict(video, playId=self._play_id)
        self.sio.emit("videoshare_play", self._payload(self.current))
        self.now_playing.emit(self._describe(self.current))
        detail = f" — se corta a los {video['limit']}s" if video["limit"] else ""
        self._log(f"▶️ Reproduciendo pedido de @{video['user']}{detail}")
        self._emit_queue()

    def _payload(self, v):
        cfg = self.settings
        mix = self.mix_settings if self.mix_settings is not None else cfg
        return {
            "channel": self.channel,
            "type": v["type"], "id": v["id"], "user": v["user"], "playId": v["playId"],
            "title": v.get("title", "") if cfg.get("show_title", True) else "",
            "start": int(v.get("start", 0)), "limit": int(v.get("limit", 0)),
            "tag": cfg.get("tag_mode", "always"), "tagSeconds": int(cfg.get("tag_seconds", 10)),
            "volume": int(cfg.get("volume", 100)), "fade": bool(cfg.get("fade_out", True)),
            # TikTok y Shorts: el reproductor toma la forma del video (9:16) en vez de toda la pantalla
            "vertical": cfg.get("vertical_fit", "center") if v.get("kind") == "short" else "",
            # Ancho / alto del video, para que el cuadro no deje franjas (9:16 si no se pudo saber)
            "aspect": v.get("aspect") or VERTICAL_ASPECT,
            # Música y video a la vez: es un ajuste de Canciones, pero lo llevan los pedidos de los dos canales
            "overlap": bool(mix.get("overlap", True)), "duck": int(mix.get("duck", 35)),
        }

    def stop(self):
        self._next_timer.stop()
        self.current = None
        self._set_paused(False)
        if self.sio.connected:
            self.sio.emit("videoshare_stop", {"channel": self.channel})
        self.now_playing.emit("")

    def toggle_pause(self):
        if not self.current:
            return
        self._set_paused(not self.paused)
        if self.sio.connected:
            self.sio.emit("videoshare_pause" if self.paused else "videoshare_resume", {"channel": self.channel})

    def _set_paused(self, value):
        if self.paused != value:
            self.paused = value
            self.paused_changed.emit(value)

    def set_volume(self, value):
        self.settings["volume"] = int(value)
        if self.sio.connected:
            self.sio.emit("videoshare_volume", {"volume": int(value), "channel": self.channel})

    def remove(self, index):
        if 0 <= index < len(self.queue):
            self.queue.pop(index)
            self._emit_queue()

    def move(self, index, delta):
        target = index + delta
        if 0 <= index < len(self.queue) and 0 <= target < len(self.queue):
            self.queue.insert(target, self.queue.pop(index))
            self._emit_queue()
            return target
        return index

    def clear(self):
        self.queue.clear()
        self._emit_queue()

    def on_video_ended(self, data):
        # Puede llegar repetido (OBS + vista previa): solo cuenta el del video actual, y de este canal
        if not self.current or (data or {}).get("channel", "video") != self.channel \
                or (data or {}).get("playId") != self.current["playId"]:
            return
        if (data or {}).get("reason") == "limit":
            self._log(f"✂️ Cortado a los {self.current.get('limit')}s")
        elif (data or {}).get("reason") == "error":
            self._log("⚠️ El reproductor no pudo reproducirlo, se pasa al siguiente")
        self.current = None
        self._set_paused(False)
        self.now_playing.emit("")
        if self.settings["autoplay"] and self.queue:
            gap = int(self.settings.get("gap", 0))
            if gap > 0:
                self._next_timer.start(gap * 1000)
            else:
                self.play_next()

    def _describe(self, v):
        plat = "YT" if v["type"] == "youtube" else "TK"
        name = v.get("title") or v["id"]
        if len(name) > 60:
            name = name[:57] + "…"
        length = format_duration(v.get("duration"))
        if v.get("limit"):
            length += f" → {v['limit']}s"
        kind = KINDS.get(v.get("kind", "video"), "Video")
        return f"[{plat} · {kind} · {length}] {name} — @{v['user']}"

    def _emit_queue(self):
        self.queue_changed.emit([self._describe(v) for v in self.queue])

    def _log(self, msg):
        self.log.emit(f"[{datetime.now():%H:%M:%S}] {msg}")
