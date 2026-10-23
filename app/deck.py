"""Control Deck: lógica del panel de control estilo Stream Deck.

Incluye:
- Registro desacoplado de acciones (TTS, Alertas, VideoShare, Panic y OBS).
- Las hotkeys globales viven en hotkeys.py y el cliente de OBS en obs_client.py (se reexportan acá).
- Gestor de Panic ("Silenciar todo" / restaurar estado anterior).
- Motor de reglas de automatización por stream_event.
"""

from __future__ import annotations

import copy
import logging
import threading
import time
from dataclasses import dataclass, field
from typing import Any, Callable, Dict, List, Optional, Tuple

import hub_log

# Silenciar logger de obsws_python para que no ensucie la consola ni imprima credenciales
logging.getLogger("obsws_python").setLevel(logging.CRITICAL)
logging.getLogger("obsws_python.baseclient").setLevel(logging.CRITICAL)
logging.getLogger("obsws_python.reqs").setLevel(logging.CRITICAL)


from hotkeys import (  # noqa: F401 - se reexportan: deck_ui y los tests los importan de acá
    VK_TABLE,
    MOD_ALT,
    MOD_CONTROL,
    MOD_SHIFT,
    MOD_WIN,
    MOD_NOREPEAT,
    MOD_NAMES,
    normalize_hotkey_string,
    parse_hotkey,
    find_hotkey_duplicates,
    MSG,
    HotKeyRegistration,
    IHotKeyBackend,
    WindowsNativeHotKeyBackend,
    MockHotKeyBackend,
    GlobalHotKeyManager,
)
from obs_client import OBSController  # noqa: F401

# ============================================================================
# 4. GESTOR DE PANIC ("SILENCIAR TODO" / RESTAURAR ESTADO PREVIO)
# ============================================================================


class PanicManager:
    """Guarda y restaura el estado previo de TTS, Alertas y VideoShare al presionar Panic."""

    def __init__(self):
        self._saved_state: Optional[Dict[str, bool]] = None

    def is_active(self) -> bool:
        return self._saved_state is not None

    def toggle(
        self,
        get_states: Callable[[], Dict[str, bool]],
        apply_states: Callable[[Dict[str, bool]], None],
    ) -> Tuple[bool, str, bool]:
        """Alterna el estado de pánico.

        Retorna:
            (success, mensaje, is_now_panic_active)
        """
        if self._saved_state is None:
            current = get_states()
            self._saved_state = {
                "tts": bool(current.get("tts", True)),
                "alerts": bool(current.get("alerts", True)),
                "videoshare": bool(current.get("videoshare", True)),
            }
            # Silenciar todo
            apply_states({"tts": False, "alerts": False, "videoshare": False})
            return True, "○ Silenciar Todo ACTIVADO (TTS, Alertas y VideoShare apagados)", True
        else:
            to_restore = copy.deepcopy(self._saved_state)
            self._saved_state = None
            apply_states(to_restore)
            return True, "○ Silenciar Todo DESACTIVADO (Estados restaurados)", False


# ============================================================================
# 5. REGISTRO DE ACCIONES DEL DECK
# ============================================================================


DECK_PAGES = 3          # páginas de la botonera
DECK_PER_PAGE = 12      # teclas por página (4 × 3)
MAX_CHAIN = 3           # pasos que puede sumar una tecla después de su acción

# Datos que pide cada acción: (clave, rótulo). Los usan el editor de teclas y sus pasos encadenados.
ACTION_PARAMS = {
    "obs.set_scene": (("scene_name", "Escena"),),
    "obs.toggle_source": (("scene_name", "Escena"), ("source_name", "Fuente")),
    "obs.show_source": (("scene_name", "Escena"), ("source_name", "Fuente")),
    "obs.hide_source": (("scene_name", "Escena"), ("source_name", "Fuente")),
    "obs.toggle_audio_mute": (("input_name", "Entrada de audio"),),
    "obs.mute_audio": (("input_name", "Entrada de audio"),),
    "obs.unmute_audio": (("input_name", "Entrada de audio"),),
    "chat.send": (("text", "Mensaje"),),
}


