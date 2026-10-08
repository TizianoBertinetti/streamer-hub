"""Tests unitarios para la lógica del Control Deck (deck.py).

Verifica:
- Registro de acciones (toggles y triggers)
- Toggles sincronizados con settings
- Panic / restaurar estado previo
- Parseo y validación de hotkeys (F1-F24, modificadores, sintaxis inválida)
- Detección de duplicados internos y conflictos simulados del SO
- Evaluación de reglas por evento (tipo, plataforma, monto mínimo, enabled)
- Acciones de OBS con cliente mock (escenas, fuentes, mute, stream, record, replay)
- Manejo de OBS desconectado (mensajes claros, sin crasheos)
"""

import pytest
from deck import (
    parse_hotkey,
    normalize_hotkey_string,
    find_hotkey_duplicates,
    GlobalHotKeyManager,
    MockHotKeyBackend,
    PanicManager,
    ActionRegistry,
    RuleEngine,
    EventRule,
    DeckController,
    OBSController,
    MOD_CONTROL,
    MOD_ALT,
    MOD_SHIFT,
    VK_TABLE,
)


# ============================================================================
# 1. TESTS DE PARSEO Y VALIDACIÓN DE HOTKEYS
# ============================================================================


def test_parse_simple_hotkeys():
    # Teclas F1 a F24
    assert parse_hotkey("F1") == (0, VK_TABLE["F1"], "F1")
    assert parse_hotkey("f10") == (0, VK_TABLE["F10"], "F10")
    assert parse_hotkey("F24") == (0, VK_TABLE["F24"], "F24")

    # Letras y números
    assert parse_hotkey("a") == (0, ord("A"), "A")
    assert parse_hotkey("7") == (0, ord("7"), "7")
    assert parse_hotkey("Space") == (0, VK_TABLE["SPACE"], "SPACE")
    assert parse_hotkey("Enter") == (0, VK_TABLE["ENTER"], "ENTER")
    assert parse_hotkey("") is None
    assert parse_hotkey("   ") is None


def test_parse_combinations_with_modifiers():
    # Ctrl + F10
    mods, vk, canon = parse_hotkey("Ctrl+F10")
    assert mods == MOD_CONTROL
    assert vk == VK_TABLE["F10"]
    assert canon == "Ctrl+F10"

    # Desordenado: Shift + Ctrl + Alt + F5 -> Canónico Ctrl+Alt+Shift+F5
    mods, vk, canon = parse_hotkey("Shift + ctrl + Alt + f5")
    assert mods == (MOD_CONTROL | MOD_ALT | MOD_SHIFT)
    assert vk == VK_TABLE["F5"]
    assert canon == "Ctrl+Alt+Shift+F5"


def test_parse_invalid_hotkeys():
    # Sin tecla principal
    with pytest.raises(ValueError, match="falta la tecla principal"):
        parse_hotkey("Ctrl+Shift")

    # Tecla no reconocida
    with pytest.raises(ValueError, match="Tecla no reconocida"):
        parse_hotkey("Ctrl+TeclaInexistente")

    # Más de una tecla principal
    with pytest.raises(ValueError, match="más de una tecla principal"):
        parse_hotkey("Ctrl+A+B")


def test_normalize_hotkey_string():
    assert normalize_hotkey_string("ctrl + alt + f10") == "Ctrl+Alt+F10"
    assert normalize_hotkey_string("f12") == "F12"
    assert normalize_hotkey_string("") == ""


# ============================================================================
# 2. TESTS DE DUPLICADOS Y CONFLICTOS DE HOTKEYS
# ============================================================================


def test_find_hotkey_duplicates():
    btn_map = {
        0: "F10",
        1: "Ctrl+F1",
        2: "f10",  # Mismo que botón 0
        3: "",
    }
    dups = find_hotkey_duplicates(btn_map)
    assert len(dups) == 1
    assert "F10" in dups[0]


