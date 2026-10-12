"""Tests de community.py: encuestas, predicciones, metas y rankings."""
import copy
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication  # noqa: E402

from community import CommunityEngine, parse_choice, split_question  # noqa: E402
from hub_settings import DEFAULTS  # noqa: E402

app = QCoreApplication.instance() or QCoreApplication(sys.argv)


def make(blocked=False, **over):
    cfg = copy.deepcopy(DEFAULTS["community"])
    cfg.update(over)
    return CommunityEngine(cfg, numbers_blocked=lambda: blocked)


def chat(eng, user, msg, badges=None, platform="kick"):
    eng.handle_chat({"platform": platform, "username": user, "message": msg, "badges": badges or []})


def run(eng, seconds):
    for _ in range(seconds):
        eng.tick()


def test_parse_choice_and_split():
    opts = ["Rojo", "Azul", "Verde"]
    assert parse_choice("2", opts) == 1 and parse_choice(" #3 ", opts) == 2 and parse_choice("!1", opts) == 0
    assert parse_choice("azul", opts) == 1 and parse_choice("4", opts) is None and parse_choice("hola", opts) is None
    assert parse_choice("2", opts, numbers_ok=False) is None and parse_choice("!2", opts, numbers_ok=False) == 1
    assert split_question("¿Qué juego? | A | B ||") == ("¿Qué juego?", ["A", "B"])
    assert split_question("") == ("", [])


def test_poll_counts_one_vote_per_person_and_closes():
    eng = make()
    assert not eng.start_poll("¿Cuál?", ["solo uno"])
    assert eng.start_poll("¿Cuál?", ["A", "B", "C"], seconds=10)
    assert not eng.start_poll("otra", ["A", "B"])             # ya hay una abierta
    chat(eng, "ana", "1")
    chat(eng, "ana", "2")                                    # no puede cambiar
    chat(eng, "beto", "2")
    chat(eng, "beto", "hola")
    chat(eng, "ana", "B", platform="twitch")                 # otra plataforma, otra persona
    view = eng.poll_view()
    assert [o["votes"] for o in view["options"]] == [1, 2, 0] and view["totalVotes"] == 3
    run(eng, 10)
    assert eng.poll["state"] == "closed"
    view = eng.poll_view()
    assert [o["winner"] for o in view["options"]] == [False, True, False]
    run(eng, 12)
    assert eng.poll is None                                  # se esconde sola


def test_poll_votes_do_not_count_as_chat_activity():
    eng = make()
    eng.start_poll("¿Cuál?", ["A", "B"])
    chat(eng, "ana", "1")
    chat(eng, "ana", "hola che")
    chat(eng, "ana", "!comando")
    assert eng.leaderboard("chat") == [{"name": "ana", "value": 1}]


def test_numbers_blocked_while_another_game_uses_them():
    eng = make(blocked=True)
    eng.start_poll("¿Cuál?", ["A", "B"])
    chat(eng, "ana", "1")
    chat(eng, "beto", "!1")
    chat(eng, "cami", "b")
    assert [o["votes"] for o in eng.poll_view()["options"]] == [1, 1]


def test_mod_commands():
    eng = make()
    chat(eng, "ana", "!encuesta ¿Pizza? | si | no")           # sin permiso
    assert eng.poll is None
    chat(eng, "mod", "!encuesta ¿Pizza? | si | no", badges=["moderator"])
    assert eng.poll and eng.poll["options"] == ["si", "no"]
    chat(eng, "mod", "!encuesta cerrar", badges=["moderator"])
    assert eng.poll["state"] == "closed"
    chat(eng, "mod", "!prediccion ¿Gana? | si | no", badges=["moderator"])
    assert eng.pred["state"] == "open"
    chat(eng, "mod", "!prediccion cerrar", badges=["moderator"])
    chat(eng, "mod", "!prediccion ganador 2", badges=["moderator"])
    assert eng.pred["state"] == "resolved" and eng.pred["winner"] == 1
    assert eng.leaderboard("chat") == []                      # los comandos no cuentan como charla


def test_prediction_flow_scores_the_right_voters():
    eng = make()
    assert eng.start_prediction("¿Gana?", ["Gana", "Pierde"], seconds=20)
    chat(eng, "ana", "1")
    chat(eng, "beto", "2")
    chat(eng, "cami", "1")
    run(eng, 20)
    assert eng.pred["state"] == "locked"
    chat(eng, "tarde", "1")                                  # cerrada: ya no entra
    assert eng.prediction_view()["totalVotes"] == 3
    assert eng.resolve_prediction(5) == -1
    assert eng.resolve_prediction(0) == 2
    assert {r["name"] for r in eng.leaderboard("predictions")} == {"ana", "cami"}
    run(eng, 15)
    assert eng.pred is None


