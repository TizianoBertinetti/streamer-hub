"""Tests de la sección Juegos: Chaos Mod (chaos.py) y Kick Plays (kickplays.py)."""
import copy
import os
import sys

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication  # noqa: E402

from chaos import (  # noqa: E402
    ChaosEngine, disable_mod_kick_votes, guess_category, load_effects, parse_vote, read_mod_config,
)
from hub_settings import DEFAULTS  # noqa: E402
from kickplays import KickPlaysEngine, parse_keys  # noqa: E402

app = QCoreApplication.instance() or QCoreApplication(sys.argv)


# ---------------------------------------------------------------- Chaos Mod

def test_parse_vote():
    assert parse_vote("1") == 0
    assert parse_vote(" 3 ") == 2
    assert parse_vote("#2") == 1
    assert parse_vote("opción 1") == 0
    assert parse_vote("4") is None
    assert parse_vote("12") is None
    assert parse_vote("voto 1 jaja") is None


def test_effects_load_and_categories():
    effects = load_effects()
    assert len(effects) > 300
    assert all(e.id and e.name and e.category for e in effects)
    assert guess_category("effect_get_minigun", "Minigun") == "Armas"
    assert guess_category("effect_xyz", "Algo raro") == "Varios"


def test_mod_config_read_and_fix(tmp_path):
    toml = tmp_path / "TrilogyChaosMod.SA.toml"
    toml.write_text("[Chaos]\nGUIWebsocketPort = 42069\n[Kick]\nChatroomId = 10648352\n", encoding="utf-8")
    assert read_mod_config(str(toml)) == {"port": 42069, "chatroom_id": 10648352}
    assert disable_mod_kick_votes(str(toml))
    assert read_mod_config(str(toml))["chatroom_id"] == 0


class FakeServer:
    def __init__(self):
        self.sent = []

    def start(self, port):
        return True, ""

    def stop(self):
        pass

    def send(self, payload):
        self.sent.append(payload)

    def is_connected(self):
        return True


def make_chaos(**overrides):
    settings = copy.deepcopy(DEFAULTS["games"]["chaos"])
    settings.update(overrides)
    engine = ChaosEngine(settings)
    engine.server = FakeServer()
    return engine


def finish_phase(engine):
    engine.time_left = 1
    for _ in range(4):
        engine._tick()


def chat(platform, user, message):
    return {"platform": platform, "username": user, "message": message}


def test_chaos_counts_votes_from_all_platforms_once_per_user():
    engine = make_chaos()
    assert engine.start()
    assert engine.phase == "voting" and len(engine.options) == 3
    engine.handle_chat(chat("kick", "ana", "2"))
    engine.handle_chat(chat("kick", "ana", "1"))        # segundo voto de la misma persona: no cuenta
    engine.handle_chat(chat("twitch", "ana", "2"))      # misma persona en otra plataforma: cuenta
    engine.handle_chat(chat("tiktok", "beto", "3"))
    engine.handle_chat(chat("youtube", "caro", "hola"))  # no es voto
    assert engine.votes == [0, 2, 1]

    winner = engine.options[1]
    finish_phase(engine)
    effects = [m for m in engine.server.sent if m["type"] == "effect"]
    assert effects and effects[-1]["data"]["effectID"] == winner.id
    picked = [m for m in engine.server.sent if m["type"] == "votes" and m["data"]["pickedChoice"] == 2]
    assert picked, "debe marcar la opción 2 como ganadora (1 << 1)"
    assert engine.phase == "voting" and engine.votes == [0, 0, 0]  # arrancó otra ronda


def test_chaos_ignores_disabled_platforms():
    engine = make_chaos()
    engine.settings["platforms"]["tiktok"] = False
    engine.start()
    engine.handle_chat(chat("tiktok", "x", "1"))
    assert engine.votes == [0, 0, 0]


def test_chaos_mod_mode_lets_the_mod_pick():
    engine = make_chaos(vote_source="mod")
    engine.start()
    engine.handle_chat(chat("kick", "ana", "1"))
    assert engine.votes == [0, 0, 0]
    finish_phase(engine)
    assert any(m["type"] == "pick_winner" for m in engine.server.sent)
    assert not any(m["type"] == "effect" for m in engine.server.sent)


def test_chaos_two_phase_goes_to_cooldown():
    engine = make_chaos(two_phase=True, vote_window=10, interval=40)
    engine.start()
    assert engine.phase_total == 10
    finish_phase(engine)
    assert engine.phase == "cooldown" and engine.phase_total == 40


