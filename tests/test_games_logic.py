"""Tests de la sección Juegos: Chaos Mod (chaos.py) y Kick Plays (kickplays.py)."""
import copy
import os
import sys

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication  # noqa: E402

from chaos import (  # noqa: E402
    META_BY_ID, ChaosEngine, disable_mod_kick_votes, write_mod_values, guess_category, load_effects, parse_vote, read_mod_config,
)
from chaos_levels import default_rarity, default_severity  # noqa: E402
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
    toml.write_text("[Chaos]\nGUIWebsocketPort = 42069\n[Drawing]\n# Default: true\nRainbowColors = true\n"
                    "DrawVotesOnTop = false\n[Kick]\nChatroomId = 10648352\n", encoding="utf-8")
    assert read_mod_config(str(toml)) == {"port": 42069, "chatroom_id": 10648352,
                                          "drawing": {"RainbowColors": True, "DrawVotesOnTop": False}}
    assert disable_mod_kick_votes(str(toml))
    assert read_mod_config(str(toml))["chatroom_id"] == 0
    assert write_mod_values(str(toml), {"ChatroomId": 555, "RainbowColors": False, "DrawVotesOnTop": True})
    cfg = read_mod_config(str(toml))
    assert cfg["chatroom_id"] == 555 and cfg["drawing"] == {"RainbowColors": False, "DrawVotesOnTop": True}
    assert "# Default: true" in toml.read_text(encoding="utf-8")
    assert not write_mod_values(str(toml), {"NoExiste": 1})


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
    settings["meta_chance"] = 0  # los metaefectos tienen sus propios tests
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


def effects_sent(engine):
    return [m["data"] for m in engine.server.sent if m["type"] == "effect"]


def test_severity_sets_duration():
    assert default_severity("effect_rotating_peds") == "suave"
    assert default_severity("effect_riot_mode") == "fuerte"
    assert default_severity("effect_one_hit_ko") == "extremo"
    assert default_severity("effect_vehicle_size_tiny") == "suave"
    assert default_severity("effect_algo_nuevo_del_mod") == "normal"
    assert default_rarity("effect_death") == "muy_raro"
    engine = make_chaos()
    by_id = {e.id: e for e in engine.effects}
    engine.fire_effect(by_id["effect_rotating_peds"], "x")
    engine.fire_effect(by_id["effect_riot_mode"], "x")
    assert [d["duration"] for d in effects_sent(engine)] == [60000, 30000]
    engine.settings["severity_seconds"]["fuerte"] = 25
    engine.fire_effect(by_id["effect_riot_mode"], "x")
    assert effects_sent(engine)[-1]["duration"] == 25000


def test_effect_level_overrides_only_store_changes():
    engine = make_chaos()
    engine.set_effect_level("effect_riot_mode", severity="extremo", rarity="raro")
    assert engine.severity_of("effect_riot_mode") == "extremo" and engine.rarity_of("effect_riot_mode") == "raro"
    engine.set_effect_level("effect_riot_mode", severity="fuerte")
    assert engine.settings["effect_overrides"] == {"effect_riot_mode": {"rarity": "raro"}}
    engine.set_effect_level("effect_riot_mode", rarity="comun")
    assert engine.settings["effect_overrides"] == {}


def test_rarity_weights_the_draw(monkeypatch):
    import random
    random.seed(7)
    engine = make_chaos()
    ids = ["effect_death", "effect_rotating_peds"]   # muy raro (1) contra común (10)
    engine.settings["disabled_effects"] = [e.id for e in engine.effects if e.id not in ids]
    wins = {i: 0 for i in ids}
    for _ in range(2000):
        wins[engine._pick(1, fresh=False)[0].id] += 1
    assert 120 < wins["effect_death"] < 260   # ~1/11 de 2000


def test_options_do_not_repeat_for_some_rounds():
    engine = make_chaos(no_repeat_rounds=4)
    engine.start()
    seen = []
    for _ in range(5):
        seen.append({e.id for e in engine.options})
        finish_phase(engine)
    for i in range(1, 5):
        assert not seen[i] & set().union(*seen[max(0, i - 4):i])