def test_goals_advance_with_events_and_report_completion():
    eng = make()
    reached = []
    eng.goal_reached.connect(reached.append)
    follows = eng.add_goal("Follows", "follow", 3)
    gifts = eng.add_goal("Regalos", "gift", 10)
    assert eng.add_goal("", "follow", 3) is None and eng.add_goal("x", "follow", 0) is None
    for _ in range(3):
        eng.handle_alert({"platform": "kick", "type": "follow", "username": "x"})
    eng.handle_alert({"platform": "kick", "type": "gift", "username": "rico", "amount": 4})
    eng.handle_alert({"platform": "kick", "type": "resub", "username": "y", "amount": 7})   # no hay meta de subs
    assert follows["current"] == 3 and follows["done"] and gifts["current"] == 4
    assert [g["label"] for g in reached] == ["Follows"]
    eng.handle_alert({"platform": "kick", "type": "follow", "username": "z"})
    assert len(reached) == 1                                  # no avisa dos veces
    eng.add_to_goal(follows["id"], -10)
    assert follows["current"] == 0 and not follows["done"]
    eng.reset_goal(gifts["id"])
    assert gifts["current"] == 0
    eng.remove_goal(gifts["id"])
    assert [g["id"] for g in eng.goals] == [follows["id"]]


def test_leaderboards_and_scopes():
    eng = make()
    for _ in range(3):
        chat(eng, "Ana", "hola")
    chat(eng, "beto", "hola")
    chat(eng, "Nightbot", "hola")                            # bots ignorados
    eng.handle_alert({"platform": "kick", "type": "gift", "username": "Rico", "amount": 5})
    eng.handle_alert({"platform": "kick", "type": "gift", "username": "rico", "amount": 2})
    eng.handle_alert({"platform": "kick", "type": "donation", "username": "gus", "amount": 12.5})
    assert eng.leaderboard("chat") == [{"name": "Ana", "value": 3}, {"name": "beto", "value": 1}]
    assert eng.leaderboard("gifts") == [{"name": "rico", "value": 7}]
    assert eng.leaderboard("donations") == [{"name": "gus", "value": 12.5}]
    eng.reset_leaderboard("session")
    assert eng.leaderboard("chat") == []
    assert eng.leaderboard("chat", scope="always")[0] == {"name": "Ana", "value": 3}   # el histórico sigue
    eng.reset_leaderboard("always")
    assert eng.leaderboard("chat", scope="always") == []


def test_disabled_platform_and_engine_are_ignored():
    eng = make(platforms={"kick": True, "tiktok": False, "twitch": True, "youtube": True})
    chat(eng, "ana", "hola", platform="tiktok")
    assert eng.leaderboard("chat") == []
    eng.settings["enabled"] = False
    chat(eng, "ana", "hola")
    assert eng.leaderboard("chat") == []


def test_overlay_state_shape_and_throttled_emit():
    eng = make(leaderboard={"boards": ["chat", "bogus", "gifts"], "scope": "session", "size": 2, "rotate": 9,
                            "ignore": []})
    states = []
    eng.state_changed.connect(lambda: states.append(1))
    chat(eng, "ana", "hola")
    chat(eng, "beto", "hola")
    chat(eng, "cami", "hola")
    assert states == []                                       # el chat no emite por mensaje
    eng.tick()
    assert len(states) == 1
    eng.tick()
    assert len(states) == 1                                   # y sin cambios no vuelve a emitir
    st = eng.overlay_state()
    assert [b["key"] for b in st["leaderboard"]["boards"]] == ["chat", "gifts"]
    assert len(st["leaderboard"]["boards"][0]["rows"]) == 2 and st["leaderboard"]["rotate"] == 9
    assert st["poll"] is None and st["prediction"] is None and st["goals"] == []


def test_layout_defaults_and_limits():
    from community import DEFAULT_LAYOUT, layout_of
    assert layout_of({}) == DEFAULT_LAYOUT
    got = layout_of({"layout": {"goals": {"pos": "bottom-right", "mx": 5000, "my": "x", "scale": 10},
                                "board": {"pos": "en la luna"}, "otra": {"pos": "top"}}})
    assert got["goals"] == {"pos": "bottom-right", "mx": 800, "my": 28, "scale": 40}
    assert got["board"] == DEFAULT_LAYOUT["board"] and set(got) == set(DEFAULT_LAYOUT)
    assert layout_of({})["poll"] is not DEFAULT_LAYOUT["poll"]      # copia: cambiarla no toca lo de por defecto
