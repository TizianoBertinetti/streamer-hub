"""Fuentes de video del Clipper.

KickChannelSource   cualquier canal de Kick en vivo. Pide los datos del canal a la API pública
                    (kick.com/api/v2/channels/<canal>), baja el stream (HLS) en pedazos de ~2 s a una
                    carpeta temporal (cada pedazo trae su hora exacta: EXT-X-PROGRAM-DATE-TIME) y
                    guarda los últimos minutos; lee el chat por el websocket público de Kick (Pusher)
                    y mide el volumen de la voz de cada pedazo (clip_audio.py).
                    Kick solo deja ~30 s hacia atrás, por eso el buffer propio.
ObsSource           tu stream: el replay buffer de OBS (obs-websocket). Al cortar, guarda el replay
                    y recorta la parte del momento.

Los hilos de red avisan con señales de Qt (llegan al hilo principal) y el corte (`cut`) corre en
el pool del ClipperEngine.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid
from collections import deque
from datetime import datetime
from urllib.parse import quote, urljoin

from PySide6.QtCore import QObject, Signal

import clip_render as render
import hub_log

UA = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) "
      "Chrome/130.0 Safari/537.36")
# Kick cambia cada tanto la clave de su chat (Pusher): se le pide la vigente y, si falla, va la última conocida
PUSHER_KEY, PUSHER_CLUSTER = "34bf7a0ff419a2a775b9", "us2"
REALTIME_URL = "https://web.kick.com/api/v1/realtime/channels/{}/chat/connection"


def pusher_url(key=PUSHER_KEY, cluster=PUSHER_CLUSTER):
    return f"wss://ws-{cluster}.pusher.com/app/{key}?protocol=7&client=js&version=8.4.0&flash=false"


def parse_realtime(body):
    """(clave, cluster) de la respuesta de Kick, o None si no ofrece Pusher."""
    try:
        for conn in json.loads(body)["data"]["connections"]:
            cred = conn.get("credentials") or {}
            if conn.get("provider") == "pusher" and cred.get("app_key") and cred.get("cluster"):
                return cred["app_key"], cred["cluster"]
    except (ValueError, KeyError, TypeError, AttributeError):
        pass
    return None


def chat_url(channel_id, timeout=10):
    body = json.dumps({"client": {"id": str(uuid.uuid4()), "type": "web"},
                       "capabilities": {"accepted_providers": [{"provider": "pusher"}]}}).encode()
    req = urllib.request.Request(REALTIME_URL.format(channel_id), data=body, method="POST", headers={
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
        "Content-Type": "application/json", "Accept": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            found = parse_realtime(r.read().decode("utf-8", "replace"))
    except (OSError, ValueError):
        found = None
    return pusher_url(*found) if found else pusher_url()
QUALITIES = (("best", "La mejor (fuente)"), ("720", "720p"), ("480", "480p"))
QUALITY_NAMES = dict(QUALITIES)
_EMOTE = re.compile(r"\[emote:\d+:([^\]]+)\]")
_SLUG = re.compile(r"^(?:https?://)?(?:www\.)?(?:kick\.com/)?([A-Za-z0-9_\-]+)/?$")


def clean_slug(text) -> str:
    """"https://kick.com/Spreen" o "spreen" -> "spreen" ("" si no parece un canal)."""
    m = _SLUG.match(str(text or "").strip())
    return m.group(1).lower() if m else ""


def http_get(url, timeout=10) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": UA, "Accept": "*/*"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


def fetch_channel(slug) -> dict:
    safe_slug = quote(str(slug or ""), safe="")
    return json.loads(http_get(f"https://kick.com/api/v2/channels/{safe_slug}").decode("utf-8"))


def parse_pdt(text):
    """"2026-10-09T02:26:07.901Z" -> segundos desde 1970 (None si no se entiende)."""
    try:
        return datetime.fromisoformat(str(text).strip().replace("Z", "+00:00")).timestamp()
    except ValueError:
        return None


def parse_master(text, base=""):
    """Lista maestra HLS -> variantes [{url, bandwidth, height, fps, name}] de mayor a menor."""
    variants = []
    lines = [l.strip() for l in str(text).splitlines()]
    for i, line in enumerate(lines):
        if not line.startswith("#EXT-X-STREAM-INF"):
            continue
        uri = next((l for l in lines[i + 1:] if l and not l.startswith("#")), "")
        attrs = dict(re.findall(r'([A-Z\-]+)=("[^"]*"|[^,]*)', line.split(":", 1)[1]))
        res = attrs.get("RESOLUTION", "0x0").strip('"')
        try:
            height = int(res.split("x")[1])
        except (IndexError, ValueError):
            height = 0
        variants.append({
            "url": urljoin(base, uri), "bandwidth": int(attrs.get("BANDWIDTH", "0") or 0), "height": height,
            "fps": float(attrs.get("FRAME-RATE", "0") or 0), "name": attrs.get("VIDEO", "").strip('"'),
        })
    return sorted(variants, key=lambda v: (v["height"], v["bandwidth"]), reverse=True)


def pick_variant(variants, quality="best"):
    if not variants:
        return None
    if quality in ("720", "480"):
        want = int(quality)
        fit = [v for v in variants if v["height"] <= want]
        return fit[0] if fit else variants[-1]
    return variants[0]


def parse_media(text, base=""):
    """Lista de un stream HLS -> (segmentos [{seq, uri, dur, pdt}], duración objetivo, terminó)."""
    seq = 0
    target = 2.0
    segments = []
    dur = None
    pdt = None
    ended = False
    for line in str(text).splitlines():
        line = line.strip()
        if line.startswith("#EXT-X-MEDIA-SEQUENCE:"):
            seq = int(line.split(":", 1)[1] or 0)
        elif line.startswith("#EXT-X-TARGETDURATION:"):
            target = float(line.split(":", 1)[1] or 2)
        elif line.startswith("#EXT-X-PROGRAM-DATE-TIME:"):
            pdt = parse_pdt(line.split(":", 1)[1])
        elif line.startswith("#EXTINF:"):
            dur = float(line.split(":", 1)[1].split(",")[0] or 0)
        elif line.startswith("#EXT-X-ENDLIST"):
            ended = True
        elif line and not line.startswith("#"):
            segments.append({"seq": seq, "uri": urljoin(base, line), "dur": dur or target, "pdt": pdt})
            seq += 1
            dur = None
            pdt = None
    # Los que no traen hora la heredan del anterior
    for prev, seg in zip(segments, segments[1:]):
        if seg["pdt"] is None and prev["pdt"] is not None:
            seg["pdt"] = prev["pdt"] + prev["dur"]
    return segments, target, ended


def cut_segments(segs, start, end, dest):
    """Pega pedazos (seq, hora de inicio, duración, archivo) seguidos y corta [start, end] (horas reales)."""
    tmp = dest + ".ts"
    try:
        with open(tmp, "wb") as out:
            for it in segs:
                try:
                    with open(it[3], "rb") as f:
                        shutil.copyfileobj(f, out)
                except OSError:
                    pass
        first = segs[0][1]
        ok, err = render.cut_copy(tmp, dest, start - first, end - max(start, first))
    finally:
        try:
            os.remove(tmp)
        except OSError:
            pass
    return ok, err or "ffmpeg no generó el archivo"


class SegmentBuffer:
    """Los últimos minutos del stream en disco: pedazos con su hora de inicio y duración."""

    def __init__(self, folder, keep=150):
        self.folder = folder
        self.keep = keep
        self.items = deque()      # (seq, pdt, dur, path)
        self.lock = threading.Lock()

    def reset(self):
        with self.lock:
            self.items.clear()
        shutil.rmtree(self.folder, ignore_errors=True)
        os.makedirs(self.folder, exist_ok=True)

    def add(self, seq, pdt, dur, data):
        path = os.path.join(self.folder, f"{seq}.ts")
        try:
            with open(path, "wb") as f:
                f.write(data)
        except OSError:
            return
        with self.lock:
            if self.items and (pdt < self.items[-1][1] - 1 or seq <= self.items[-1][0]):
                # Otra transmisión o un salto: lo viejo ya no sirve para cortar junto con lo nuevo
                old = list(self.items)
                self.items.clear()
                self._delete(old)
            self.items.append((seq, pdt, dur, path))
            drop = []
            while self.items and self.items[-1][1] + self.items[-1][2] - self.items[0][1] > self.keep:
                drop.append(self.items.popleft())
        self._delete(drop)

    @staticmethod
    def _delete(items):
        for it in items:
            try:
                os.remove(it[3])
            except OSError:
                pass

    def span(self):
        with self.lock:
            if not self.items:
                return None
            return self.items[0][1], self.items[-1][1] + self.items[-1][2]

    def covering(self, start, end):
        with self.lock:
            return [it for it in self.items if it[1] + it[2] > start and it[1] < end]


class KickChat(threading.Thread):
    """Chat público de un canal de Kick (Pusher). Llama a los callbacks desde su hilo."""

    def __init__(self, chatroom_id, channel_id, on_chat, on_event, on_state):
        super().__init__(daemon=True, name=f"kick-chat-{chatroom_id}")
        self.chatroom_id = chatroom_id
        self.channel_id = channel_id
        self.on_chat, self.on_event, self.on_state = on_chat, on_event, on_state
        self._stop = threading.Event()
        self._ws = None

    def stop(self):
        self._stop.set()
        try:
            if self._ws:
                self._ws.close()
        except Exception:  # noqa: BLE001, S110 - al cerrar: si ya estaba cerrado no importa
            pass

    def run(self):
        import websocket
        while not self._stop.is_set():
            self._ws = websocket.WebSocketApp(chat_url(self.channel_id), on_message=self._message,
                                              on_close=lambda *_: self.on_state(False))
            try:
                self._ws.run_forever(ping_interval=0)
            except Exception as e:  # noqa: BLE001 - cualquier corte del socket: se anota y se reconecta
                hub_log.write(f"[Clipper] Se cortó el chat de Kick ({type(e).__name__}: {e}); reconectando")
            self.on_state(False)
            self._stop.wait(5)

    def _message(self, ws, raw):
        try:
            msg = json.loads(raw)
        except ValueError:
            return
        ev = msg.get("event", "")
        if ev == "pusher:connection_established":
            for ch in (f"chatrooms.{self.chatroom_id}.v2", f"channel.{self.channel_id}"):
                ws.send(json.dumps({"event": "pusher:subscribe", "data": {"auth": "", "channel": ch}}))
            return
        if ev == "pusher:ping":
            ws.send(json.dumps({"event": "pusher:pong", "data": {}}))
            return
        if ev == "pusher_internal:subscription_succeeded":
            self.on_state(True)
            return
        data = msg.get("data")
        if isinstance(data, str):
            try:
                data = json.loads(data)
            except ValueError:
                data = {}
        if not isinstance(data, dict):
            return
        now = time.time()
        if ev == "App\\Events\\ChatMessageEvent":
            sender = data.get("sender") or {}
            ident = sender.get("identity") or {}
            badges = list(ident.get("badges") or []) + list(ident.get("badges_v2") or [])
            text = _EMOTE.sub(r"\1", str(data.get("content") or ""))
            self.on_chat(str(sender.get("username") or ""), text, badges, now)
        elif ev == "App\\Events\\GiftedSubscriptionsEvent":
            users = data.get("gifted_usernames") or []
            n = len(users) or int(data.get("quantity") or 1)
            self.on_event("gift", str(data.get("gifter_username") or data.get("username") or ""), n, now)
        elif ev == "App\\Events\\StreamHostEvent":
            self.on_event("raid", str(data.get("host_username") or ""), int(data.get("number_viewers") or 0), now)


class KickChannelSource(QObject):
    """Un canal de Kick: graba su stream en un buffer y lee su chat."""

    chat = Signal(str, str, str, float)              # fuente, usuario, texto, hora
    audio = Signal(str, object)                       # fuente, [(hora, dB)] de la voz de un pedazo
    event = Signal(str, str, str, float, float)       # fuente, tipo, usuario, cantidad, hora
    status_changed = Signal(str)                      # fuente

    def __init__(self, slug, quality="best", keep=150, cache_dir=None, parent=None):
        super().__init__(parent)
        self.slug = clean_slug(slug) or str(slug)
        self.id = f"kick:{self.slug}"
        self.name = self.slug
        self.quality = quality
        self.live = False
        self.chat_ok = False
        self.status = "starting"
        self.status_text = "Conectando…"
        self.title = ""
        self.viewers = 0
        self.height = 0
        self.delay = 6.0
        self.listen = True          # medir el volumen de la voz de cada pedazo
        base = cache_dir or os.path.join(tempfile.gettempdir(), "streamer_hub_clipper")
        self.buffer = SegmentBuffer(os.path.join(base, self.slug), keep)
        self._stop = threading.Event()
        self._thread = None
        self._chat = None

    # --- Interfaz del ClipperEngine ---
    def available_until(self):
        span = self.buffer.span()
        return span[1] if span else None

    def buffered(self) -> float:
        span = self.buffer.span()
        return span[1] - span[0] if span else 0.0

    def cut(self, start, end, dest):
        segs = self.buffer.covering(start, end)
        if not segs:
            return False, "esa parte ya no está en el buffer"
        return cut_segments(segs, start, end, dest)

    # --- Ciclo de vida ---
    def start(self):
        self.buffer.reset()
        self._thread = threading.Thread(target=self._run, daemon=True, name=f"kick-rec-{self.slug}")
        self._thread.start()

    def stop(self):
        self._stop.set()
        if self._chat:
            self._chat.stop()
        with self.buffer.lock:
            self.buffer.items.clear()
        shutil.rmtree(self.buffer.folder, ignore_errors=True)

    def _set(self, status, text, live=None):
        self.status, self.status_text = status, text
        if live is not None:
            self.live = live
        self.status_changed.emit(self.id)

    def _run(self):
        while not self._stop.is_set():
            try:
                info = fetch_channel(self.slug)
            except urllib.error.HTTPError as e:
                self._set("error", "No existe ese canal" if e.code == 404 else f"Kick respondió {e.code}", False)
                self._stop.wait(60 if e.code == 404 else 20)
                continue
            except (OSError, ValueError):
                self._set("error", "Sin conexión con Kick", False)
                self._stop.wait(15)
                continue
            self.name = str((info.get("user") or {}).get("username") or self.slug)
            self._ensure_chat(info)
            stream = info.get("livestream") or {}
            if not stream or not stream.get("is_live") or not info.get("playback_url"):
                self._set("idle", "Fuera de línea", False)
                self._stop.wait(30)
                continue
            self.title = str(stream.get("session_title") or "")
            self.viewers = int(stream.get("viewer_count") or 0)
            try:
                master_url = info["playback_url"]
                variants = parse_master(http_get(master_url).decode("utf-8", "replace"), master_url)
            except (OSError, ValueError):
                self._set("error", "No se pudo abrir el stream", False)
                self._stop.wait(10)
                continue
            variant = pick_variant(variants, self.quality)
            if not variant:
                self._set("error", "El stream no trae video", False)
                self._stop.wait(20)
                continue
            self.height = variant["height"]
            self._record(variant["url"])

    def _record(self, url):
        last_seq = -1
        fails = 0
        refresh_at = time.time() + 120
        while not self._stop.is_set():
            try:
                segments, target, ended = parse_media(http_get(url, timeout=8).decode("utf-8", "replace"), url)
                fails = 0
            except (OSError, ValueError):
                fails += 1
                if fails >= 3:
                    self._set("error", "Se cortó el stream, reintentando…", False)
                    return
                self._stop.wait(1.5)
                continue
            if ended:
                self._set("idle", "Terminó la transmisión", False)
                return
            for seg in segments:
                if self._stop.is_set():
                    break
                span = self.buffer.span()
                if seg["pdt"] is not None and span and seg["pdt"] < span[1] - 0.5:
                    continue        # ya lo tenemos (al volver a abrir el stream se repiten)
                if seg["pdt"] is None and seg["seq"] <= last_seq:
                    continue
                try:
                    data = http_get(seg["uri"], timeout=10)
                except (OSError, ValueError):
                    continue
                now = time.time()
                pdt = seg["pdt"] if seg["pdt"] is not None else now - self.delay - seg["dur"]
                self.buffer.add(seg["seq"], pdt, seg["dur"], data)
                last_seq = seg["seq"]
                if self.listen and render.ffmpeg_bin():
                    import clip_audio
                    points = clip_audio.loudness(data, timeout=10)
                    if points:
                        self.audio.emit(self.id, [(pdt + off, db) for off, db in points])
                lag = now - (pdt + seg["dur"])
                if 0 < lag < 60:
                    # Lo que tarda en llegar el video es parecido a lo que ve el chat
                    self.delay += (lag + 1.5 - self.delay) * 0.2
            if not self.live or self.status != "live":
                self._set("live", f"En vivo · {self.height}p", True)
            if time.time() > refresh_at:
                return      # cada tanto vuelve a pedir los datos del canal (título, viewers, link nuevo)
            self._stop.wait(max(0.7, target / 2))

    def _ensure_chat(self, info):
        if self._chat is not None:
            return
        room = (info.get("chatroom") or {}).get("id")
        if not room:
            return
        self._chat = KickChat(room, info.get("id"), self._on_chat, self._on_event, self._on_chat_state)
        self._chat.start()

    def _on_chat(self, user, text, badges, t):
        self.chat.emit(self.id, user, text, t)

    def _on_event(self, kind, user, amount, t):
        self.event.emit(self.id, kind, user, float(amount), t)

    def _on_chat_state(self, ok):
        if ok != self.chat_ok:
            self.chat_ok = ok
            self.status_changed.emit(self.id)


class ObsSource(QObject):
    """Tu stream, desde el replay buffer de OBS."""

    status_changed = Signal(str)

    def __init__(self, obs, settings, parent=None):
        super().__init__(parent)
        self.obs = obs
        self.settings = settings     # settings["clipper"]["own"]
        self.id = "obs"
        self.name = "Mi stream"
        self.live = False
        self.status = "idle"
        self.status_text = "OBS desconectado"
        self.chat_ok = True
        self._stop = threading.Event()
        self._lock = threading.Lock()
        self._thread = threading.Thread(target=self._watch, daemon=True, name="clipper-obs")

    @property
    def delay(self):
        return float(self.settings.get("delay", 5))

    def start(self):
        self._thread.start()

    def stop(self):
        self._stop.set()

    def _watch(self):
        while not self._stop.is_set():
            if not getattr(self.obs, "is_connected", False):
                live, status, text = False, "idle", "OBS desconectado"
            else:
                active = self.obs.replay_buffer_active()
                if active is None:
                    live, status, text = False, "error", "OBS no tiene replay buffer"
                elif active:
                    live, status, text = True, "live", "Replay buffer activo"
                else:
                    live, status, text = False, "warn", "Replay buffer apagado"
            if (live, status, text) != (self.live, self.status, self.status_text):
                self.live, self.status, self.status_text = live, status, text
                self.status_changed.emit(self.id)
            self._stop.wait(3)

    def available_until(self):
        return time.time() - 0.5 if self.live else None

    def cut(self, start, end, dest):
        with self._lock:     # dos momentos seguidos no guardan el replay a la vez
            before = self.obs.last_replay_path()
            saved_at = time.time()
            ok, msg = self.obs.save_replay_buffer()
            if not ok:
                return False, msg
            path = ""
            for _ in range(40):
                time.sleep(0.5)
                path = self.obs.last_replay_path()
                if path and path != before and os.path.exists(path):
                    size = os.path.getsize(path)
                    time.sleep(0.6)
                    if os.path.getsize(path) == size:
                        break
            else:
                return False, "OBS no avisó dónde guardó el replay"
            length = render.probe(path).get("duration", 0)
            if not length:
                return False, "no se pudo leer el replay de OBS"
            offset = length - (saved_at - start)
            ok, err = render.cut_copy(path, dest, max(0.0, offset), end - start + min(0.0, offset))
            if ok and self.settings.get("delete_replay", True):
                try:
                    os.remove(path)
                except OSError:
                    pass
            return ok, err or "ffmpeg no generó el archivo"