def test_hotkey_manager_sync_and_conflicts():
    # Simular que 'Ctrl+Alt+S' ya está tomado por otro software
    backend = MockHotKeyBackend(simulate_conflict_on={"Ctrl+Alt+S"})
    triggered = []
    manager = GlobalHotKeyManager(backend=backend, on_trigger=lambda bid: triggered.append(bid))

    buttons = [
        {"id": 0, "hotkey": "F10"},
        {"id": 1, "hotkey": "Ctrl+Alt+S"},  # En conflicto simulado
        {"id": 2, "hotkey": "F10"},         # Duplicado interno de botón 0
        {"id": 3, "hotkey": ""},
    ]

    warnings = manager.sync_buttons(buttons)
    assert len(warnings) >= 2
    # Conflicto detectado
    assert any("conflicto" in w.lower() for w in warnings)
    # Duplicado detectado
    assert any("múltiples botones" in w.lower() for w in warnings)

    # Disparar tecla F10 (botón 0)
    hk_id = manager._button_to_hkid[0]
    manager.handle_native_hotkey(hk_id)
    assert triggered == [0]

    # Desregistrar todo
    manager.unregister_all()
    assert len(backend.registered) == 0


# ============================================================================
# 3. TESTS DE PANIC MANAGER ("SILENCIAR TODO" / RESTAURAR)
# ============================================================================


def test_panic_manager_toggle():
    panic = PanicManager()
    assert not panic.is_active()

    # Estado inicial: TTS prendido, Alertas apagadas, VideoShare prendido
    state = {"tts": True, "alerts": False, "videoshare": True}

    def get_state():
        return dict(state)

    def apply_state(new_s):
        state.update(new_s)

    # 1er toggle: Activa pánico (apaga todo y recuerda estado previo)
    ok, msg, is_active = panic.toggle(get_state, apply_state)
    assert ok
    assert is_active
    assert panic.is_active()
    assert state == {"tts": False, "alerts": False, "videoshare": False}

    # 2do toggle: Desactiva pánico (restaura estado original)
    ok, msg, is_active = panic.toggle(get_state, apply_state)
    assert ok
    assert not is_active
    assert not panic.is_active()
    assert state == {"tts": True, "alerts": False, "videoshare": True}


# ============================================================================
# 4. TESTS DE TOGGLES Y SINCRONIZACIÓN CON SETTINGS
# ============================================================================


def test_deck_controller_toggles_and_sync():
    settings = {
        "tts": {"enabled": True, "read_alerts": False},
        "alerts": {"enabled": True},
        "videoshare": {"enabled": True},
        "deck": {
            "buttons": [
                {"id": 0, "action_id": "panic", "hotkey": "F10"},
                {"id": 1, "action_id": "tts.enabled", "hotkey": ""},
                {"id": 2, "action_id": "alerts.enabled", "hotkey": ""},
                {"id": 3, "action_id": "videoshare.enabled", "hotkey": ""},
            ],
            "rules": [],
        },
    }

    saved_called = []
    sync_notifications = []

    deck = DeckController(
        settings=settings,
        save_settings_callback=lambda: saved_called.append(True),
    )
    deck.add_sync_listener(lambda toggle_id, st: sync_notifications.append((toggle_id, st)))

    # Toggle TTS off
    res = deck.execute_action("tts.enabled")
    assert res.success
    assert res.new_state is False
    assert settings["tts"]["enabled"] is False
    assert ("tts.enabled", False) in sync_notifications
    assert len(saved_called) > 0

    # Toggle Alertas off
    res = deck.execute_action("alerts.enabled")
    assert res.success
    assert res.new_state is False
    assert settings["alerts"]["enabled"] is False
    assert ("alerts.enabled", False) in sync_notifications

    # Toggle VideoShare off
    res = deck.execute_action("videoshare.enabled")
    assert res.success
    assert res.new_state is False
    assert settings["videoshare"]["enabled"] is False
    assert ("videoshare.enabled", False) in sync_notifications

    # Consultar estado de botones
    assert deck.get_button_state(1) is False
    assert deck.get_button_state(2) is False
    assert deck.get_button_state(3) is False


def test_panic_via_deck_controller():
    settings = {
        "tts": {"enabled": True},
        "alerts": {"enabled": True},
        "videoshare": {"enabled": True},
        "deck": {
            "buttons": [{"id": 0, "action_id": "panic", "hotkey": "F10"}],
            "rules": [],
        },
    }
    deck = DeckController(settings=settings)

    # Disparar botón de pánico
    res = deck.execute_button(0)
    assert res.success
    assert res.new_state is True  # Panic activo
    assert settings["tts"]["enabled"] is False
    assert settings["alerts"]["enabled"] is False
    assert settings["videoshare"]["enabled"] is False

    # Volver a apretar pánico -> restaura
    res = deck.execute_button(0)
    assert res.success
    assert res.new_state is False  # Panic desactivado
    assert settings["tts"]["enabled"] is True
    assert settings["alerts"]["enabled"] is True
    assert settings["videoshare"]["enabled"] is True


