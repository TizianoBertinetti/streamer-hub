"""Tests del Chaos Mod de Red Dead Redemption 2: perfil de juego, cliente WebSocket e instalador."""
import copy
import json
import sys
import time

from PySide6.QtCore import QCoreApplication
from PySide6.QtNetwork import QHostAddress
from PySide6.QtWebSockets import QWebSocketServer

import chaos_rdr2
from chaos import GAMES, ChaosClient, ChaosEngine, ChaosServer, effects_path, load_effects
from chaos_levels import RARITY_WEIGHTS, SEVERITY_NAMES
from hub_settings import DEFAULTS

app = QCoreApplication.instance() or QCoreApplication(sys.argv)


class FakeTransport:
    def __init__(self):
        self.sent = []

    def start(self, port):
        self.port = port
        return True, ""

    def stop(self):
        pass

    def send(self, payload):
        self.sent.append(payload)

    def is_connected(self):
        return True

    def deleteLater(self):
        pass


def make_engine(game="rdr2", **overrides):
    settings = copy.deepcopy(DEFAULTS["games"]["chaos"])
    settings["meta_chance"] = 0
    settings["game"] = game
    settings.update(overrides)
    engine = ChaosEngine(settings)
    engine.server = FakeTransport()
    return engine


def wait_until(condition, timeout=5.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        app.processEvents()
        if condition():
            return True
        time.sleep(0.01)
    return False


# ---------------------------------------------------------------- Lista de efectos

def test_rdr2_effects_have_their_own_levels():
    effects = load_effects(effects_path("rdr2"))
    assert len(effects) == 185
    assert len({e.id for e in effects}) == 185
    for e in effects:
        assert e.name and e.category
        assert e.severity in SEVERITY_NAMES and e.rarity in RARITY_WEIGHTS
        assert isinstance(e.instant, bool)
    by_id = {e.id: e for e in effects}
    assert by_id["snowstorm"].instant is False and by_id["give_player_money"].instant is True
    assert by_id["one_hit_ko"].severity == "extremo"


def test_bundled_mod_config_matches_the_effect_list():
    with open(chaos_rdr2.bundled_config(), encoding="utf-8") as f:
        config = json.load(f)
    assert config["app"] is True and config["port"] == GAMES["rdr2"].default_port
    assert {e["id"] for e in config["effects"]} == {e.id for e in load_effects(effects_path("rdr2"))}
    assert chaos_rdr2.has_bundle()


# ---------------------------------------------------------------- Motor

def test_rdr2_engine_uses_its_own_settings_and_app_votes():
    engine = make_engine("rdr2", vote_source="mod")
    assert engine.profile.app_connects
    assert engine.vote_source == "app"  # el mod de RDR2 no cuenta votos
    assert engine.game_cfg is engine.settings["rdr2"]
    engine.set_effect_level("snowstorm", severity="extremo")
    engine.set_effect_enabled("alt_tab", False)
    assert engine.settings["rdr2"]["effect_overrides"]["snowstorm"] == {"severity": "extremo"}
    assert "alt_tab" in engine.settings["rdr2"]["disabled_effects"]
    assert "snowstorm" not in engine.settings["effect_overrides"]  # los de GTA SA no se tocan
    engine.set_effect_level("snowstorm", severity="suave")  # volver al valor de la lista lo borra
    assert "snowstorm" not in engine.settings["rdr2"]["effect_overrides"]

    assert engine.start()
    assert engine.server.port == 9149
    engine.handle_chat({"platform": "kick", "username": "ana", "message": "2"})
    assert engine.votes == [0, 1, 0]


def test_set_game_switches_effects_and_transport_only_when_stopped():
    engine = ChaosEngine(copy.deepcopy(DEFAULTS["games"]["chaos"]))
    assert engine.game == "sa" and isinstance(engine.server, ChaosServer)
    sa_count = len(engine.effects)
    assert engine.set_game("rdr2")
    assert engine.settings["game"] == "rdr2" and len(engine.effects) == 185 != sa_count
    assert isinstance(engine.server, ChaosClient)
    engine.server = FakeTransport()
    engine.start()
    assert not engine.set_game("sa")  # con el Chaos andando no se cambia
    engine.stop()
    assert engine.set_game("sa") and isinstance(engine.server, ChaosServer)


def test_rdr2_fire_effect_and_instant_duration():
    engine = make_engine()
    effects = {e.id: e for e in engine.effects}
    engine.fire_effect(effects["snowstorm"], "Chat")
    engine.fire_effect(effects["give_player_money"], "Chat")
    sent = [m["data"] for m in engine.server.sent if m["type"] == "effect"]
    assert sent[0]["effectID"] == "snowstorm" and sent[0]["displayName"] == "Tormenta de nieve"
    assert sent[0]["duration"] == engine.severity_seconds("suave") * 1000
    assert sent[1]["subtext"] == "Chat"  # instantáneo: sin gravedad en el subtexto


def test_rdr2_rapid_fire_skips_effects_that_break_the_game():
    engine = make_engine()
    engine.start()
    assert engine.trigger_rapid_fire()
    for _ in range(80):
        engine._tick()
    fired = [m["data"]["effectID"] for m in engine.server.sent if m["type"] == "effect"]
    assert fired
    assert not any(k in eid for eid in fired for k in GAMES["rdr2"].rapid_fire_excluded)
    times = [m["data"] for m in engine.server.sent if m["type"] == "time"]
    assert any(t["rapidFire"] for t in times)


def test_rdr2_mod_messages_hello_status_and_viewer_name():
    engine = make_engine()
    engine.start()
    logs = []
    engine.log.connect(lambda msg, ok: logs.append((msg, ok)))
    ids = [{"id": e.id, "name": e.name, "timed": True, "duration": 30} for e in engine.effects[:-1]]
    engine._on_game_message({"type": "hello", "data": {"version": "1.3.0-hub", "enabled": True, "effects": ids}})
    assert engine.mod_info["version"] == "1.3.0-hub" and engine.mod_info["effects"] == 184
    assert any("no tiene 1 efecto" in msg for msg, ok in logs if not ok)

    engine._on_game_message({"type": "status", "data": {"enabled": False}})
    assert engine.mod_info["enabled"] is False

    engine.handle_chat({"platform": "twitch", "username": "Beto", "message": "hola"})
    engine._on_game_message({"type": "request_viewer_name"})
    assert engine.server.sent[-1] == {"type": "viewer_name", "data": {"name": "Beto"}}

    engine.stop()
    assert {"type": "idle"} in engine.server.sent


# ---------------------------------------------------------------- Cliente WebSocket

def test_chaos_client_connects_to_the_mod_and_retries():
    server = QWebSocketServer("mod de prueba", QWebSocketServer.NonSecureMode)
    assert server.listen(QHostAddress.LocalHost, 0)
    port = server.serverPort()
    received, sockets = [], []

    def on_connection():
        sock = server.nextPendingConnection()
        sock.textMessageReceived.connect(lambda text: received.append(json.loads(text)))
        sockets.append(sock)
        sock.sendTextMessage(json.dumps({"type": "hello", "data": {"version": "test", "effects": []}}))

    server.newConnection.connect(on_connection)
    client = ChaosClient()
    states, messages = [], []
    client.client_changed.connect(states.append)
    client.message_received.connect(messages.append)
    assert client.start(port)[0]
    assert wait_until(lambda: client.is_connected() and messages)
    assert messages[0]["type"] == "hello" and states == [True]

    client.send({"type": "time", "data": {"remaining": 10}})
    assert wait_until(lambda: received)
    assert received[0]["type"] == "time"

    sockets[0].close()  # el juego cargó otra partida: el mod reinicia el servidor
    assert wait_until(lambda: states == [True, False])
    assert wait_until(lambda: client.is_connected(), timeout=ChaosClient.RETRY_MS / 1000 + 3)
    client.stop()
    server.close()


# ---------------------------------------------------------------- Instalador

def test_install_checks_and_backs_up_the_original_mod(tmp_path):
    game = tmp_path / "RDR2"
    game.mkdir()
    check = chaos_rdr2.check_game_dir(str(game))
    assert not check.game_found and check.problems(9149) == ["en esa carpeta no está RDR2.exe"]
    assert not chaos_rdr2.install(str(game), 9149)[0]

    (game / "RDR2.exe").write_bytes(b"")
    (game / "ChaosMod.asi").write_bytes(b"mod original")
    (game / "ChaosMod").mkdir()
    (game / "ChaosMod" / "config.json").write_text('{"twitch": false, "effects": []}', encoding="utf-8")
    problems = chaos_rdr2.check_game_dir(str(game)).problems(9149)
    assert any("Script Hook" in p for p in problems) and any("versión para Streamer Hub" in p for p in problems)

    ok, _ = chaos_rdr2.install(str(game), 9150)
    assert ok
    assert (game / "ChaosMod.asi.original").read_bytes() == b"mod original"
    assert (game / "ChaosMod" / "config.json.original").exists()
    (game / "ScriptHookRDR2.dll").write_bytes(b"")
    (game / "dinput8.dll").write_bytes(b"")
    check = chaos_rdr2.check_game_dir(str(game))
    assert check.mod_up_to_date and check.config["port"] == 9150
    assert check.problems(9150) == []
    assert check.problems(9149) == ["el mod usa el puerto 9150 y la app el 9149"]

    # Reinstalar no pisa la copia del original
    assert chaos_rdr2.install(str(game), 9149)[0]
    assert (game / "ChaosMod.asi.original").read_bytes() == b"mod original"


def test_write_config_values_keeps_the_effect_list(tmp_path):
    config = tmp_path / "config.json"
    config.write_text(json.dumps({"app": True, "drawTimer": True, "effects": [{"id": "x"}]}), encoding="utf-8")
    assert chaos_rdr2.write_config_values(str(config), {"drawTimer": False})
    data = json.loads(config.read_text(encoding="utf-8"))
    assert data["drawTimer"] is False and data["effects"] == [{"id": "x"}]
    assert not chaos_rdr2.write_config_values(str(tmp_path / "no.json"), {"x": 1})