def test_rapid_fire_only_while_voting_and_by_reward():
    engine = make_chaos()
    assert not engine.trigger_rapid_fire()          # detenido
    engine.start()
    engine.handle_chat({"platform": "kick", "username": "ana", "type": "reward", "rewardTitle": "rapid fire",
                        "message": ""})
    assert engine.phase == "rapid_fire"
    for _ in range(4):
        engine._tick()
    assert any(m["type"] == "effect" and m["data"]["subtext"] == "Fuego rápido" for m in engine.server.sent)


def test_chaos_needs_three_enabled_effects():
    engine = make_chaos()
    engine.settings["disabled_effects"] = [e.id for e in engine.effects][:-2]
    assert not engine.start()
    assert engine.phase == "idle"


# ---------------------------------------------------------------- Kick Plays

def test_parse_keys():
    assert parse_keys("w") == ["W"]
    assert parse_keys("Shift+W") == ["SHIFT", "W"]
    assert parse_keys("espacio") == ["SPACE"]
    with pytest.raises(ValueError):
        parse_keys("NOEXISTE")
    with pytest.raises(ValueError):
        parse_keys("")


class FakeKeyboard:
    def __init__(self, title="GTA: San Andreas"):
        self.title = title
        self.events = []

    def key(self, name, down):
        self.events.append((name, down))

    def foreground_title(self):
        return self.title


def make_kp(title="GTA: San Andreas", **overrides):
    settings = copy.deepcopy(DEFAULTS["games"]["kickplays"])
    settings.update({"enabled": True, "window_title": "san andreas", "user_cooldown": 0}, **overrides)
    keyboard = FakeKeyboard(title)
    return KickPlaysEngine(settings, backend=keyboard), keyboard


def test_kickplays_loads_preset_and_presses_keys():
    engine, kb = make_kp()
    assert "adelante" in engine.commands()
    executed = []
    engine.executed.connect(executed.append)
    engine.handle_chat(chat("kick", "ana", "Adelante"))
    assert kb.events == [("W", True)]
    assert executed and executed[0]["command"] == "adelante"
    engine.release_all()
    assert kb.events[-1] == ("W", False)


def test_kickplays_only_types_into_the_game_window():
    engine, kb = make_kp(title="OBS 31.0 - Perfil")
    engine.handle_chat(chat("kick", "ana", "adelante"))
    assert kb.events == []
    engine.settings["window_title"] = ""
    engine.backend.title = "GTA: San Andreas"
    engine.handle_chat(chat("kick", "ana", "adelante"))
    assert kb.events == []  # sin ventana configurada nunca se manda nada


def test_kickplays_cooldown_rate_limit_and_prefix():
    engine, kb = make_kp(user_cooldown=10, max_per_second=2)
    engine.handle_chat(chat("kick", "ana", "saltar"))
    engine.handle_chat(chat("kick", "ana", "saltar"))   # cooldown
    engine.handle_chat(chat("kick", "beto", "agacharse"))
    engine.handle_chat(chat("kick", "caro", "auto"))     # pasa el máximo por segundo
    assert [e for e in kb.events if e[1]] == [("SHIFT", True), ("C", True)]

    engine2, kb2 = make_kp(prefix="!")
    engine2.handle_chat(chat("kick", "ana", "saltar"))
    engine2.handle_chat(chat("kick", "ana", "!saltar"))
    assert kb2.events == [("SHIFT", True)]


def test_kickplays_combo_keys_and_release_counting():
    engine, kb = make_kp()
    engine.press({"command": "correr", "keys": "W+SPACE", "hold_ms": 100})
    engine.press({"command": "adelante", "keys": "W", "hold_ms": 100})
    assert kb.events == [("W", True), ("SPACE", True)]  # W ya estaba apretada
    engine._release(["W", "SPACE"])
    assert ("W", False) not in kb.events                # la sigue sosteniendo el otro comando
    engine._release(["W"])
    assert kb.events[-1] == ("W", False)


def test_kickplays_democracy_executes_most_voted():
    engine, kb = make_kp(mode="democracy")
    engine.set_mode("democracy")
    engine.handle_chat(chat("kick", "ana", "derecha"))
    engine.handle_chat(chat("twitch", "beto", "izquierda"))
    engine.handle_chat(chat("tiktok", "caro", "izquierda"))
    engine.handle_chat(chat("kick", "ana", "izquierda"))  # ana cambia su voto
    assert kb.events == []
    engine.vote_left = 1
    engine._vote_tick()
    assert kb.events == [("A", True)]
    engine.set_enabled(False)
    assert kb.events[-1] == ("A", False)
