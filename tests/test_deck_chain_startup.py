"""Pasos encadenados del Deck, inicio con Windows y videos verticales de VideoShare."""
import os
import sys

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import startup  # noqa: E402
from deck import ACTION_PARAMS, MAX_CHAIN, ActionResult, DeckAction, DeckController  # noqa: E402


def make_deck(buttons):
    settings = {"tts": {"enabled": True}, "alerts": {"enabled": True}, "videoshare": {"enabled": True},
                "deck": {"buttons": buttons, "rules": []}}
    deck = DeckController(settings=settings)
    done, waits = [], []
    deck.registry.register(DeckAction(id="test.say", name="Decir", category="Test", action_type="trigger",
                                      handler=lambda **p: (done.append(p.get("text")), ActionResult(True, "ok"))[1]))
    deck.schedule = lambda seconds, fn: waits.append((seconds, fn))
    return deck, done, waits


def test_chain_runs_in_order_with_delays():
    steps = [{"action_id": "test.say", "params": {"text": "ya"}, "delay": 0},
             {"action_id": "test.say", "params": {"text": "a los 2"}, "delay": 2},
             {"action_id": "", "delay": 5},
             {"action_id": "test.say", "params": {"text": "a los 3.5"}, "delay": 1.5},
             {"action_id": "test.say", "params": {"text": "sobra"}, "delay": 0}]
    deck, done, waits = make_deck([{"id": 0, "action_id": "test.say", "params": {"text": "principal"}, "then": steps}])
    refreshed = []
    deck.on_chain_step = lambda: refreshed.append(1)
    assert deck.execute_button(0).success
    assert done == ["principal", "ya"]                       # sin espera, corre en el momento
    assert [w for w, _fn in waits] == [2.0]                  # el paso vacío no cuenta, pero sí su lugar entre los 3
    waits[0][1]()
    assert done == ["principal", "ya", "a los 2"] and len(refreshed) == 2
    assert len(steps[:MAX_CHAIN]) == 3 and "sobra" not in done


def test_chain_waits_add_up_and_unknown_action_does_not_break():
    steps = [{"action_id": "test.say", "params": {"text": "uno"}, "delay": 1},
             {"action_id": "no.existe", "delay": "mal"},
             {"action_id": "test.say", "params": {"text": "dos"}, "delay": 2.5}]
    deck, done, waits = make_deck([{"id": 3, "action_id": "test.say", "params": {"text": "p"}, "then": steps}])
    deck.execute_button(3)
    assert [w for w, _fn in waits] == [1.0, 1.0, 3.5]        # cada espera cuenta desde el paso anterior
    for _w, fn in waits:
        fn()
    assert done == ["p", "uno", "dos"]
    deck2, done2, waits2 = make_deck([{"id": 0, "action_id": "test.say", "params": {"text": "solo"}}])
    deck2.execute_button(0)
    assert done2 == ["solo"] and not waits2                  # las teclas de antes, sin pasos, andan igual
    assert ACTION_PARAMS["chat.send"] == (("text", "Mensaje"),)


@pytest.mark.skipif(sys.platform != "win32", reason="solo Windows")
def test_autostart_writes_and_removes_its_entry():
    import winreg
    key, name = r"Software\StreamerHubTest", "PruebaInicio"
    try:
        assert not startup.is_enabled(key, name)
        assert startup.set_enabled(True, key, name, cmd='"pythonw" "x.pyw" --minimized')
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as k:
            assert winreg.QueryValueEx(k, name)[0].endswith("--minimized")
        assert startup.set_enabled(False, key, name) and not startup.is_enabled(key, name)
        assert startup.set_enabled(False, key, name)         # apagar dos veces no falla
    finally:
        try:
            winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)
        except OSError:
            pass
    cmd = startup.command()
    assert cmd.endswith('streamer_hub.pyw" --minimized') and cmd.startswith('"')


def test_videoshare_vertical_payload():
    from videoshare import VideoShareManager
    mgr = VideoShareManager.__new__(VideoShareManager)
    mgr.settings = {"vertical_fit": "left"}
    base = {"type": "youtube", "id": "x", "user": "ana", "playId": 1}
    assert mgr._payload(dict(base, kind="short"))["vertical"] == "left"
    assert mgr._payload(dict(base, kind="video"))["vertical"] == ""
    mgr.settings = {}
    assert mgr._payload(dict(base, type="tiktok", kind="short"))["vertical"] == "center"
