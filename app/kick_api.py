"""Escribir en el chat de Kick y moderar con la API oficial (docs.kick.com), sin librerías extra.

Hace falta una app propia de Kick (gratis, una sola vez):
  1. kick.com → Ajustes → Desarrollador → crear una app.
  2. En «Redirect URL» poner exactamente  http://localhost:38475
  3. Permisos (scopes): leer usuario, escribir en el chat y moderar bans.
  4. Copiar el Client ID y el Client Secret en MultiChat → Escribir y moderar, y Conectar.

Conectar abre el navegador para dar permiso. La respuesta vuelve a un servidor local de un solo uso
y la autorización se guarda en %APPDATA%\\Streamer Hub\\kick.json: fuera de hub_settings.json y de
las copias de seguridad. Kick cambia el permiso duradero cada vez que se renueva: se guarda siempre.
"""
from __future__ import annotations

import base64
import hashlib
import json
import os
import secrets
import threading
import time
import webbrowser
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlencode, urlsplit

from youtube_upload import request

REDIRECT_PORT = 38475
REDIRECT = f"http://localhost:{REDIRECT_PORT}"
SCOPES = ("user:read", "chat:write", "moderation:ban")
MAX_MESSAGE = 500


class KickError(Exception):
    pass


def store_path():
    base = os.environ.get("APPDATA") or os.path.expanduser("~")
    return os.path.join(base, "Streamer Hub", "kick.json")


