"""kick_api.py contra un Kick falso (servidor local) y los números de stream_summary.py."""
import json
import os
import sys
import tempfile
import threading
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlsplit

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from kick_api import KickAccount, KickError  # noqa: E402
from stream_summary import SessionStats  # noqa: E402


class FakeKick:
    """Responde como id.kick.com y api.kick.com y anota lo que le piden."""

    def __init__(self):
        self.calls = []
        self.refresh = 0
        self.valid = "acc-1"
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def _reply(self, status, data):
                body = json.dumps(data).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def _handle(self):
                raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
                path = urlsplit(self.path).path
                if path == "/oauth/token":
                    form = {k: v[0] for k, v in parse_qs(raw.decode()).items()}
                    fake.calls.append(("token", form))
                    if form.get("client_secret") != "secreto":
                        return self._reply(401, {"error": "invalid_client"})
                    if form["grant_type"] == "refresh_token" and form["refresh_token"] != f"ref-{fake.refresh}":
                        return self._reply(400, {"error": "invalid_grant"})
                    fake.refresh += 1
                    fake.valid = f"acc-{fake.refresh}"
                    return self._reply(200, {"access_token": fake.valid, "refresh_token": f"ref-{fake.refresh}",
                                             "expires_in": 3600, "token_type": "Bearer"})
                if self.headers.get("Authorization") != f"Bearer {fake.valid}":
                    return self._reply(401, {"message": "Unauthorized"})
                body = json.loads(raw.decode()) if raw else None
                fake.calls.append((self.command, path, body))
                if path == "/public/v1/users":
                    return self._reply(200, {"data": [{"name": "uplifto", "user_id": 77}]})
                if path == "/public/v1/chat":
                    return self._reply(200, {"data": {"is_sent": True, "message_id": "m1"}})
                if path == "/public/v1/moderation/bans":
                    if body["user_id"] == 403:
                        return self._reply(403, {"message": "Forbidden"})
                    return self._reply(200, {"data": {}})
                self._reply(404, {})

            do_GET = do_POST = do_DELETE = _handle

            def log_message(self, *_a):
                pass

        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        self.base = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


@pytest.fixture
def kick():
    fake = FakeKick()
    acc = KickAccount(os.path.join(tempfile.mkdtemp(), "kick.json"))
    acc.auth_url, acc.token_url, acc.api = fake.base + "/oauth/authorize", fake.base + "/oauth/token", fake.base + "/public/v1"
    yield fake, acc
    fake.close()


def browser(url):
    """Hace de navegador: «da el permiso» y vuelve a la app con el código."""
    q = {k: v[0] for k, v in parse_qs(urlsplit(url).query).items()}
    assert q["code_challenge_method"] == "S256" and "chat:write" in q["scope"] and "moderation:ban" in q["scope"]
    threading.Thread(target=lambda: urllib.request.urlopen(f"{q['redirect_uri']}/?code=abc&state={q['state']}").read(),
                     daemon=True).start()


def test_connect_send_and_moderate(kick):
    fake, acc = kick
    with pytest.raises(KickError):
        acc.authorize(open_browser=browser, port=0)             # sin Client ID ni Secret
    acc.set_client("cliente", "secreto")
    assert acc.authorize(open_browser=browser, port=0, timeout=10) == "uplifto"
    token = fake.calls[0][1]
    assert token["grant_type"] == "authorization_code" and token["code"] == "abc" and token["code_verifier"]
    assert acc.connected and acc.data["user_id"] == 77

    acc.send(123, "  hola   chat  ")
    assert fake.calls[-1] == ("POST", "/public/v1/chat", {"type": "user", "content": "hola chat", "broadcaster_user_id": 123})
    acc.ban(123, 9, minutes=10)
    assert fake.calls[-1] == ("POST", "/public/v1/moderation/bans", {"broadcaster_user_id": 123, "user_id": 9, "duration": 10})
    acc.ban(123, 9)
    assert "duration" not in fake.calls[-1][2]                  # sin minutos = ban permanente
    acc.unban(123, 9)
    assert fake.calls[-1][0] == "DELETE"
    with pytest.raises(KickError, match="no tiene permiso"):
        acc.ban(123, 403)
    with pytest.raises(KickError):
        acc.send(123, "   ")
    with pytest.raises(KickError):
        acc.send(None, "hola")


