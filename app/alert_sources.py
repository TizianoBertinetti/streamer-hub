"""Alertas importadas: donaciones de Streamlabs y propinas de StreamElements.

Las dos avisan en tiempo real por WebSocket con un token de la cuenta:
  Streamlabs       «Socket API Token» (streamlabs.com → Ajustes → Ajustes de API → API Tokens).
                   Es un Socket.IO viejo (Engine.IO 3): se habla a mano, con su «2» cada tantos segundos.
  StreamElements   «JWT Token» (streamelements.com → tu cuenta → Canales → Mostrar secretos).
                   Puerta Astro: se pide el tema `channel.tips`.

Solo se importan donaciones: los follows, subs y demás ya los lee la app de cada plataforma, y
tomarlos también de acá los duplicaría. Los tokens se guardan en %APPDATA%\\Streamer Hub\\
alert_sources.json: fuera de hub_settings.json y de las copias de seguridad.
"""
from __future__ import annotations

import json
import os
import threading
import time
from urllib.parse import quote

from PySide6.QtCore import QObject, Signal

SOURCES = (("streamlabs", "Streamlabs"), ("streamelements", "StreamElements"))
NAMES = dict(SOURCES)
STREAMLABS_URL = "wss://sockets.streamlabs.com/socket.io/?EIO=3&transport=websocket&token="
STREAMELEMENTS_URL = "wss://astro.streamelements.com/"


def store_path():
    base = os.environ.get("APPDATA") or os.path.expanduser("~")
    return os.path.join(base, "Streamer Hub", "alert_sources.json")


def money(amount, currency) -> str:
    """4.2, "USD" -> "USD 4.20" (sin decimales si es un número redondo)."""
    text = f"{amount:.0f}" if float(amount).is_integer() else f"{amount:.2f}"
    return f"{currency} {text}".strip()


def donation(source, username, amount, currency="", message="", amount_text="", event_id=""):
    try:
        amount = float(amount or 0)
    except (TypeError, ValueError):
        amount = 0.0
    text = str(amount_text or "").strip() or money(amount, str(currency or "").strip())
    return {"type": "donation", "platform": source, "username": str(username or "Alguien").strip() or "Alguien",
            "amount": amount, "amountText": text, "title": f"¡Donó {text}!", "message": str(message or "").strip(),
            "id": f"{source}:{event_id}" if event_id else ""}


def parse_streamlabs(payload) -> list[dict]:
    """El objeto de un `event` de Streamlabs -> donaciones (las demás alertas se ignoran)."""
    if not isinstance(payload, dict) or payload.get("type") != "donation":
        return []
    out = []
    for item in payload.get("message") or []:
        if isinstance(item, dict):
            out.append(donation("streamlabs", item.get("name") or item.get("from"), item.get("amount"),
                                item.get("currency"), item.get("message"),
                                item.get("formatted_amount") or item.get("formattedAmount"),
                                item.get("id") or item.get("_id") or payload.get("event_id")))
    return out


def parse_streamelements(msg) -> list[dict]:
    """Un mensaje de Astro -> la propina (si es del tema `channel.tips` y se cobró)."""
    if not isinstance(msg, dict) or msg.get("type") != "message" or msg.get("topic") != "channel.tips":
        return []
    data = msg.get("data") or {}
    don = data.get("donation") or {}
    if data.get("status") not in (None, "success") or not don:
        return []
    user = (don.get("user") or {}).get("username")
    return [donation("streamelements", user, don.get("amount"), don.get("currency"), don.get("message"),
                     event_id=data.get("_id") or msg.get("id"))]


def _ws_connect(url, timeout=20):
    import websocket
    return websocket.create_connection(url, timeout=timeout)