# ============================================================================
# 5. TESTS DE DISPAROS DEL HUB (TTS SKIP, CLEAR, VIDEOSHARE SKIP)
# ============================================================================


class DummyTTS:
    def __init__(self):
        self.skipped = False
        self.cleared = False

    def skip(self):
        self.skipped = True

    def clear(self):
        self.cleared = True


class DummyVideoShare:
    def __init__(self):
        self.played_next = False

    def play_next(self):
        self.played_next = True


def test_hub_triggers():
    tts = DummyTTS()
    vs = DummyVideoShare()
    settings = {"deck": {"buttons": [], "rules": []}}

    deck = DeckController(settings=settings, tts_engine=tts, videoshare_manager=vs)

    res_skip = deck.execute_action("tts.skip")
    assert res_skip.success
    assert tts.skipped

    res_clear = deck.execute_action("tts.clear")
    assert res_clear.success
    assert tts.cleared

    res_vs = deck.execute_action("videoshare.skip")
    assert res_vs.success
    assert vs.played_next


# ============================================================================
# 6. TESTS DE EVALUACIÓN DE REGLAS POR EVENTO (AUTOMATIZACIONES)
# ============================================================================


def test_rule_engine_evaluation():
    rules_data = [
        {
            "id": "r1",
            "name": "Sub grande en Twitch",
            "enabled": True,
            "event_type": "sub",
            "platform": "twitch",
            "min_amount": 1,
            "action_id": "obs.set_scene",
            "action_params": {"scene_name": "Celebracion"},
        },
        {
            "id": "r2",
            "name": "Regalos masivos",
            "enabled": True,
            "event_type": "gift",
            "platform": "any",
            "min_amount": 10,
            "action_id": "tts.skip",
        },
        {
            "id": "r3",
            "name": "Regla desactivada",
            "enabled": False,
            "event_type": "any",
            "platform": "any",
            "min_amount": 0,
            "action_id": "tts.clear",
        },
    ]

    engine = RuleEngine(rules_data)

    # Caso 1: Sub en Twitch -> cumple r1
    ev_sub = {"type": "sub", "platform": "twitch", "amount": 1}
    matches = engine.evaluate(ev_sub)
    assert len(matches) == 1
    assert matches[0].id == "r1"

    # Caso 2: Sub en Kick -> r1 no cumple porque requiere twitch
    ev_kick_sub = {"type": "sub", "platform": "kick", "amount": 1}
    assert len(engine.evaluate(ev_kick_sub)) == 0

    # Caso 3: Regalo de 5 en Kick -> r2 pide min_amount 10
    ev_gift_small = {"type": "gift", "platform": "kick", "amount": 5}
    assert len(engine.evaluate(ev_gift_small)) == 0

    # Caso 4: Regalo de 20 en YouTube -> cumple r2 (platform: any, amount >= 10)
    ev_gift_large = {"type": "gift", "platform": "youtube", "amount": 20}
    matches = engine.evaluate(ev_gift_large)
    assert len(matches) == 1
    assert matches[0].id == "r2"

    # Caso 5: Regla r3 desactivada nunca dispara
    ev_any = {"type": "raid", "platform": "twitch", "amount": 100}
    assert len(engine.evaluate(ev_any)) == 0


# ============================================================================
# 7. TESTS DE OBS CON MOCK Y MANEJO DE DESCONEXIÓN
# ============================================================================