def test_token_refresh_rotates_and_survives_restart(kick):
    fake, acc = kick
    acc.set_client("cliente", "secreto")
    acc.authorize(open_browser=browser, port=0, timeout=10)
    again = KickAccount(acc.path)                               # otra sesión de la app: solo lo guardado
    again.token_url, again.api = acc.token_url, acc.api
    again.send(1, "hola")
    assert again.data["refresh_token"] == "ref-2"               # Kick lo cambia al renovar: queda el nuevo
    fake.valid = "otro"                                         # el permiso corto dejó de valer: renueva y reintenta
    again.send(1, "de nuevo")
    assert again.data["refresh_token"] == "ref-3" and fake.calls[-1][2]["content"] == "de nuevo"
    again.data["refresh_token"] = "viejo"
    again._access = ("", 0.0)
    with pytest.raises(KickError, match="volvé a conectar"):
        again.send(1, "x")
    assert not again.connected


def test_wrong_secret(kick):
    _fake, acc = kick
    acc.set_client("cliente", "malo")
    with pytest.raises(KickError, match="Client ID"):
        acc.authorize(open_browser=browser, port=0, timeout=10)


def test_session_stats():
    st = SessionStats(now=1000)
    st.add_chat({"platform": "kick", "username": "Ana", "message": "hola"}, now=1010)
    st.add_chat({"platform": "kick", "username": "ana", "message": "jaja"}, now=1070)
    st.add_chat({"platform": "twitch", "username": "Beto", "message": "x"}, now=1075)
    st.add_chat({"platform": "kick", "username": "Ana", "type": "reward", "message": "canje"}, now=1080)
    st.add_event({"type": "gift", "username": "Caro", "amount": 5}, now=1090)
    st.add_event({"type": "follow", "username": "Dani"}, now=1095)
    s = st.summary(now=1180, clips=2)
    assert (s["messages"], s["chatters"], s["duration"], s["clips"]) == (3, 2, 180, 2)
    assert s["top"][0] == ("ana", "kick", 2) and s["platforms"][0] == ("Kick", 2)
    assert st.series(now=1180) == [1, 2, 0, 0] and s["peak"] == (1, 2)
    assert ("Subs regaladas", 1, 5.0) in s["events"] and len(s["highlights"]) == 1
    text = st.as_text(now=1180, clips=2)
    assert "3 de 2 personas" in text and "Subs regaladas: 1 (total 5)" in text and "1. ana (Kick): 2" in text
    st.reset(now=2000)
    assert st.summary(now=2000)["messages"] == 0


def test_kick_url_escaping_with_special_characters(monkeypatch):
    """C-13: los nombres de usuario con caracteres raros deben ir escapados con safe=''."""
    import urllib.parse
    import clipper_sources
    import clip_vod
    from hub_server import KickFetchThread

    called_urls = []

    def fake_http_get(url, timeout=10):
        called_urls.append(url)
        if "/videos" in url:
            return b"[]"
        return b'{"id": 123, "user": {"username": "a/b?c"}}'

    monkeypatch.setattr(clipper_sources, "http_get", fake_http_get)
    monkeypatch.setattr(clip_vod, "http_get", fake_http_get)

    weird_name = "a/b?c"
    escaped = urllib.parse.quote(weird_name, safe="")
    assert escaped == "a%2Fb%3Fc"

    clipper_sources.fetch_channel(weird_name)
    assert f"https://kick.com/api/v2/channels/{escaped}" in called_urls

    called_urls.clear()
    clip_vod.list_vods(weird_name)
    assert f"https://kick.com/api/v2/channels/{escaped}/videos" in called_urls

    thread = KickFetchThread(weird_name)
    recorded_requests = []

    class DummyResponse:
        def read(self):
            return b'{"user": {"username": "a/b?c", "profile_pic": ""}}'

        def __enter__(self):
            return self

        def __exit__(self, *args):
            pass

    def fake_urlopen(req, timeout=15):
        recorded_requests.append(req.full_url)
        return DummyResponse()

    monkeypatch.setattr("urllib.request.urlopen", fake_urlopen)
    thread.run()
    assert f"https://kick.com/api/v1/channels/{escaped}" in recorded_requests
