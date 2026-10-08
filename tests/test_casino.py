"""Tests del casino del chat (casino.py): tragamonedas, ruleta y blackjack."""
import copy
import os
import random
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication  # noqa: E402

from casino import (CasinoEngine, bet_wins, hand_value, number_color, parse_bet,  # noqa: E402
                    slots_outcome)
from hub_settings import DEFAULTS  # noqa: E402

app = QCoreApplication.instance() or QCoreApplication(sys.argv)


def make(seed=1, **over):
    cfg = copy.deepcopy(DEFAULTS["games"]["casino"])
    cfg.update(over)
    clock = [0.0]
    eng = CasinoEngine(cfg, rng=random.Random(seed), clock=lambda: clock[0])
    states = []
    eng.state_changed.connect(states.append)
    return eng, clock, states


def chat(eng, user, msg, badges=None):
    eng.handle_chat({"platform": "kick", "username": user, "message": msg, "badges": badges or []})


def run(eng, clock, seconds):
    end = clock[0] + seconds
    while clock[0] < end:
        clock[0] += 0.25
        eng.tick()


def test_helpers():
    assert parse_bet("Rojo") == "red" and parse_bet("negra") == "black" and parse_bet("17") == "17"
    assert parse_bet("verde") == "0" and parse_bet("37") is None and parse_bet("hola") is None
    assert number_color(0) == "green" and number_color(1) == "red" and number_color(2) == "black"
    assert bet_wins("red", 1) and not bet_wins("red", 2) and bet_wins("even", 2) and not bet_wins("even", 0)
    assert bet_wins("17", 17) and bet_wins("0", 0) and not bet_wins("odd", 0)
    assert hand_value([("A", "♠"), ("K", "♥")]) == 21
    assert hand_value([("A", "♠"), ("A", "♥"), ("9", "♦")]) == 21
    assert hand_value([("K", "♠"), ("Q", "♥"), ("5", "♦")]) == 25
    assert slots_outcome([0, 0, 0]) == "jackpot" and slots_outcome([2, 2, 2]) == "win"
    assert slots_outcome([1, 2, 1]) == "pair" and slots_outcome([1, 2, 3]) == "lose"


def test_slots_then_queue_and_cooldown():
    eng, clock, states = make()
    chat(eng, "ana", "!slots")
    assert eng.current["game"] == "slots"
    assert states[-1]["game"] == "slots" and len(states[-1]["reels"]) == 3
    chat(eng, "beto", "!tragamonedas")
    assert len(eng.queue) == 1
    chat(eng, "ana", "!slots")                # ya jugó: cooldown
    assert len(eng.queue) == 1
    run(eng, clock, 8)
    assert eng.current["user"] == "beto"
    run(eng, clock, 8)
    assert eng.current is None and states[-1]["game"] is None


def test_roulette_round_collects_bets_and_pays():
    eng, clock, states = make(seed=3, roulette_seconds=10)
    chat(eng, "ana", "!ruleta rojo")
    chat(eng, "beto", "!ruleta negro")
    chat(eng, "caro", "!ruleta 7")
    chat(eng, "dani", "!ruleta")              # sin apuesta: no cuenta
    chat(eng, "beto", "!ruleta rojo")         # cambia la apuesta
    st = states[-1]
    assert st["phase"] == "betting" and st["count"] == 3
    run(eng, clock, 10.5)
    cur = eng.current
    assert cur["phase"] == "spin"
    expected = sorted(u for u, b in {"ana": "red", "beto": "red", "caro": "7"}.items() if bet_wins(b, cur["number"]))
    assert sorted(cur["winners"]) == expected
    assert all(eng.wins.get(u) == 1 for u in expected)


def test_roulette_bets_join_a_waiting_round():
    eng, clock, _ = make()
    chat(eng, "ana", "!slots")
    chat(eng, "beto", "!ruleta par")
    chat(eng, "caro", "!ruleta impar")        # se suma a la ronda en cola, sin cooldown
    assert len(eng.queue) == 1 and eng.queue[0]["bets"] == {"beto": "even", "caro": "odd"}


def test_blackjack_only_owner_plays_and_timeout_stands():
    eng, clock, states = make(seed=5, blackjack_timeout=5)
    chat(eng, "ana", "!bj")
    cur = eng.current
    if cur["phase"] == "done":                # blackjack natural: no hay jugada
        return
    n = len(cur["player"])
    chat(eng, "beto", "!pedir")               # no es su mano
    assert len(cur["player"]) == n
    assert states[-1]["dealer"][1] == ["?", ""]        # la carta de la banca está tapada
    run(eng, clock, 6)                        # no contesta: se planta solo
    run(eng, clock, 10)
    assert cur["phase"] == "done" and cur["result"] in ("win", "lose", "push")
    assert hand_value(cur["dealer"]) >= 17 or cur["result"] == "win"


def test_blackjack_hit_until_bust():
    eng, clock, _ = make(seed=11)
    chat(eng, "ana", "!blackjack")
    cur = eng.current
    while cur["phase"] == "playing":
        chat(eng, "ana", "!hit")
    if hand_value(cur["player"]) > 21:
        assert cur["result"] == "bust"


def test_disabled_game_and_platform():
    eng, _, _ = make(games={"slots": False, "roulette": True, "blackjack": True})
    chat(eng, "ana", "!slots")
    assert eng.current is None
    eng.settings["platforms"]["kick"] = False
    chat(eng, "ana", "!bj")
    assert eng.current is None


def test_mods_skip_cooldown_and_queue_limit():
    eng, _, _ = make(max_queue=2)
    chat(eng, "mod", "!slots", badges=[{"type": "moderator"}])
    chat(eng, "mod", "!slots", badges=[{"type": "moderator"}])
    chat(eng, "a", "!slots")
    chat(eng, "b", "!slots")                  # mesa llena (2 en cola)
    assert len(eng.queue) == 2


def test_emote_symbols():
    eng, _, states = make(slot_symbols="emotes")
    eng.emotes = lambda: [(f"e{i}", f"https://cdn.7tv.app/emote/{i}/2x.webp") for i in range(10)]
    chat(eng, "ana", "!slots")
    assert all("url" in s for s in states[-1]["symbols"]) and len(states[-1]["symbols"]) == 6