@dataclass
class ActionResult:
    success: bool
    message: str
    is_toggle: bool = False
    new_state: Optional[bool] = None


@dataclass
class DeckAction:
    id: str
    name: str
    category: str
    action_type: str  # "toggle" | "trigger"
    description: str = ""
    handler: Optional[Callable[..., ActionResult]] = None
    get_state: Optional[Callable[..., bool]] = None
    param_schema: List[Dict[str, str]] = field(default_factory=list)


class ActionRegistry:
    """Registro central de acciones ejecutables por el Deck y automatizaciones."""

    def __init__(self):
        self._actions: Dict[str, DeckAction] = {}

    def register(self, action: DeckAction):
        self._actions[action.id] = action

    def get(self, action_id: str) -> Optional[DeckAction]:
        return self._actions.get(action_id)

    def list_actions(self) -> List[DeckAction]:
        return list(self._actions.values())


# ============================================================================
# 6. MOTOR DE REGLAS POR EVENTO (AUTOMATIZACIONES)
# ============================================================================


@dataclass
class EventRule:
    id: str
    name: str
    enabled: bool = True
    event_type: str = "any"  # any, sub, resub, gift, bits, donation, raid, follow, other
    platform: str = "any"  # any, twitch, kick, tiktok, youtube
    min_amount: float = 0.0
    action_id: str = ""
    action_params: Dict[str, Any] = field(default_factory=dict)
    revert_delay: float = 0.0  # segundos (0 = no revertir)


class RuleEngine:
    """Evalúa stream_event contra la lista de reglas configuradas."""

    def __init__(self, rules: Optional[List[Dict[str, Any]]] = None):
        self.rules: List[EventRule] = []
        if rules:
            self.load_from_dicts(rules)

    def load_from_dicts(self, dict_list: List[Dict[str, Any]]):
        self.rules = []
        for d in dict_list:
            self.rules.append(
                EventRule(
                    id=str(d.get("id", "")),
                    name=str(d.get("name", "Regla")),
                    enabled=bool(d.get("enabled", True)),
                    event_type=str(d.get("event_type", "any")).lower(),
                    platform=str(d.get("platform", "any")).lower(),
                    min_amount=float(d.get("min_amount", 0) or 0),
                    action_id=str(d.get("action_id", "")),
                    action_params=dict(d.get("action_params") or {}),
                    revert_delay=float(d.get("revert_delay", 0) or 0),
                )
            )

    def to_dicts(self) -> List[Dict[str, Any]]:
        return [
            {
                "id": r.id,
                "name": r.name,
                "enabled": r.enabled,
                "event_type": r.event_type,
                "platform": r.platform,
                "min_amount": r.min_amount,
                "action_id": r.action_id,
                "action_params": r.action_params,
                "revert_delay": r.revert_delay,
            }
            for r in self.rules
        ]

    def evaluate(self, event: Dict[str, Any]) -> List[EventRule]:
        """Retorna las reglas que coinciden con el evento recibido."""
        if not event or not isinstance(event, dict):
            return []

        ev_type = str(event.get("type", "other")).lower()
        ev_plat = str(event.get("platform", "other")).lower()
        try:
            ev_amount = float(event.get("amount", 1) or 1)
        except (ValueError, TypeError):
            ev_amount = 1.0

        matching = []
        for r in self.rules:
            if not r.enabled:
                continue
            if r.event_type != "any" and r.event_type != ev_type:
                continue
            if r.platform != "any" and r.platform != ev_plat:
                continue
            if ev_amount < r.min_amount:
                continue
            matching.append(r)
        return matching


# ============================================================================
# 7. CONTROLADOR PRINCIPAL DEL DECK (SIN GUI DIRECTA)
# ============================================================================


