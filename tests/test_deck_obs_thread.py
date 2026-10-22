"""Las acciones de OBS del Deck no corren en el hilo de la interfaz (C-07 de la auditoría v2)."""
from deck import ActionResult, DeckController


class SlowObs:
    """OBS falso: anota en qué orden le piden las cosas."""
    is_connected = True

    def __init__(self):
        self.calls = []

    def set_scene(self, name):
        self.calls.append(("set_scene", name))
        return True, f"Escena cambiada a '{name}'"

    def get_current_scene(self):
        self.calls.append(("get_current_scene",))
        return "Previa"

    def disconnect(self):
        pass


class FakeHotkeys:
    def unregister_all(self):
        pass


def make():
    logs, jobs, delivered = [], [], []
    deck = DeckController({"deck": {"buttons": [], "rules": []}}, obs_client=SlowObs(),
                          hotkey_manager=FakeHotkeys(), log_callback=lambda m, ok: logs.append((m, ok)))
    return deck, logs, jobs, delivered


def test_obs_actions_go_to_the_background_and_report_back_on_the_ui_thread():
    deck, logs, jobs, delivered = make()
    deck.background = jobs.append
    deck.deliver = delivered.append
    done = []
    deck.on_obs_done = lambda: done.append(True)

    res = deck.execute_action("obs.set_scene", scene_name="Juego")
    assert isinstance(res, ActionResult) and res.success
    assert deck.obs.calls == [] and len(jobs) == 1          # todavía no tocó OBS: quedó en el hilo de OBS
    jobs.pop()()                                            # corre el hilo de OBS
    assert deck.obs.calls == [("set_scene", "Juego")]
    assert logs == [] and len(delivered) == 1               # el aviso espera al hilo de la interfaz
    delivered.pop()()
    assert logs == [("Escena cambiada a 'Juego'", True)] and done == [True]


def test_other_actions_and_no_background_run_right_away():
    deck, logs, jobs, delivered = make()
    deck.execute_action("obs.set_scene", scene_name="Juego")   # sin hilo configurado: en el momento
    assert deck.obs.calls == [("set_scene", "Juego")]
    deck.background = jobs.append
    deck.execute_action("accion.inexistente")
    assert jobs == []


def test_rules_with_obs_read_the_scene_in_the_background_too():
    deck, logs, jobs, delivered = make()
    deck.background = jobs.append
    deck.deliver = delivered.append
    deck.rule_engine.evaluate = lambda ev: [type("R", (), {
        "name": "Raid", "action_id": "obs.set_scene", "action_params": {"scene_name": "Raid"},
        "revert_delay": 0})()]
    deck.handle_stream_event({"type": "raid"})
    assert deck.obs.calls == [] and len(jobs) == 1
    jobs.pop()()
    assert deck.obs.calls == [("set_scene", "Raid")]
    delivered.pop()()
    assert logs[-1] == ("[Regla 'Raid'] Disparada: Escena cambiada a 'Raid'", True)