class _Worker(threading.Thread):
    """Una conexión que se rearma sola. `on_event(dict)` y `on_status(estado, texto)` corren en este hilo."""

    def __init__(self, source, token, on_event, on_status, connect=_ws_connect, sleep=None):
        super().__init__(daemon=True, name=f"alertas-{source}")
        self.source, self.token = source, token
        self.on_event, self.on_status = on_event, on_status
        self.connect = connect
        self.stop_flag = threading.Event()
        self.sleep = sleep or self.stop_flag.wait
        self.ws = None

    def stop(self):
        self.stop_flag.set()
        ws = self.ws
        if ws is not None:
            try:
                ws.close()
            except Exception:  # noqa: BLE001 - ya estaba cerrado
                pass

    def run(self):
        delay = 5
        while not self.stop_flag.is_set():
            self.on_status("idle", "Conectando…")
            try:
                self.ws = self.connect(self._url())
                fatal = self._session()
                delay = 5
            except Exception as e:  # noqa: BLE001 - red caída, token inválido, etc.: se reintenta
                fatal = None
                if not self.stop_flag.is_set():
                    self.on_status("warn", f"Sin conexión ({str(e)[:90] or type(e).__name__}). Reintenta en {delay} s.")
            finally:
                ws, self.ws = self.ws, None
                if ws is not None:
                    try:
                        ws.close()
                    except Exception:  # noqa: BLE001
                        pass
            if self.stop_flag.is_set():
                break
            if fatal:
                self.on_status("error", fatal)       # token rechazado: reintentar no lo arregla
                return
            self.sleep(delay)
            delay = min(delay * 2, 120)
        self.on_status("idle", "Desconectado")

    def _url(self):
        return STREAMLABS_URL + quote(self.token, safe="") if self.source == "streamlabs" else STREAMELEMENTS_URL

    def _session(self):
        """Atiende la conexión hasta que se corta. Devuelve un texto si el token fue rechazado."""
        return self._streamlabs() if self.source == "streamlabs" else self._streamelements()

    def _streamlabs(self):
        import websocket
        ws = self.ws
        interval, last_ping = 25.0, time.time()
        ws.settimeout(5)
        while not self.stop_flag.is_set():
            try:
                raw = ws.recv()
            except websocket.WebSocketTimeoutException:
                raw = None
            if time.time() - last_ping >= interval:      # en Engine.IO 3 el que pregunta es el cliente
                ws.send("2")
                last_ping = time.time()
            if raw is None:
                continue
            if raw == "":
                raise ConnectionError("se cortó")
            if raw.startswith("0"):
                try:
                    interval = max(5.0, json.loads(raw[1:]).get("pingInterval", 25000) / 1000)
                except ValueError:
                    pass
            elif raw.startswith("40"):
                self.on_status("ok", "Conectado")
            elif raw.startswith("44"):
                return "Streamlabs rechazó el token: copialo de nuevo."
            elif raw.startswith("42"):
                try:
                    name, payload = (json.loads(raw[2:]) + [None])[:2]
                except ValueError:
                    continue
                if name == "event":
                    for ev in parse_streamlabs(payload):
                        self.on_event(ev)
        return None

    def _streamelements(self):
        ws = self.ws
        ws.send(json.dumps({"type": "subscribe", "nonce": "tips",
                            "data": {"topic": "channel.tips", "token": self.token, "token_type": "jwt"}}))
        ws.settimeout(None)
        while not self.stop_flag.is_set():
            raw = ws.recv()         # los ping del servidor los contesta la librería
            if raw == "":
                raise ConnectionError("se cortó")
            try:
                msg = json.loads(raw)
            except ValueError:
                continue
            if not isinstance(msg, dict):
                continue
            if msg.get("type") == "response":
                if msg.get("error"):
                    return "StreamElements rechazó el token: copiá de nuevo el JWT."
                self.on_status("ok", "Conectado")
            for ev in parse_streamelements(msg):
                self.on_event(ev)
        return None


class ExternalAlerts(QObject):
    """Las dos fuentes. Las señales salen de los hilos de red: conectarlas a métodos de un QObject."""

    event = Signal(dict)                    # donación lista para mostrar
    status = Signal(str, str, str)          # fuente, estado ("ok" | "warn" | "error" | "idle"), texto

    def __init__(self, path=None, connect=_ws_connect, parent=None):
        super().__init__(parent)
        self.path = path or store_path()
        self.connect = connect
        self.tokens = {}
        self.workers = {}
        self.states = {key: ("idle", "Desconectado") for key, _ in SOURCES}
        self._seen = []
        self._lock = threading.Lock()
        try:
            with open(self.path, encoding="utf-8") as f:
                data = json.load(f)
            self.tokens = {k: str(v) for k, v in data.items() if k in NAMES and v}
        except (OSError, ValueError, AttributeError):
            self.tokens = {}

    def _save(self):
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.tokens, f, indent=1)
        os.replace(tmp, self.path)

    def start(self):
        """Al abrir la app: conecta las fuentes que tienen token guardado."""
        for source in self.tokens:
            self._spawn(source)

    def set_token(self, source, token):
        """Guarda el token y (re)conecta; vacío = desconectar y olvidarlo."""
        token = "".join(str(token).split())
        self.disconnect(source)
        if token:
            self.tokens[source] = token
            self._save()
            self._spawn(source)
        else:
            self.tokens.pop(source, None)
            self._save()

    def disconnect(self, source):
        worker = self.workers.pop(source, None)
        if worker is not None:
            worker.stop()
        self._set_status(source, "idle", "Desconectado")

    def shutdown(self):
        for source in list(self.workers):
            self.workers.pop(source).stop()

    def _spawn(self, source):
        worker = _Worker(source, self.tokens[source], self._on_event,
                         lambda state, text, s=source: self._worker_status(s, state, text), connect=self.connect)
        self.workers[source] = worker
        worker.start()

    def _worker_status(self, source, state, text):
        if self.workers.get(source) is threading.current_thread():      # no pisa el de una conexión nueva
            self._set_status(source, state, text)

    def _set_status(self, source, state, text):
        self.states[source] = (state, text)
        self.status.emit(source, state, text)

    def _on_event(self, ev):
        with self._lock:                    # al reconectar pueden repetir el último: no se muestra dos veces
            if ev.get("id"):
                if ev["id"] in self._seen:
                    return
                self._seen.append(ev["id"])
                del self._seen[:-200]
        self.event.emit(ev)