class DeckController:
    """Controlador que vincula ajustes, acciones, OBS, hotkeys y reglas."""

    def __init__(
        self,
        settings: Dict[str, Any],
        obs_client: Optional[OBSController] = None,
        hotkey_manager: Optional[GlobalHotKeyManager] = None,
        tts_engine: Any = None,
        videoshare_manager: Any = None,
        sio_client: Any = None,
        save_settings_callback: Optional[Callable[[], None]] = None,
        log_callback: Optional[Callable[[str, bool], None]] = None,
        toggle_feedback_callback: Optional[Callable[[str, bool], None]] = None,
    ):
        self.settings = settings
        self.obs = obs_client or OBSController(
            host=settings.get("obs_host", "localhost"),
            port=settings.get("obs_port", 4455),
            password=settings.get("obs_password", ""),
        )
        self.hotkeys = hotkey_manager or GlobalHotKeyManager(on_trigger=self.execute_button)
        self.tts = tts_engine
        self.videoshare = videoshare_manager
        self.sio = sio_client
        self.save_settings = save_settings_callback or (lambda: None)
        self.log_callback = log_callback or (lambda msg, ok: None)
        self.toggle_feedback = toggle_feedback_callback or (lambda name, state: None)

        self.panic_manager = PanicManager()
        self.registry = ActionRegistry()
        self.rule_engine = RuleEngine(self.settings.get("deck", {}).get("rules", []))
        self._sync_listeners: List[Callable[[str, bool], None]] = []
        # Cómo esperar entre los pasos de una tecla. La app lo cambia por un QTimer para que los pasos
        # corran en el hilo de la interfaz; `on_chain_step` avisa para repintar las teclas.
        self.schedule: Callable[[float, Callable[[], None]], None] = \
            lambda seconds, fn: threading.Timer(seconds, fn).start()
        self.on_chain_step: Callable[[], None] = lambda: None
        # Las acciones de OBS esperan la red (hasta 3 s si OBS no contesta): la app pasa acá un hilo propio
        # para que no traben la interfaz. `deliver` vuelve al hilo de la interfaz con el resultado.
        # None = todo en el momento (tests y uso sin Qt).
        self.background: Optional[Callable[[Callable[[], None]], None]] = None
        self.deliver: Callable[[Callable[[], None]], None] = lambda fn: fn()
        self.on_obs_done: Callable[[], None] = lambda: None

        self._register_default_actions()

    def add_sync_listener(self, callback: Callable[[str, bool], None]):
        """Permite que la UI escuche cuando un toggle cambió de valor (ej. 'tts.enabled')."""
        self._sync_listeners.append(callback)

    def _notify_toggle_changed(self, toggle_id: str, new_state: bool):
        for listener in self._sync_listeners:
            try:
                listener(toggle_id, new_state)
            except Exception as e:  # noqa: BLE001 - un error de la interfaz no puede cortar la acción
                hub_log.write(f"[Deck] Falló al mostrar el cambio de '{toggle_id}': {type(e).__name__}: {e}")
        self.toggle_feedback(toggle_id, new_state)

    # --- Acciones internas ---
    def _register_default_actions(self):
        # 1. Panic
        self.registry.register(
            DeckAction(
                id="panic",
                name="Silenciar todo / restaurar (pánico)",
                category="Hub",
                action_type="toggle",
                description="Apaga TTS, Alertas y VideoShare de golpe. Al volver a presionar restaura el estado previo.",
                handler=lambda **p: self._action_panic(),
                get_state=lambda: self.panic_manager.is_active(),
            )
        )

        # 2. TTS Toggles y Disparos
        self.registry.register(
            DeckAction(
                id="tts.enabled",
                name="TTS: Activar / Desactivar",
                category="TTS",
                action_type="toggle",
                handler=lambda **p: self._action_toggle_setting("tts", "enabled", "TTS"),
                get_state=lambda: bool(self.settings.get("tts", {}).get("enabled", True)),
            )
        )
        self.registry.register(
            DeckAction(
                id="tts.read_alerts",
                name="TTS: leer alertas sí/no",
                category="TTS",
                action_type="toggle",
                handler=lambda **p: self._action_toggle_setting("tts", "read_alerts", "TTS lectura de alertas"),
                get_state=lambda: bool(self.settings.get("tts", {}).get("read_alerts", False)),
            )
        )
        self.registry.register(
            DeckAction(
                id="tts.skip",
                name="TTS: Saltar audio actual",
                category="TTS",
                action_type="trigger",
                handler=lambda **p: self._action_tts_skip(),
            )
        )
        self.registry.register(
            DeckAction(
                id="tts.clear",
                name="TTS: Limpiar toda la cola",
                category="TTS",
                action_type="trigger",
                handler=lambda **p: self._action_tts_clear(),
            )
        )

        # 3. Alertas Toggles y Disparos
        self.registry.register(
            DeckAction(
                id="alerts.enabled",
                name="Alertas: Activar / Desactivar Overlay",
                category="Alertas",
                action_type="toggle",
                handler=lambda **p: self._action_toggle_alerts(),
                get_state=lambda: bool(self.settings.get("alerts", {}).get("enabled", True)),
            )
        )
        self.registry.register(
            DeckAction(
                id="alerts.test",
                name="Alertas: Probar Alerta en Pantalla",
                category="Alertas",
                action_type="trigger",
                handler=lambda **p: self._action_alerts_test(**p),
            )
        )

        # 4. VideoShare Toggles y Disparos
        self.registry.register(
            DeckAction(
                id="videoshare.enabled",
                name="VideoShare: aceptar pedidos sí/no",
                category="VideoShare",
                action_type="toggle",
                handler=lambda **p: self._action_toggle_setting("videoshare", "enabled", "VideoShare"),
                get_state=lambda: bool(self.settings.get("videoshare", {}).get("enabled", True)),
            )
        )
        self.registry.register(
            DeckAction(
                id="videoshare.skip",
                name="VideoShare: Saltar Video Actual",
                category="VideoShare",
                action_type="trigger",
                handler=lambda **p: self._action_vs_skip(),
            )
        )
        self.registry.register(
            DeckAction(
                id="videoshare.pause",
                name="VideoShare: Pausar / Reanudar",
                category="VideoShare",
                action_type="trigger",
                handler=lambda **p: self._action_vs_pause(),
            )
        )

        # 5. OBS Studio
        self.registry.register(
            DeckAction(
                id="obs.set_scene",
                name="OBS: Cambiar a Escena",
                category="OBS",
                action_type="trigger",
                param_schema=[{"name": "scene_name", "type": "scene", "label": "Nombre de la escena"}],
                handler=lambda **p: self._action_obs_set_scene(p.get("scene_name", "")),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.toggle_source",
                name="OBS: Alternar Fuente (Mostrar/Ocultar)",
                category="OBS",
                action_type="toggle",
                param_schema=[
                    {"name": "scene_name", "type": "scene", "label": "Escena"},
                    {"name": "source_name", "type": "source", "label": "Fuente"},
                ],
                handler=lambda **p: self._action_obs_toggle_source(p.get("scene_name", ""), p.get("source_name", "")),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.show_source",
                name="OBS: Mostrar Fuente",
                category="OBS",
                action_type="trigger",
                param_schema=[
                    {"name": "scene_name", "type": "scene", "label": "Escena"},
                    {"name": "source_name", "type": "source", "label": "Fuente"},
                ],
                handler=lambda **p: self._action_obs_set_source(p.get("scene_name", ""), p.get("source_name", ""), True),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.hide_source",
                name="OBS: Ocultar Fuente",
                category="OBS",
                action_type="trigger",
                param_schema=[
                    {"name": "scene_name", "type": "scene", "label": "Escena"},
                    {"name": "source_name", "type": "source", "label": "Fuente"},
                ],
                handler=lambda **p: self._action_obs_set_source(p.get("scene_name", ""), p.get("source_name", ""), False),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.toggle_audio_mute",
                name="OBS: silenciar o activar audio",
                category="OBS",
                action_type="toggle",
                param_schema=[{"name": "input_name", "type": "input", "label": "Entrada de audio"}],
                handler=lambda **p: self._action_obs_toggle_mute(p.get("input_name", "")),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.mute_audio",
                name="OBS: silenciar audio",
                category="OBS",
                action_type="trigger",
                param_schema=[{"name": "input_name", "type": "input", "label": "Entrada de audio"}],
                handler=lambda **p: self._action_obs_set_mute(p.get("input_name", ""), True),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.unmute_audio",
                name="OBS: activar audio",
                category="OBS",
                action_type="trigger",
                param_schema=[{"name": "input_name", "type": "input", "label": "Entrada de audio"}],
                handler=lambda **p: self._action_obs_set_mute(p.get("input_name", ""), False),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.toggle_stream",
                name="OBS: transmitir o cortar",
                category="OBS",
                action_type="toggle",
                handler=lambda **p: self._action_obs_toggle_stream(),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.start_stream",
                name="OBS: empezar a transmitir",
                category="OBS",
                action_type="trigger",
                handler=lambda **p: self._action_obs_stream(True),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.stop_stream",
                name="OBS: cortar la transmisión",
                category="OBS",
                action_type="trigger",
                handler=lambda **p: self._action_obs_stream(False),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.toggle_record",
                name="OBS: Alternar Grabación",
                category="OBS",
                action_type="toggle",
                handler=lambda **p: self._action_obs_toggle_record(),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.start_record",
                name="OBS: Iniciar Grabación",
                category="OBS",
                action_type="trigger",
                handler=lambda **p: self._action_obs_record(True),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.stop_record",
                name="OBS: Detener Grabación",
                category="OBS",
                action_type="trigger",
                handler=lambda **p: self._action_obs_record(False),
            )
        )
        self.registry.register(
            DeckAction(
                id="obs.save_replay_buffer",
                name="OBS: guardar el búfer de repetición",
                category="OBS",
                action_type="trigger",
                handler=lambda **p: self._action_obs_replay(),
            )
        )

    # --- Handlers concretos ---
    def _action_panic(self) -> ActionResult:
        def get_states():
            return {
                "tts": bool(self.settings.get("tts", {}).get("enabled", True)),
                "alerts": bool(self.settings.get("alerts", {}).get("enabled", True)),
                "videoshare": bool(self.settings.get("videoshare", {}).get("enabled", True)),
            }

        def apply_states(states: Dict[str, bool]):
            if "tts" in states:
                self.settings.setdefault("tts", {})["enabled"] = states["tts"]
                self._notify_toggle_changed("tts.enabled", states["tts"])
            if "alerts" in states:
                self.settings.setdefault("alerts", {})["enabled"] = states["alerts"]
                self._notify_toggle_changed("alerts.enabled", states["alerts"])
                self._broadcast_alerts_config()
            if "videoshare" in states:
                self.settings.setdefault("videoshare", {})["enabled"] = states["videoshare"]
                self._notify_toggle_changed("videoshare.enabled", states["videoshare"])
            self.save_settings()

        ok, msg, is_panic = self.panic_manager.toggle(get_states, apply_states)
        self._notify_toggle_changed("panic", is_panic)
        return ActionResult(success=ok, message=msg, is_toggle=True, new_state=is_panic)

    def _action_toggle_setting(self, section: str, key: str, label: str) -> ActionResult:
        cfg = self.settings.setdefault(section, {})
        current = bool(cfg.get(key, True))
        new_val = not current
        cfg[key] = new_val
        self.save_settings()
        action_id = f"{section}.{key}"
        self._notify_toggle_changed(action_id, new_val)
        estado = "ACTIVADO" if new_val else "DESACTIVADO"
        return ActionResult(success=True, message=f"{label} {estado}", is_toggle=True, new_state=new_val)

    def _action_toggle_alerts(self) -> ActionResult:
        cfg = self.settings.setdefault("alerts", {})
        current = bool(cfg.get("enabled", True))
        new_val = not current
        cfg["enabled"] = new_val
        self.save_settings()
        self._broadcast_alerts_config()
        self._notify_toggle_changed("alerts.enabled", new_val)
        estado = "ACTIVADO" if new_val else "DESACTIVADO"
        return ActionResult(success=True, message=f"Overlay de Alertas {estado}", is_toggle=True, new_state=new_val)

    def _broadcast_alerts_config(self):
        if self.sio and getattr(self.sio, "connected", False):
            try:
                self.sio.emit("update_alerts_config", self.settings.get("alerts", {}))
            except Exception as e:  # noqa: BLE001 - socket caído: se anota, el overlay la recibe al reconectar
                self.log_callback(f"No se pudo mandar la configuración de alertas al overlay: {e}", False)

    def _action_alerts_test(self, **kwargs) -> ActionResult:
        if self.sio and getattr(self.sio, "connected", False):
            payload = {
                "type": kwargs.get("type", "sub"),
                "platform": kwargs.get("platform", "twitch"),
                "username": kwargs.get("username", "DeckUser"),
                "amount": kwargs.get("amount", 1),
                "title": kwargs.get("title", "¡Alerta probada desde el Control Deck!"),
            }
            try:
                self.sio.emit("test_stream_event", payload)
                return ActionResult(success=True, message="Alerta de prueba enviada al overlay")
            except Exception as e:
                return ActionResult(success=False, message=f"Error enviando alerta: {e}")
        return ActionResult(success=False, message="Servidor local desconectado: no se pudo enviar alerta de prueba")

    def _action_tts_skip(self) -> ActionResult:
        if self.tts and hasattr(self.tts, "skip"):
            self.tts.skip()
            return ActionResult(success=True, message="TTS: mensaje actual omitido")
        return ActionResult(success=False, message="TTS no inicializado")

    def _action_tts_clear(self) -> ActionResult:
        if self.tts and hasattr(self.tts, "clear"):
            self.tts.clear()
            return ActionResult(success=True, message="TTS: cola de audios vaciada")
        return ActionResult(success=False, message="TTS no inicializado")

    def _action_vs_skip(self) -> ActionResult:
        if self.videoshare and hasattr(self.videoshare, "play_next"):
            self.videoshare.play_next()
            return ActionResult(success=True, message="VideoShare: pasando al siguiente video")
        return ActionResult(success=False, message="VideoShare no inicializado")

    def _action_vs_pause(self) -> ActionResult:
        vs = self.videoshare
        if not vs or not hasattr(vs, "toggle_pause"):
            return ActionResult(success=False, message="VideoShare no inicializado")
        if not vs.current:
            return ActionResult(success=False, message="VideoShare: no hay nada reproduciéndose")
        vs.toggle_pause()
        return ActionResult(success=True, message="VideoShare: " + ("en pausa" if vs.paused else "reanudado"))

    def _action_obs_set_scene(self, scene_name: str) -> ActionResult:
        if not scene_name:
            return ActionResult(success=False, message="OBS: nombre de escena vacío")
        ok, msg = self.obs.set_scene(scene_name)
        return ActionResult(success=ok, message=msg)

    def _action_obs_toggle_source(self, scene_name: str, source_name: str) -> ActionResult:
        if not scene_name or not source_name:
            return ActionResult(success=False, message="OBS: falta especificar escena o fuente")
        ok, msg, state = self.obs.toggle_source_visibility(scene_name, source_name)
        return ActionResult(success=ok, message=msg, is_toggle=True, new_state=state)

    def _action_obs_set_source(self, scene_name: str, source_name: str, visible: bool) -> ActionResult:
        if not scene_name or not source_name:
            return ActionResult(success=False, message="OBS: falta especificar escena o fuente")
        ok, msg = self.obs.set_source_visibility(scene_name, source_name, visible)
        return ActionResult(success=ok, message=msg)

    def _action_obs_toggle_mute(self, input_name: str) -> ActionResult:
        if not input_name:
            return ActionResult(success=False, message="OBS: falta especificar entrada de audio")
        ok, msg, state = self.obs.toggle_audio_mute(input_name)
        return ActionResult(success=ok, message=msg, is_toggle=True, new_state=state)

    def _action_obs_set_mute(self, input_name: str, muted: bool) -> ActionResult:
        if not input_name:
            return ActionResult(success=False, message="OBS: falta especificar entrada de audio")
        ok, msg = self.obs.set_audio_mute(input_name, muted)
        return ActionResult(success=ok, message=msg)

    def _action_obs_toggle_stream(self) -> ActionResult:
        ok, msg, state = self.obs.toggle_stream()
        return ActionResult(success=ok, message=msg, is_toggle=True, new_state=state)

    def _action_obs_stream(self, start: bool) -> ActionResult:
        ok, msg = self.obs.start_stream() if start else self.obs.stop_stream()
        return ActionResult(success=ok, message=msg)

    def _action_obs_toggle_record(self) -> ActionResult:
        ok, msg, state = self.obs.toggle_record()
        return ActionResult(success=ok, message=msg, is_toggle=True, new_state=state)

    def _action_obs_record(self, start: bool) -> ActionResult:
        ok, msg = self.obs.start_record() if start else self.obs.stop_record()
        return ActionResult(success=ok, message=msg)

    def _action_obs_replay(self) -> ActionResult:
        ok, msg = self.obs.save_replay_buffer()
        return ActionResult(success=ok, message=msg)

    # --- Ejecución general ---
    def execute_action(self, action_id: str, **params) -> ActionResult:
        action = self.registry.get(action_id)
        if not action:
            msg = f"Acción desconocida '{action_id}'"
            self.log_callback(msg, False)
            return ActionResult(success=False, message=msg)

        if not action.handler:
            msg = f"Acción '{action_id}' no tiene handler definido"
            self.log_callback(msg, False)
            return ActionResult(success=False, message=msg)

        if self._goes_to_background(action_id):
            def job():
                res = self._run_handler(action_id, action, params)
                self.deliver(lambda: self._obs_finished(res.message, res.success))
            self.background(job)
            return ActionResult(success=True, message=f"{action.name}: enviado a OBS")

        res = self._run_handler(action_id, action, params)
        self.log_callback(res.message, res.success)
        return res

    def _goes_to_background(self, action_id: str) -> bool:
        return self.background is not None and action_id.startswith("obs.")

    @staticmethod
    def _run_handler(action_id: str, action: "DeckAction", params: Dict[str, Any]) -> "ActionResult":
        try:
            return action.handler(**params)
        except Exception as e:
            return ActionResult(success=False, message=f"Error ejecutando '{action_id}': {e}")

    def _obs_finished(self, message: str, success: bool):
        """En el hilo de la interfaz, cuando OBS contestó."""
        self.log_callback(message, success)
        self.on_obs_done()

    def execute_button(self, button_id: int) -> ActionResult:
        buttons = self.settings.get("deck", {}).get("buttons", [])
        btn = next((b for b in buttons if b.get("id") == button_id), None)
        if not btn:
            msg = f"Botón {button_id} no encontrado en la configuración"
            self.log_callback(msg, False)
            return ActionResult(success=False, message=msg)

        action_id = btn.get("action_id", "").strip()
        if not action_id:
            msg = f"Botón {button_id} ('{btn.get('label', '')}') sin acción asignada"
            self.log_callback(msg, False)
            return ActionResult(success=False, message=msg)

        params = btn.get("params") or {}
        result = self.execute_action(action_id, **params)
        self._run_chain(btn.get("then") or [])
        return result

    def _run_chain(self, steps: List[Dict[str, Any]]):
        """Los pasos que siguen a la acción de la tecla, cada uno después de su espera (en segundos)."""
        at = 0.0
        for step in steps[:MAX_CHAIN]:
            action_id = str(step.get("action_id") or "").strip()
            if not action_id:
                continue
            try:
                at += max(0.0, float(step.get("delay") or 0))
            except (TypeError, ValueError):
                pass

            def run(a=action_id, p=dict(step.get("params") or {})):
                self.execute_action(a, **p)
                self.on_chain_step()
            if at <= 0:
                run()
            else:
                self.schedule(at, run)

    def get_action_state(self, action_id: str) -> Optional[bool]:
        action = self.registry.get(action_id)
        if action and action.get_state:
            try:
                return action.get_state()
            except Exception:
                return None
        return None

    def get_button_state(self, button_id: int) -> Optional[bool]:
        buttons = self.settings.get("deck", {}).get("buttons", [])
        btn = next((b for b in buttons if b.get("id") == button_id), None)
        if not btn:
            return None
        action_id = btn.get("action_id", "").strip()
        return self.get_action_state(action_id)

    # --- Triggers de eventos (Automatizaciones) ---
    def handle_stream_event(self, event: Dict[str, Any]):
        """Evalúa el evento recibido y ejecuta las reglas coincidentes."""
        matches = self.rule_engine.evaluate(event)
        for rule in matches:
            if self._goes_to_background(rule.action_id):
                # Toda la regla en el hilo de OBS: también leer la escena actual espera la red
                self.background(lambda r=rule: self._run_rule(r, background=True))
            else:
                self._run_rule(rule, background=False)

    def _run_rule(self, rule: "EventRule", background: bool):
        prev_scene = ""
        if rule.revert_delay > 0 and rule.action_id == "obs.set_scene":
            prev_scene = self.obs.get_current_scene()
        action = self.registry.get(rule.action_id)
        if action is None or not action.handler:
            res = ActionResult(success=False, message=f"Acción desconocida '{rule.action_id}'")
        else:
            res = self._run_handler(rule.action_id, action, rule.action_params)
        msg = f"[Regla '{rule.name}'] Disparada: {res.message}"
        if background:
            self.deliver(lambda: self._obs_finished(msg, res.success))
        else:
            self.log_callback(res.message, res.success)
            self.log_callback(msg, res.success)
        if rule.revert_delay > 0:
            self._schedule_revert(rule, prev_scene)

    def _schedule_revert(self, rule: EventRule, prev_scene: str):
        delay = float(rule.revert_delay)

        def do_revert():
            time.sleep(delay)
            # Este hilo no es el de la interfaz: el aviso vuelve por `deliver`
            if rule.action_id == "obs.set_scene" and prev_scene:
                self.obs.set_scene(prev_scene)
                msg = f"[Regla '{rule.name}'] Revertido a escena anterior '{prev_scene}'"
                self.deliver(lambda: self._obs_finished(msg, True))
            elif rule.action_id == "obs.show_source":
                p = rule.action_params
                self.obs.set_source_visibility(p.get("scene_name", ""), p.get("source_name", ""), False)
                msg = f"[Regla '{rule.name}'] Revertido: fuente '{p.get('source_name')}' ocultada"
                self.deliver(lambda: self._obs_finished(msg, True))

        t = threading.Thread(target=do_revert, daemon=True)
        t.start()

    def reload_hotkeys(self) -> List[str]:
        buttons = self.settings.get("deck", {}).get("buttons", [])
        return self.hotkeys.sync_buttons(buttons)

    def shutdown(self):
        self.hotkeys.unregister_all()
        self.obs.disconnect()
