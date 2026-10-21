"""Puntos del canal, sorteos y lo que no necesita audio de las voces neuronales."""
import io
import json
import os
import random
import sys
import tempfile

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import tts_neural as neural  # noqa: E402
from giveaway import Giveaway  # noqa: E402
from points import PointsEngine  # noqa: E402
from tts import default_command_for, short_voice_name  # noqa: E402

SUB = [{"type": "subscriber"}]


def chat(user, text, platform="kick", badges=None):
    return {"platform": platform, "username": user, "message": text, "badges": badges or []}


def make_points(**over):
    cfg = {"enabled": True, "name": "puntos", "per_message": 10, "cooldown": 60, "follow": 50, "sub": 500,
           "gift": 300, "raid": 200, "command": "!puntos", "give_command": "!dar", "ignore": ["nightbot"], **over}
    clock = [1000.0]
    said = []
    eng = PointsEngine(cfg, path=os.path.join(tempfile.mkdtemp(), "points.json"), say=said.append,
                       clock=lambda: clock[0])
    return eng, clock, said


def test_points_earn_with_cooldown_and_events():
    eng, clock, _said = make_points()
    eng.handle_chat(chat("Ana", "hola"))
    eng.handle_chat(chat("Ana", "hola de nuevo"))            # dentro del minuto: no suma otra vez
    eng.handle_chat(chat("Ana", "!comando"))
    eng.handle_chat(chat("Nightbot", "soy un bot"))
    eng.handle_chat({"platform": "kick", "username": "Ana", "message": "canje", "type": "reward"})
    assert eng.balance("kick", "ana") == 10 and eng.balance("kick", "nightbot") == 0
    clock[0] += 61
    eng.handle_chat(chat("ana", "sigo acá"))
    assert eng.balance("kick", "Ana") == 20 and eng.balance("twitch", "ana") == 0     # cada plataforma, su saldo
    eng.handle_alert({"type": "gift", "platform": "kick", "username": "Ana", "amount": 5})
    eng.handle_alert({"type": "follow", "platform": "kick", "username": "Beto"})
    eng.handle_alert({"type": "donation", "platform": "streamlabs", "username": "Caro", "amount": 9})
    eng.handle_alert({"type": "sub", "platform": "kick", "username": "Alguien"})
    assert eng.balance("kick", "ana") == 20 + 1500 and eng.balance("kick", "beto") == 50
    assert eng.top() == [("Ana", 1520), ("Beto", 50)]


def test_points_commands_spend_and_save():
    eng, clock, said = make_points()
    eng.add("kick", "Ana", 100)
    eng.handle_chat(chat("Ana", "!puntos"))
    eng.handle_chat(chat("Ana", "!puntos"))                  # repetido enseguida: no contesta dos veces
    assert said == ["@Ana tenés 100 puntos."]
    eng.handle_chat(chat("Ana", "!dar @Beto 30"))
    eng.handle_chat(chat("Ana", "!dar Beto 500"))            # no le alcanza
    eng.handle_chat(chat("Ana", "!dar Ana 10"))              # a sí misma no
    eng.handle_chat(chat("Ana", "!dar Beto -5"))
    assert (eng.balance("kick", "ana"), eng.balance("kick", "beto")) == (70, 30)
    assert eng.spend("kick", "Ana", 70) and not eng.spend("kick", "Ana", 1) and eng.spend("kick", "Ana", 0)
    assert eng.add("kick", "Ana", -50) == 0                  # nunca queda en negativo
    assert eng.add_by_name("beto", 5) and not eng.add_by_name("nadie", 5)
    eng.save()
    again = PointsEngine(eng.settings, path=eng.path)
    assert again.balance("kick", "beto") == 35
    eng.settings["enabled"] = False
    assert eng.spend("kick", "nadie", 999)                   # con los puntos apagados nada se cobra
    eng.handle_chat(chat("Zoe", "hola"))
    assert eng.balance("kick", "zoe") == 0


