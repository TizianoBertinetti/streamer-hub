"""Subir clips a YouTube (Shorts) con la API oficial (YouTube Data API v3), sin librerías extra.

Hace falta un proyecto propio de Google Cloud (gratis, una sola vez):
  1. console.cloud.google.com: crear un proyecto y habilitar «YouTube Data API v3».
  2. Pantalla de consentimiento de OAuth: tipo «Externo»; sumar tu cuenta como usuario de prueba.
  3. Credenciales -> Crear -> «ID de cliente de OAuth» -> tipo «App de escritorio» -> descargar el JSON.
  4. En la app: Clipper -> Ajustes -> YouTube -> elegir ese archivo y Conectar.

Conectar abre el navegador para dar permiso (subir videos y ver el nombre del canal). La respuesta
vuelve a un servidor local de un solo uso (127.0.0.1) y la autorización se guarda en
%APPDATA%\\Streamer Hub\\youtube.json: fuera de hub_settings.json y de las copias de seguridad.

Mientras el proyecto está «en prueba», Google vence el permiso a los 7 días (hay que volver a
conectar); pasándolo a «producción» no vence (aparece el aviso de app sin verificar, que es tuya).
YouTube publica como Short un video vertical de hasta 3 minutos. Límite: 100 subidas por día.
"""
from __future__ import annotations

import base64
import hashlib
import http.client
import json
import os
import secrets
import threading
import time
import webbrowser
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlencode, urlsplit

AUTH_URL = "https://accounts.google.com/o/oauth2/v2/auth"
TOKEN_URL = "https://oauth2.googleapis.com/token"
REVOKE_URL = "https://oauth2.googleapis.com/revoke"
API = "https://www.googleapis.com"
SCOPES = ("https://www.googleapis.com/auth/youtube.upload", "https://www.googleapis.com/auth/youtube.readonly")
PRIVACY = (("private", "Privado"), ("unlisted", "No listado"), ("public", "Público"))
CHUNK = 8 * 1024 * 1024     # múltiplo de 256 KB, como pide YouTube
CATEGORY_GAMING = "20"


class YouTubeError(Exception):
    pass


def store_path():
    base = os.environ.get("APPDATA") or os.path.expanduser("~")
    return os.path.join(base, "Streamer Hub", "youtube.json")


def read_client_file(path):
    """El JSON que baja Google Cloud -> {"client_id", "client_secret"}."""
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError) as e:
        raise YouTubeError(f"No se pudo leer el archivo: {e}") from e
    if "installed" not in data:
        if "web" in data:
            raise YouTubeError("Ese ID de cliente es de tipo «Aplicación web»: creá uno de tipo «App de escritorio».")
        raise YouTubeError("No parece el archivo de credenciales de Google Cloud.")
    inst = data["installed"]
    if not inst.get("client_id") or not inst.get("client_secret"):
        raise YouTubeError("Al archivo le falta el ID o el secreto del cliente.")
    return {"client_id": inst["client_id"], "client_secret": inst["client_secret"]}


def request(method, url, body=None, headers=None, timeout=60):
    """Un pedido HTTP sin seguir redirecciones (la subida usa 308) -> (código, encabezados, cuerpo)."""
    parts = urlsplit(url)
    conn_cls = http.client.HTTPSConnection if parts.scheme == "https" else http.client.HTTPConnection
    conn = conn_cls(parts.netloc, timeout=timeout)
    path = parts.path + (f"?{parts.query}" if parts.query else "")
    try:
        conn.request(method, path, body=body, headers=headers or {})
        resp = conn.getresponse()
        return resp.status, {k.lower(): v for k, v in resp.getheaders()}, resp.read()
    finally:
        conn.close()


def _error_text(status, body):
    try:
        err = json.loads(body.decode("utf-8")).get("error")
    except (ValueError, AttributeError):
        err = None
    reason = ""
    if isinstance(err, dict):
        errors = err.get("errors") or [{}]
        reason = errors[0].get("reason", "")
        msg = err.get("message") or reason
    else:
        msg = str(err or body[:200].decode("utf-8", "replace"))
    if reason in ("quotaExceeded", "uploadLimitExceeded", "rateLimitExceeded"):
        return "YouTube: se llegó al límite de subidas por hoy."
    if status == 401 or err == "invalid_grant":
        return "YouTube venció el permiso: volvé a conectar la cuenta."
    return f"YouTube respondió {status}: {msg}"