class MockReqClient:
    """Simula el cliente obsws_python.ReqClient."""

    def __init__(self):
        self.current_scene = "Escena Principal"
        self.scenes = [{"sceneName": "Escena Principal"}, {"sceneName": "Celebracion"}]
        self.sources = {"Escena Principal": {"Overlay": True, "Cam": True}}
        self.inputs = {"Mic/Aux": False, "Desktop": False}  # name: muted
        self.streaming = False
        self.recording = False
        self.replay_saved = False

    def get_scene_list(self):
        class Resp:
            scenes = [{"sceneName": "Escena Principal"}, {"sceneName": "Celebracion"}]

        return Resp()

    def get_current_program_scene(self):
        class Resp:
            current_program_scene_name = self.current_scene

        return Resp()

    def set_current_program_scene(self, name):
        self.current_scene = name

    def get_scene_item_list(self, scene_name):
        class Resp:
            scene_items = [{"sourceName": "Overlay"}, {"sourceName": "Cam"}]

        return Resp()

    def get_scene_item_id(self, scene_name, source_name):
        class Resp:
            scene_item_id = 42

        return Resp()

    def get_scene_item_enabled(self, scene_name, item_id):
        class Resp:
            scene_item_enabled = True

        return Resp()

    def set_scene_item_enabled(self, scene_name, item_id, enabled):
        self.sources.setdefault(scene_name, {})["Overlay"] = enabled

    def get_input_list(self):
        class Resp:
            inputs = [{"inputName": "Mic/Aux"}, {"inputName": "Desktop"}]

        return Resp()

    def set_input_mute(self, input_name, muted):
        self.inputs[input_name] = muted

    def toggle_input_mute(self, input_name):
        self.inputs[input_name] = not self.inputs.get(input_name, False)

        class Resp:
            input_muted = self.inputs[input_name]

        return Resp()

    def toggle_stream(self):
        self.streaming = not self.streaming

        class Resp:
            output_active = self.streaming

        return Resp()

    def start_stream(self):
        self.streaming = True

    def stop_stream(self):
        self.streaming = False

    def toggle_record(self):
        self.recording = not self.recording

        class Resp:
            output_active = self.recording

        return Resp()

    def start_record(self):
        self.recording = True

    def stop_record(self):
        self.recording = False

    def save_replay_buffer(self):
        self.replay_saved = True


def test_obs_controller_with_mock():
    obs = OBSController()
    mock_client = MockReqClient()
    obs._client = mock_client
    obs.is_connected = True

    # Escenas
    scenes = obs.get_scenes()
    assert "Escena Principal" in scenes
    assert "Celebracion" in scenes

    ok, msg = obs.set_scene("Celebracion")
    assert ok
    assert mock_client.current_scene == "Celebracion"

    # Fuentes
    ok, msg, state = obs.toggle_source_visibility("Escena Principal", "Overlay")
    assert ok
    assert state is False  # Antes era True, alternado a False

    # Audio
    ok, msg, state = obs.toggle_audio_mute("Mic/Aux")
    assert ok
    assert state is True  # Muteado
    ok, msg = obs.set_audio_mute("Mic/Aux", False)
    assert ok
    assert mock_client.inputs["Mic/Aux"] is False

    # Stream & Record & Replay
    ok, msg, st = obs.toggle_stream()
    assert ok and st is True
    ok, msg, rec = obs.toggle_record()
    assert ok and rec is True
    ok, msg = obs.save_replay_buffer()
    assert ok and mock_client.replay_saved


def test_obs_controller_when_disconnected():
    obs = OBSController()
    obs.is_connected = False
    obs._client = None

    # Las llamadas no crashean y retornan mensaje claro
    assert obs.get_scenes() == []
    assert obs.get_inputs() == []

    ok, msg = obs.set_scene("Cualquiera")
    assert not ok
    assert "OBS no está conectado" in msg

    ok, msg, _ = obs.toggle_audio_mute("Mic/Aux")
    assert not ok
    assert "OBS no está conectado" in msg

    ok, msg, _ = obs.toggle_stream()
    assert not ok
    assert "OBS no está conectado" in msg

    ok, msg = obs.save_replay_buffer()
    assert not ok
    assert "OBS no está conectado" in msg


def test_deck_actions_for_obs_disconnected():
    settings = {"deck": {"buttons": [], "rules": []}}
    deck = DeckController(settings=settings)
    deck.obs.is_connected = False

    res = deck.execute_action("obs.set_scene", scene_name="Juego")
    assert not res.success
    assert "OBS no está conectado" in res.message

    res = deck.execute_action("obs.save_replay_buffer")
    assert not res.success
    assert "OBS no está conectado" in res.message