def test_giveaway_entries_cost_and_draw():
    cfg = {"keyword": "!sorteo", "who": "all", "sub_tickets": 3, "cost": 50}
    wallet = {"kick:ana": 100, "kick:beto": 10, "kick:caro": 60}
    said = []

    def charge(platform, user, amount):
        key = f"{platform}:{user.lower()}"
        if wallet.get(key, 0) < amount:
            return False
        wallet[key] -= amount
        return True
    g = Giveaway(cfg, charge=charge, say=said.append, rng=random.Random(7))
    g.handle_chat(chat("Ana", "!sorteo"))                    # todavía no abrió
    assert not g.entries
    g.start("una remera")
    assert "una remera" in said[0] and "50 puntos" in said[0]
    g.handle_chat(chat("Ana", "!SORTEO"))
    g.handle_chat(chat("Ana", "!sorteo"))                    # dos veces: una sola entrada, se cobra una vez
    g.handle_chat(chat("Beto", "!sorteo"))                   # no le alcanzan los puntos
    g.handle_chat(chat("Caro", "!sorteo porfa", badges=SUB))
    g.handle_chat(chat("Dani", "quiero el !sorteo"))         # la palabra tiene que ir al principio
    assert sorted(e["name"] for e in g.entries.values()) == ["Ana", "Caro"]
    assert wallet == {"kick:ana": 50, "kick:beto": 10, "kick:caro": 10} and g.total_tickets() == 4
    first = g.draw()
    second = g.draw()
    assert {first["name"], second["name"]} == {"Ana", "Caro"} and g.draw() is None    # el que gana sale de la lista
    assert not g.open and len(g.winners) == 2 and "ganó el sorteo de una remera" in said[-1]
    cfg["who"], cfg["cost"] = "subs", 0
    g.start()
    g.handle_chat(chat("Eva", "!sorteo"))
    g.handle_chat(chat("Caro", "!sorteo", badges=SUB))
    assert list(g.entries) == ["kick:caro"]


def test_giveaway_sub_tickets_weigh_more():
    g = Giveaway({"sub_tickets": 9}, rng=random.Random(1))
    wins = {"Sub": 0, "Otro": 0}
    for _ in range(300):
        g.start()
        g.handle_chat(chat("Sub", "!sorteo", badges=SUB))
        g.handle_chat(chat("Otro", "!sorteo"))
        wins[g.draw()["name"]] += 1
    assert wins["Sub"] > 240                                 # 9 de cada 10, más o menos


def test_neural_names_rate_and_download():
    name = neural.voice_name("es_AR-daniela-high")
    assert name == "Neural · Daniela (Argentina)" and neural.BY_NAME[name] == "es_AR-daniela-high"
    assert short_voice_name(name) == "Daniela (neuronal)" and default_command_for(name) == "!daniela"
    assert len({default_command_for(neural.voice_name(k)) for k, *_ in neural.CATALOG}) == len(neural.CATALOG)
    assert neural.rate_to_length(0) == 1.0 and neural.rate_to_length(10) == 0.5 and neural.rate_to_length(-10) == 1.5
    folder = tempfile.mkdtemp()
    asked = []

    class Reply(io.BytesIO):
        headers = {"Content-Length": "6"}

    def opener(req, timeout=0):
        asked.append(req.full_url)
        return Reply(b"modelo")
    seen = []
    assert neural.download("es_MX-ald-medium", progress=seen.append, folder=folder, opener=opener) == "Ald (México)"
    assert asked == [neural.REPO + "es/es_MX/ald/medium/es_MX-ald-medium.onnx.json",
                     neural.REPO + "es/es_MX/ald/medium/es_MX-ald-medium.onnx"]
    assert neural.installed(folder) == ["es_MX-ald-medium"] and seen[-1] == 1.0
    assert not [f for f in os.listdir(folder) if f.endswith(".part")]
    neural.remove("es_MX-ald-medium", folder)
    assert neural.installed(folder) == []


@pytest.mark.skipif(not neural.available() or not neural.installed(), reason="sin Piper o sin voces bajadas")
def test_neural_synthesize_real_voice():
    import wave
    dest = os.path.join(tempfile.mkdtemp(), "voz.wav")
    neural.synthesize(neural.installed()[0], "Hola chat, esto es una prueba.", dest)
    with wave.open(dest) as w:
        assert w.getnframes() / w.getframerate() > 0.8       # dijo algo de casi un segundo o más
    assert json.dumps(neural.installed())