class YouTube:
    """La cuenta conectada y las subidas. Los métodos de red tardan: llamarlos desde un hilo."""

    def __init__(self, path=None):
        self.path = path or store_path()
        self.data = {}
        self._access = ("", 0.0)
        self._lock = threading.Lock()
        self.load()

    # --- Lo guardado ---
    def load(self):
        try:
            with open(self.path, encoding="utf-8") as f:
                self.data = json.load(f)
        except (OSError, ValueError):
            self.data = {}

    def save(self):
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        tmp = self.path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(self.data, f, indent=1)
        os.replace(tmp, self.path)

    @property
    def has_client(self):
        return bool(self.data.get("client_id") and self.data.get("client_secret"))

    @property
    def connected(self):
        return self.has_client and bool(self.data.get("refresh_token"))

    @property
    def channel(self):
        return self.data.get("channel", "")

    def set_client(self, file_path):
        client = read_client_file(file_path)
        if client["client_id"] != self.data.get("client_id"):
            self.data = dict(client)        # otro proyecto: la cuenta conectada ya no sirve
            self._access = ("", 0.0)
        self.save()

    # --- Conectar (OAuth para apps de escritorio, con PKCE) ---
    def authorize(self, open_browser=webbrowser.open, timeout=300, cancel=None):
        """Abre el navegador, espera el permiso y guarda la cuenta. Devuelve el nombre del canal."""
        if not self.has_client:
            raise YouTubeError("Primero elegí el archivo de credenciales de Google Cloud.")
        verifier = secrets.token_urlsafe(48)
        challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).rstrip(b"=").decode()
        state = secrets.token_urlsafe(16)
        got = {}

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):  # noqa: N802 - nombre de http.server
                q = parse_qs(urlsplit(self.path).query)
                if q.get("state", [""])[0] != state:
                    self.send_response(400)
                    self.end_headers()
                    return
                got["code"] = q.get("code", [""])[0]
                got["error"] = q.get("error", [""])[0]
                ok = bool(got["code"])
                page = ("<h2>Listo.</h2><p>Ya podés cerrar esta pestaña y volver a Streamer Hub.</p>" if ok else
                        "<h2>No se dio el permiso.</h2><p>Podés cerrar esta pestaña.</p>")
                body = f"<html><body style='font-family:sans-serif;margin:3em'>{page}</body></html>".encode()
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_args):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        server.timeout = 0.5
        redirect = f"http://127.0.0.1:{server.server_port}"
        url = AUTH_URL + "?" + urlencode({
            "client_id": self.data["client_id"], "redirect_uri": redirect, "response_type": "code",
            "scope": " ".join(SCOPES), "access_type": "offline", "prompt": "consent", "state": state,
            "code_challenge": challenge, "code_challenge_method": "S256",
        })
        try:
            open_browser(url)
            limit = time.time() + timeout
            while "code" not in got:
                if time.time() > limit:
                    raise YouTubeError("Se terminó el tiempo para dar el permiso.")
                if cancel is not None and cancel.is_set():
                    raise YouTubeError("Cancelado.")
                server.handle_request()
        finally:
            server.server_close()
        if not got.get("code"):
            raise YouTubeError("No se dio el permiso" + (f" ({got['error']})." if got.get("error") else "."))
        tokens = self._token_request({"grant_type": "authorization_code", "code": got["code"],
                                      "redirect_uri": redirect, "code_verifier": verifier})
        if not tokens.get("refresh_token"):
            raise YouTubeError("Google no devolvió un permiso duradero: probá conectar de nuevo.")
        self.data["refresh_token"] = tokens["refresh_token"]
        self._access = (tokens.get("access_token", ""), time.time() + float(tokens.get("expires_in", 0)) - 60)
        self.data["channel"] = self._channel_name()
        self.data["connected_at"] = time.time()
        self.save()
        return self.data["channel"]

    def disconnect(self):
        token = self.data.pop("refresh_token", None)
        self.data.pop("channel", None)
        self._access = ("", 0.0)
        self.save()
        if token:
            try:
                request("POST", REVOKE_URL, urlencode({"token": token}).encode(),
                        {"Content-Type": "application/x-www-form-urlencoded"}, timeout=10)
            except OSError:
                pass

    def _token_request(self, fields):
        body = urlencode(dict(fields, client_id=self.data["client_id"],
                              client_secret=self.data["client_secret"])).encode()
        status, _h, data = request("POST", TOKEN_URL, body, {"Content-Type": "application/x-www-form-urlencoded"})
        try:
            parsed = json.loads(data.decode("utf-8"))
        except ValueError:
            parsed = {}
        if status != 200:
            if parsed.get("error") == "invalid_grant":
                self.data.pop("refresh_token", None)
                self.save()
            raise YouTubeError(_error_text(status, data))
        return parsed

    def access_token(self, force=False):
        with self._lock:
            token, until = self._access
            if token and not force and time.time() < until:
                return token
            if not self.connected:
                raise YouTubeError("No hay ninguna cuenta de YouTube conectada.")
            got = self._token_request({"grant_type": "refresh_token", "refresh_token": self.data["refresh_token"]})
            self._access = (got["access_token"], time.time() + float(got.get("expires_in", 3600)) - 60)
            return self._access[0]

    def _api(self, method, path, body=None, headers=None):
        """Pedido a la API con el permiso (si venció, lo renueva una vez)."""
        for attempt in (0, 1):
            h = dict(headers or {}, Authorization=f"Bearer {self.access_token(force=attempt == 1)}")
            status, rh, data = request(method, API + path, body, h)
            if status != 401:
                return status, rh, data
        return status, rh, data

    def _channel_name(self):
        status, _h, data = self._api("GET", "/youtube/v3/channels?part=snippet&mine=true")
        if status != 200:
            return ""
        items = json.loads(data.decode("utf-8")).get("items") or []
        return (items[0].get("snippet") or {}).get("title", "") if items else ""

    # --- Subir ---
    def upload(self, path, title, description="", privacy="private", tags=(), progress=None, cancel=None):
        """Sube un video (subida reanudable, de a pedazos). Devuelve el id del video."""
        size = os.path.getsize(path)
        meta = {
            "snippet": {"title": (title or os.path.basename(path)).strip()[:100], "description": description[:5000],
                        "categoryId": CATEGORY_GAMING, "tags": [t for t in tags if t][:30]},
            "status": {"privacyStatus": privacy, "selfDeclaredMadeForKids": False},
        }
        status, rh, data = self._api(
            "POST", "/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status",
            json.dumps(meta).encode("utf-8"),
            {"Content-Type": "application/json; charset=UTF-8", "X-Upload-Content-Type": "video/mp4",
             "X-Upload-Content-Length": str(size)})
        if status != 200 or not rh.get("location"):
            raise YouTubeError(_error_text(status, data))
        session = rh["location"]
        sent = 0
        fails = 0
        with open(path, "rb") as f:
            while True:
                if cancel is not None and cancel.is_set():
                    raise YouTubeError("Cancelado.")
                f.seek(sent)
                chunk = f.read(CHUNK)
                end = sent + len(chunk) - 1
                headers = {"Authorization": f"Bearer {self.access_token()}", "Content-Length": str(len(chunk)),
                           "Content-Range": f"bytes {sent}-{end}/{size}" if chunk else f"bytes */{size}"}
                try:
                    status, rh, data = request("PUT", session, chunk, headers, timeout=120)
                except OSError:
                    fails += 1
                    if fails > 4:
                        raise YouTubeError("Se cortó la conexión con YouTube.") from None
                    time.sleep(2 * fails)
                    sent = self._received(session, size)
                    continue
                if status in (200, 201):
                    if progress:
                        progress(1.0)
                    return json.loads(data.decode("utf-8"))["id"]
                if status == 308:
                    rng = rh.get("range", "")
                    sent = int(rng.rsplit("-", 1)[1]) + 1 if rng else 0
                    fails = 0
                    if progress:
                        progress(sent / size)
                    continue
                if status in (500, 502, 503, 504) and fails < 4:
                    fails += 1
                    time.sleep(2 * fails)
                    sent = self._received(session, size)
                    continue
                raise YouTubeError(_error_text(status, data))

    def _received(self, session, size):
        """Cuánto del archivo ya tiene YouTube (para seguir después de un corte)."""
        try:
            status, rh, _ = request("PUT", session, b"", {"Authorization": f"Bearer {self.access_token()}",
                                                         "Content-Range": f"bytes */{size}", "Content-Length": "0"})
        except OSError:
            return 0
        rng = rh.get("range", "") if status == 308 else ""
        return int(rng.rsplit("-", 1)[1]) + 1 if rng else 0


def video_url(video_id):
    return f"https://youtu.be/{video_id}"