def test_proportional_and_inverse_votes():
    engine = make_chaos(vote_mode="proportional")
    engine.start()
    engine.votes = [0, 5, 0]
    assert engine._winners() == [1]
    engine.modifiers = {"inverse"}
    engine.votes = [3, 5, 1]
    assert engine._winners() == [2]
    engine.modifiers = {"double"}
    engine.settings["vote_mode"] = "most"
    assert sorted(engine._winners()) == [0, 1]


def win_meta(engine, meta_id):
    engine.options[0] = META_BY_ID[meta_id]
    engine.votes = [5, 0, 0]
    finish_phase(engine)


def test_meta_effects_change_next_round():
    engine = make_chaos(meta_chance=100)
    engine.start()
    assert sum(e.is_meta for e in engine.options) == 1
    win_meta(engine, "meta_hidden")
    assert engine.modifiers == {"hidden"} and not any(e.is_meta for e in engine.options)
    assert effects_sent(engine)[-1]["effectID"] == "effect__generic_empty"
    engine.handle_chat(chat("kick", "ana", "2"))
    engine._tick()
    last_votes = [m for m in engine.server.sent if m["type"] == "votes"][-1]["data"]
    assert last_votes["votes"] == [-1, -1, -1] and engine.votes_hidden
    state = engine.overlay_state()
    assert state["hidden"] and all(o["votes"] is None for o in state["options"]) and state["totalVotes"] is None
    finish_phase(engine)   # al cerrar se muestran los votos reales
    closing = [m["data"] for m in engine.server.sent if m["type"] == "votes" and m["data"]["pickedChoice"] > 0][-1]
    assert closing["votes"] == [0, 1, 0]

    win_meta(engine, "meta_double")
    engine.votes = [2, 1, 0]
    before = len(effects_sent(engine))
    finish_phase(engine)
    assert len(effects_sent(engine)) - before == 2

    engine.options[0] = META_BY_ID["meta_lightning"]
    engine.votes = [5, 0, 0]
    finish_phase(engine)
    assert engine.phase_total == 10

    engine.options[0] = META_BY_ID["meta_triple"]
    engine.votes = [5, 0, 0]
    before = len(effects_sent(engine))
    finish_phase(engine)
    assert len(effects_sent(engine)) - before == 4   # el cartel del meta + 3 efectos


def test_no_meta_when_the_mod_counts_votes():
    engine = make_chaos(meta_chance=100, vote_source="mod")
    engine.start()
    assert not any(e.is_meta for e in engine.options)


def test_stream_events_fire_effects_spaced():
    engine = make_chaos()
    engine.settings["events"]["gap"] = 3
    engine.handle_stream_event({"type": "sub", "platform": "kick", "username": "ana"})
    assert engine.pending_events == 0        # con el Chaos detenido no hace nada
    engine.start()
    engine.handle_stream_event({"type": "sub", "platform": "kick", "username": "ana"})
    engine.handle_stream_event({"type": "bits", "platform": "twitch", "username": "beto", "amount": 50})
    engine.handle_stream_event({"type": "gift", "platform": "twitch", "username": "caro", "amount": 10})
    engine.handle_stream_event({"type": "follow", "platform": "kick", "username": "dani"})
    assert engine.pending_events == 2        # bits bajo el mínimo y follow sin acción
    for _ in range(4):
        engine._tick()
    sent = effects_sent(engine)
    assert sent[-1]["subtext"].endswith("Sub de @ana")
    for _ in range(4 * 3):
        engine._tick()
    assert engine.pending_events == 1        # todavía esperando la separación
    for _ in range(4):
        engine._tick()
    gift = effects_sent(engine)[-1]
    assert gift["subtext"].endswith("Subs regaladas de @caro")
    assert engine.severity_of(gift["effectID"]) in ("fuerte", "extremo")


def test_raid_event_waits_for_voting_to_start_rapid_fire():
    engine = make_chaos(two_phase=True)
    engine.start()
    finish_phase(engine)
    assert engine.phase == "cooldown"
    engine.handle_stream_event({"type": "raid", "platform": "twitch", "username": "amigo", "amount": 20})
    for _ in range(8):
        engine._tick()
    assert engine.pending_events == 1 and engine.phase == "cooldown"
    finish_phase(engine)
    assert engine.phase == "voting"
    for _ in range(4):
        engine._tick()
    assert engine.phase == "rapid_fire" and engine.pending_events == 0


