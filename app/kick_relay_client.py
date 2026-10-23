"""Kick por el relay oficial (relay/ en este repo): iniciar sesión, escribir y moderar en el chat.

Cada streamer inicia sesión con Kick desde la app (el navegador va al relay, que guarda los tokens) y la app
recibe una sesión del relay. Con eso:
  - el servidor Node recibe el chat y los eventos del canal por el relay (ver backend/kick_relay.js);
  - la app escribe y modera por el relay (`send`, `ban`, `unban`, igual que KickAccount de kick_api.py),
    sin que cada uno tenga que crear su propia app de Kick.

La sesión se guarda cifrada en los ajustes (hub_settings.SECRET_KEYS) y no va en la copia de seguridad.
"""
from __future__ import annotations

import json
import secrets
import time
import urllib.error
import urllib.request
import webbrowser

from kick_api import MAX_MESSAGE, KickError

# La dirección del relay publicado (relay/LEEME.md). Vacía = todavía no hay relay: se usa Pusher como antes
RELAY_URL = ""
TIMEOUT = 20


class KickRelay:
    def __init__(self, settings: dict):
        self.settings = settings    # sección "kick_relay" de hub_settings (se guarda con los ajustes)

    @property
    def url(self) -> str:
        return (self.settings.get("url") or RELAY_URL).rstrip("/")

    @property
    def available(self) -> bool:
        return bool(self.url)

    @property
    def session(self) -> str:
        return self.settings.get("session") or ""

    @property
    def connected(self) -> bool:
        return self.available and bool(self.session)

    @property
    def name(self) -> str:
        return self.settings.get("name") or ""

    # --- Sesión ---
    def login(self, open_browser=webbrowser.open, timeout=300, cancel=None, sleep=time.sleep, get=None):
        """Abre el login de Kick en el navegador y espera a que el relay entregue la sesión. Devuelve el nombre."""
        if not self.available:
            raise KickError("El relay de Kick todavía no está publicado.")
        pair = secrets.token_urlsafe(24)
        open_browser(f"{self.url}/login?pair={pair}")
        get = get or self._get_json
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if cancel is not None and cancel.is_set():
                raise KickError("Se canceló el inicio de sesión.")
            result = get(f"{self.url}/pair/{pair}")
            if result.get("ok"):
                user = result.get("user") or {}
                self.settings.update(session=result["session"], name=str(user.get("name") or ""))
                return self.name
            sleep(2)
        raise KickError("No se terminó el inicio de sesión en Kick (pasaron 5 minutos).")

    def logout(self):
        session = self.session
        self.settings.update(session="", name="")
        if session and self.available:
            try:
                self._post("/logout", {}, session)
            except KickError:
                pass   # el relay ya no la tenía: igual queda cerrada acá

    # --- Chat y moderación (misma forma que KickAccount) ---
    def send(self, broadcaster_id, text):
        text = " ".join(str(text).split())[:MAX_MESSAGE]
        if not text:
            raise KickError("El mensaje está vacío.")
        data = self._kick("POST", "/public/v1/chat", {"type": "user", "content": text,
                                                       "broadcaster_user_id": int(broadcaster_id or 0)})
        if isinstance(data, dict) and data.get("is_sent") is False:
            raise KickError("Kick no envió el mensaje.")
        return data

    def ban(self, broadcaster_id, user_id, minutes=None, reason=""):
        if not user_id:
            raise KickError("Falta el usuario.")
        body = {"broadcaster_user_id": int(broadcaster_id or 0), "user_id": int(user_id)}
        if minutes:
            body["duration"] = min(max(int(minutes), 1), 10080)
        if reason:
            body["reason"] = str(reason)[:100]
        return self._kick("POST", "/public/v1/moderation/bans", body)

    def unban(self, broadcaster_id, user_id):
        if not user_id:
            raise KickError("Falta el usuario.")
        return self._kick("DELETE", "/public/v1/moderation/bans",
                          {"broadcaster_user_id": int(broadcaster_id or 0), "user_id": int(user_id)})

    # --- Pedidos al relay ---
    def _kick(self, method, path, body):
        if not self.connected:
            raise KickError("No hay sesión de Kick: conectá en Chat → Escribir y moderar.")
        result = self._post("/kick", {"method": method, "path": path, "body": body}, self.session)
        if not result.get("ok"):
            raise KickError(f"Kick no lo aceptó: {result.get('error') or 'error'}.")
        return result.get("data")

    def _post(self, path, payload, session):
        req = urllib.request.Request(self.url + path, data=json.dumps(payload).encode("utf-8"), method="POST",
                                     headers={"Content-Type": "application/json", "Authorization": f"Bearer {session}"})
        return self._open(req)

    def _get_json(self, url):
        return self._open(urllib.request.Request(url))

    @staticmethod
    def _open(req):
        try:
            with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
                return json.loads(resp.read().decode("utf-8") or "{}")
        except urllib.error.HTTPError as e:
            if e.code == 401:
                raise KickError("La sesión de Kick venció: volvé a conectar.") from None
            try:
                return json.loads(e.read().decode("utf-8") or "{}")
            except ValueError:
                raise KickError(f"El relay respondió {e.code}.") from None
        except (OSError, ValueError) as e:
            raise KickError(f"No se pudo hablar con el relay de Kick: {e}") from None
