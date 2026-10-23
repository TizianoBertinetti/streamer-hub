"""Cliente del relay oficial de Kick (kick_relay_client.py), sin red."""
import threading

import pytest

from kick_api import KickError
from kick_relay_client import KickRelay


def relay(**settings):
    return KickRelay({"url": "https://relay.test", "session": "", "name": "", **settings})


def test_without_url_it_is_not_available():
    r = KickRelay({"url": "", "session": "", "name": ""})
    assert not r.available and not r.connected
    with pytest.raises(KickError, match="todavía no está publicado"):
        r.login(open_browser=lambda url: None)


def test_login_opens_the_browser_and_waits_for_the_session():
    r = relay()
    opened, answers = [], iter([{"ok": False, "pending": True}, {"ok": True, "session": "S" * 40,
                                                                 "user": {"id": 77, "name": "uplifto"}}])
    name = r.login(open_browser=opened.append, sleep=lambda s: None, get=lambda url: next(answers))
    assert name == "uplifto" and r.connected and r.session == "S" * 40
    assert opened[0].startswith("https://relay.test/login?pair=")


def test_login_can_be_cancelled():
    cancel = threading.Event()
    cancel.set()
    with pytest.raises(KickError, match="canceló"):
        relay().login(open_browser=lambda url: None, cancel=cancel, sleep=lambda s: None,
                      get=lambda url: {"ok": False})


def test_send_and_moderate_go_through_the_relay(monkeypatch):
    r = relay(session="S" * 40)
    calls = []
    monkeypatch.setattr(r, "_post", lambda path, payload, session: calls.append((path, payload, session)) or
                        {"ok": True, "data": {"is_sent": True}})
    r.send(77, "  hola   chat ")
    r.ban(77, 5, minutes=10)
    r.unban(77, 5)
    assert calls[0] == ("/kick", {"method": "POST", "path": "/public/v1/chat",
                                  "body": {"type": "user", "content": "hola chat", "broadcaster_user_id": 77}}, "S" * 40)
    assert calls[1][1]["path"] == "/public/v1/moderation/bans" and calls[1][1]["body"]["duration"] == 10
    assert calls[2][1]["method"] == "DELETE"


def test_relay_errors_are_explained(monkeypatch):
    r = relay(session="S" * 40)
    monkeypatch.setattr(r, "_post", lambda *a: {"ok": False, "error": "Kick POST: 403"})
    with pytest.raises(KickError, match="no lo aceptó"):
        r.send(77, "hola")
    with pytest.raises(KickError, match="vacío"):
        r.send(77, "   ")


def test_logout_forgets_the_session_even_if_the_relay_fails(monkeypatch):
    r = relay(session="S" * 40, name="uplifto")

    def fail(*a):
        raise KickError("sin internet")
    monkeypatch.setattr(r, "_post", fail)
    r.logout()
    assert not r.connected and r.name == ""