def test_game_voting_toggle_and_numbered_options():
    engine = make_chaos()
    engine.start()
    votes = [m["data"] for m in engine.server.sent if m["type"] == "votes"][-1]
    assert votes["effects"] == [f"{i + 1}. {e.name}" for i, e in enumerate(engine.options)]
    engine.set_game_voting(False)
    votes = [m["data"] for m in engine.server.sent if m["type"] == "votes"][-1]
    assert votes["effects"] == ["", "", ""] and len(votes["effectIDs"]) == 3
    assert engine.overlay_state()["options"][0]["name"] == engine.options[0].name   # el overlay sigue


def test_fired_effects_reach_the_overlay():
    engine = make_chaos()
    fired = []
    engine.effect_fired.connect(fired.append)
    by_id = {e.id: e for e in engine.effects}
    engine.fire_effect(by_id["effect_riot_mode"], "Chat · 3 de 4 votos")
    engine.fire_effect(by_id["effect_death"], "Chat · 1 de 1 votos")
    assert fired[0] == {"name": by_id["effect_riot_mode"].name, "subtext": "Chat · 3 de 4 votos",
                        "severity": "fuerte", "seconds": 30, "meta": False}
    assert fired[1]["seconds"] == 0     # instantáneo
    sent = effects_sent(engine)
    assert sent[0]["subtext"] == "Fuerte · Chat · 3 de 4 votos" and sent[1]["subtext"] == "Chat · 1 de 1 votos"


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
    def __init__(self, title="GTA: San Andreas", process="gta_sa.exe"):
        self.title = title
        self.process = process
        self.events = []

    def key(self, name, down):
        self.events.append((name, down))

    def foreground_title(self):
        return self.title

    def foreground_process(self):
        return self.process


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


def test_kickplays_checks_the_process_not_only_the_title():
    engine, kb = make_kp()
    kb.title, kb.process = "GTA San Andreas - YouTube - Google Chrome", "chrome.exe"
    engine.handle_chat(chat("kick", "ana", "adelante"))
    assert kb.events == []                       # un navegador nunca, aunque el título coincida

    engine.settings["window_process"] = "gta_sa.exe"
    kb.title, kb.process = "GTA: San Andreas", "otro.exe"
    engine.handle_chat(chat("kick", "ana", "adelante"))
    assert kb.events == []                       # mismo título, otro programa
    kb.process = "gta_sa.exe"
    engine.handle_chat(chat("kick", "ana", "adelante"))
    assert kb.events == [("W", True)]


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


def test_kickplays_last_by_user_pruning():
    engine, kb = make_kp(user_cooldown=5)
    # 1. Poda por cooldown vencido
    engine._last_by_user = {
        "kick:viejo": 100.0,
        "kick:reciente": 108.0,
    }
    engine._prune_last_by_user(now=110.0, cooldown=5.0)
    assert "kick:viejo" not in engine._last_by_user
    assert "kick:reciente" in engine._last_by_user

    # 2. Límite a las últimas 1000 entradas más recientes
    engine._last_by_user = {f"kick:user{i}": 1000.0 + i for i in range(1200)}
    engine._prune_last_by_user(now=3000.0, cooldown=5000.0)
    assert len(engine._last_by_user) == 1000
    assert "kick:user0" not in engine._last_by_user
    assert "kick:user199" not in engine._last_by_user
    assert "kick:user200" in engine._last_by_user
    assert "kick:user1199" in engine._last_by_user

    # 3. Al ejecutar comandos en vivo, se poda automáticamente. Sin los 1200 de antes: tienen horas
    # inventadas y en una máquina recién prendida (CI) el reloj real queda por debajo de ellas
    engine._last_by_user = {"kick:viejo": -1e9}
    engine.handle_chat(chat("kick", "nuevo", "saltar"))
    assert "kick:viejo" not in engine._last_by_user
    assert "kick:nuevo" in engine._last_by_user