class KickAccount:
    """La cuenta conectada. Los métodos de red tardan: llamarlos desde un hilo."""

    auth_url = "https://id.kick.com/oauth/authorize"
    token_url = "https://id.kick.com/oauth/token"
    api = "https://api.kick.com/public/v1"

    def __init__(self, path=None):
        self.path = path or store_path()
        self.data = {}
        self._access = ("", 0.0)
        self._lock = threading.Lock()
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
    def name(self):
        return self.data.get("name", "")

    def set_client(self, client_id, client_secret):
        client_id, client_secret = client_id.strip(), client_secret.strip()
        if not client_id or not client_secret:
            raise KickError("Faltan el Client ID o el Client Secret de tu app de Kick.")
        if client_id != self.data.get("client_id"):
            self.data = {}                      # otra app: la cuenta conectada ya no sirve
            self._access = ("", 0.0)
        self.data.update(client_id=client_id, client_secret=client_secret)
        self.save()

    # --- Conectar (OAuth 2.1 con PKCE) ---
    def authorize(self, open_browser=webbrowser.open, timeout=300, cancel=None, port=REDIRECT_PORT):
        """Abre el navegador, espera el permiso y guarda la cuenta. Devuelve el nombre de usuario."""
        if not self.has_client:
            raise KickError("Primero cargá el Client ID y el Client Secret de tu app de Kick.")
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
                page = ("<h2>Listo.</h2><p>Ya podés cerrar esta pestaña y volver a Streamer Hub.</p>" if got["code"]
                        else "<h2>No se dio el permiso.</h2><p>Podés cerrar esta pestaña.</p>")
                body = f"<html><body style='font-family:sans-serif;margin:3em'>{page}</body></html>".encode()
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_args):
                pass

        try:
            server = HTTPServer(("127.0.0.1", port), Handler)
        except OSError as e:
            raise KickError(f"El puerto {port} está ocupado por otro programa: cerralo y probá de nuevo.") from e
        server.timeout = 0.5
        redirect = f"http://localhost:{server.server_port}"
        url = self.auth_url + "?" + urlencode({
            "client_id": self.data["client_id"], "redirect_uri": redirect, "response_type": "code",
            "scope": " ".join(SCOPES), "state": state, "code_challenge": challenge, "code_challenge_method": "S256",
        })
        try:
            open_browser(url)
            limit = time.time() + timeout
            while "code" not in got:
                if time.time() > limit:
                    raise KickError("Se terminó el tiempo para dar el permiso.")
                if cancel is not None and cancel.is_set():
                    raise KickError("Cancelado.")
                server.handle_request()
        finally:
            server.server_close()
        if not got.get("code"):
            raise KickError("No se dio el permiso" + (f" ({got['error']})." if got.get("error") else "."))
        self._store_tokens(self._token_request({"grant_type": "authorization_code", "code": got["code"],
                                                "redirect_uri": redirect, "code_verifier": verifier}))
        if not self.connected:
            raise KickError("Kick no devolvió un permiso duradero: probá conectar de nuevo.")
        self.data["name"], self.data["user_id"] = self._whoami()
        self.save()
        return self.data["name"]

    def disconnect(self):
        for key in ("refresh_token", "name", "user_id"):
            self.data.pop(key, None)
        self._access = ("", 0.0)
        self.save()

    def _store_tokens(self, tokens):
        if tokens.get("refresh_token"):
            self.data["refresh_token"] = tokens["refresh_token"]
        self._access = (tokens.get("access_token", ""), time.time() + float(tokens.get("expires_in", 0)) - 60)
        self.save()

    def _token_request(self, fields):
        body = urlencode(dict(fields, client_id=self.data["client_id"],
                              client_secret=self.data["client_secret"])).encode()
        try:
            status, _h, data = request("POST", self.token_url, body,
                                       {"Content-Type": "application/x-www-form-urlencoded"}, timeout=20)
        except OSError as e:
            raise KickError(f"No se pudo hablar con Kick: {e}") from e
        try:
            parsed = json.loads(data.decode("utf-8"))
        except ValueError:
            parsed = {}
        if status != 200:
            if status in (400, 401) and fields.get("grant_type") == "refresh_token":
                self.data.pop("refresh_token", None)
                self.save()
                raise KickError("Kick venció el permiso: volvé a conectar la cuenta.")
            raise KickError(f"Kick rechazó la conexión ({status}): revisá el Client ID, el Secret y la Redirect URL.")
        return parsed

    def access_token(self, force=False):
        with self._lock:
            token, until = self._access
            if token and not force and time.time() < until:
                return token
            if not self.connected:
                raise KickError("No hay ninguna cuenta de Kick conectada.")
            self._store_tokens(self._token_request({"grant_type": "refresh_token",
                                                    "refresh_token": self.data["refresh_token"]}))
            return self._access[0]

    def _call(self, method, path, body=None):
        """Pedido a la API con el permiso (si venció, lo renueva una vez) -> datos de la respuesta."""
        payload = json.dumps(body).encode("utf-8") if body is not None else None
        for attempt in (0, 1):
            headers = {"Authorization": f"Bearer {self.access_token(force=attempt == 1)}", "Accept": "application/json"}
            if payload is not None:
                headers["Content-Type"] = "application/json"
            try:
                status, _h, data = request(method, self.api + path, payload, headers, timeout=20)
            except OSError as e:
                raise KickError(f"No se pudo hablar con Kick: {e}") from e
            if status != 401:
                break
        try:
            parsed = json.loads(data.decode("utf-8")) if data else {}
        except ValueError:
            parsed = {}
        if status >= 300:
            why = {401: "el permiso venció: volvé a conectar la cuenta",
                   403: "esa cuenta no tiene permiso para hacerlo en este canal",
                   404: "no se encontró el canal o el usuario",
                   429: "demasiados pedidos seguidos: esperá un momento"}.get(status)
            raise KickError(f"Kick respondió {status}: {why or (parsed.get('message') if isinstance(parsed, dict) else '') or 'error'}.")
        return parsed.get("data") if isinstance(parsed, dict) else None

    def _whoami(self):
        try:
            users = self._call("GET", "/users") or []
            return str(users[0].get("name", "")), users[0].get("user_id")
        except (KickError, IndexError, AttributeError):
            return "", None

    # --- Chat y moderación ---
    def send(self, broadcaster_id, text):
        """Escribe en el chat del canal como la cuenta conectada."""
        text = " ".join(str(text).split())[:MAX_MESSAGE]
        if not text:
            raise KickError("El mensaje está vacío.")
        if not broadcaster_id:
            raise KickError("Todavía no se conectó el chat de Kick (falta el canal).")
        data = self._call("POST", "/chat", {"type": "user", "content": text, "broadcaster_user_id": int(broadcaster_id)})
        if isinstance(data, dict) and data.get("is_sent") is False:
            raise KickError("Kick no envió el mensaje.")
        return data

    def ban(self, broadcaster_id, user_id, minutes=None, reason=""):
        """Banea (sin `minutes`) o suspende por esos minutos (1 a 10080) a un usuario."""
        if not broadcaster_id or not user_id:
            raise KickError("Falta el canal o el usuario.")
        body = {"broadcaster_user_id": int(broadcaster_id), "user_id": int(user_id)}
        if minutes:
            body["duration"] = min(max(int(minutes), 1), 10080)
        if reason:
            body["reason"] = str(reason)[:100]
        return self._call("POST", "/moderation/bans", body)

    def unban(self, broadcaster_id, user_id):
        if not broadcaster_id or not user_id:
            raise KickError("Falta el canal o el usuario.")
        return self._call("DELETE", "/moderation/bans", {"broadcaster_user_id": int(broadcaster_id), "user_id": int(user_id)})
