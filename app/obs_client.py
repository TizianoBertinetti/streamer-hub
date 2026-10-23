"""Cliente de OBS Studio (obs-websocket v5 vía obsws-python) para el Control Deck: seguro, en hilo y testeable.

Antes vivía en deck.py (se partió por tamaño: Q-1 de la auditoría v2). deck.py lo vuelve a exportar.
"""

from __future__ import annotations

import logging
import threading
from typing import Any, List, Optional, Tuple

# Silenciar logger de obsws_python para que no ensucie la consola ni imprima credenciales
logging.getLogger("obsws_python").setLevel(logging.CRITICAL)
logging.getLogger("obsws_python.baseclient").setLevel(logging.CRITICAL)
logging.getLogger("obsws_python.reqs").setLevel(logging.CRITICAL)


# ============================================================================
# 3. CLIENTE OBS-WEBSOCKET V5 DESACOPLADO Y SEGURO
# ============================================================================


class OBSController:
    """Cliente obs-websocket v5 con manejo seguro de desconexiones y sin bloqueo."""

    def __init__(self, host: str = "localhost", port: int = 4455, password: str = ""):
        self.host = host
        self.port = port
        self.password = password
        self.is_connected = False
        self._client: Any = None
        self._lock = threading.RLock()
        self.last_error = ""

    def connect(self, host: Optional[str] = None, port: Optional[int] = None, password: Optional[str] = None) -> Tuple[bool, str]:
        with self._lock:
            if host is not None:
                self.host = host
            if port is not None:
                self.port = port
            if password is not None:
                self.password = password

            self.disconnect()
            try:
                import obsws_python as obs
                # ReqClient síncrono; conexión con timeout corto para no colgar
                self._client = obs.ReqClient(
                    host=self.host,
                    port=self.port,
                    password=self.password,
                    timeout=3.0,
                )
                self.is_connected = True
                self.last_error = ""
                return True, "Conectado a OBS Studio exitosamente"
            except Exception as e:
                self.is_connected = False
                self._client = None
                self.last_error = f"No se pudo conectar a OBS: {type(e).__name__} ({e})"
                return False, self.last_error

    def disconnect(self):
        with self._lock:
            if self._client is not None:
                try:
                    if hasattr(self._client, "disconnect"):
                        self._client.disconnect()
                    elif hasattr(self._client, "base_client") and hasattr(self._client.base_client, "ws"):
                        self._client.base_client.ws.close()
                except Exception:  # noqa: BLE001, S110 - al desconectar: si OBS ya se fue no importa
                    pass
            self._client = None
            self.is_connected = False

    def ping(self) -> bool:
        """True si OBS sigue respondiendo (para notar que se cerró en medio del stream)."""
        with self._lock:
            if not self.is_connected or not self._client:
                return False
            try:
                self._client.get_version()
                return True
            except Exception as e:
                self.last_error = str(e)
                return False

    def get_scenes(self) -> List[str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return []
            try:
                resp = self._client.get_scene_list()
                scenes = getattr(resp, "scenes", [])
                result = []
                for s in scenes:
                    name = s.get("sceneName") if isinstance(s, dict) else getattr(s, "scene_name", None)
                    if name:
                        result.append(name)
                return result
            except Exception as e:
                self.last_error = str(e)
                return []

    def get_current_scene(self) -> str:
        with self._lock:
            if not self.is_connected or not self._client:
                return ""
            try:
                resp = self._client.get_current_program_scene()
                return getattr(resp, "current_program_scene_name", "") or ""
            except Exception as e:
                self.last_error = str(e)
                return ""

    def set_scene(self, scene_name: str) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.set_current_program_scene(scene_name)
                return True, f"Escena cambiada a '{scene_name}'"
            except Exception as e:
                return False, f"Error cambiando escena a '{scene_name}': {e}"

    def get_scene_items(self, scene_name: str) -> List[str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return []
            try:
                resp = self._client.get_scene_item_list(scene_name)
                items = getattr(resp, "scene_items", [])
                result = []
                for it in items:
                    name = it.get("sourceName") if isinstance(it, dict) else getattr(it, "source_name", None)
                    if name:
                        result.append(name)
                return result
            except Exception as e:
                self.last_error = str(e)
                return []

    def set_source_visibility(self, scene_name: str, source_name: str, visible: bool) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                item_id_resp = self._client.get_scene_item_id(scene_name, source_name)
                item_id = getattr(item_id_resp, "scene_item_id", None)
                if item_id is None and isinstance(item_id_resp, dict):
                    item_id = item_id_resp.get("sceneItemId")
                if item_id is None:
                    return False, f"No se encontró la fuente '{source_name}' en escena '{scene_name}'"

                self._client.set_scene_item_enabled(scene_name, item_id, visible)
                estado = "visible" if visible else "oculta"
                return True, f"Fuente '{source_name}' puesta como {estado} en '{scene_name}'"
            except Exception as e:
                return False, f"Error ajustando visibilidad de fuente '{source_name}': {e}"

    def toggle_source_visibility(self, scene_name: str, source_name: str) -> Tuple[bool, str, Optional[bool]]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado", None
            try:
                item_id_resp = self._client.get_scene_item_id(scene_name, source_name)
                item_id = getattr(item_id_resp, "scene_item_id", None)
                if item_id is None and isinstance(item_id_resp, dict):
                    item_id = item_id_resp.get("sceneItemId")
                if item_id is None:
                    return False, f"No se encontró la fuente '{source_name}' en '{scene_name}'", None

                state_resp = self._client.get_scene_item_enabled(scene_name, item_id)
                current = getattr(state_resp, "scene_item_enabled", None)
                if current is None and isinstance(state_resp, dict):
                    current = state_resp.get("sceneItemEnabled")
                new_state = not bool(current)

                self._client.set_scene_item_enabled(scene_name, item_id, new_state)
                estado = "visible" if new_state else "oculta"
                return True, f"Fuente '{source_name}' ahora está {estado} en '{scene_name}'", new_state
            except Exception as e:
                return False, f"Error alternando fuente '{source_name}': {e}", None

    def get_inputs(self) -> List[str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return []
            try:
                resp = self._client.get_input_list()
                inputs = getattr(resp, "inputs", [])
                result = []
                for inp in inputs:
                    name = inp.get("inputName") if isinstance(inp, dict) else getattr(inp, "input_name", None)
                    if name:
                        result.append(name)
                return result
            except Exception as e:
                self.last_error = str(e)
                return []

    def set_audio_mute(self, input_name: str, muted: bool) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.set_input_mute(input_name, muted)
                estado = "muteada" if muted else "activa"
                return True, f"Entrada de audio '{input_name}' ahora está {estado}"
            except Exception as e:
                return False, f"Error muteando '{input_name}': {e}"

    def toggle_audio_mute(self, input_name: str) -> Tuple[bool, str, Optional[bool]]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado", None
            try:
                resp = self._client.toggle_input_mute(input_name)
                is_muted = getattr(resp, "input_muted", None)
                if is_muted is None and isinstance(resp, dict):
                    is_muted = resp.get("inputMuted")
                estado = "muteada" if is_muted else "activa"
                return True, f"Entrada '{input_name}' alternada: ahora {estado}", is_muted
            except Exception as e:
                return False, f"Error alternando mute en '{input_name}': {e}", None

    def toggle_stream(self) -> Tuple[bool, str, Optional[bool]]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado", None
            try:
                resp = self._client.toggle_stream()
                active = getattr(resp, "output_active", None)
                msg = "Streaming iniciado" if active else "Streaming detenido"
                return True, msg, active
            except Exception as e:
                return False, f"Error alternando streaming: {e}", None

    def start_stream(self) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.start_stream()
                return True, "Streaming iniciado"
            except Exception as e:
                return False, f"Error iniciando streaming: {e}"

    def stop_stream(self) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.stop_stream()
                return True, "Streaming detenido"
            except Exception as e:
                return False, f"Error deteniendo streaming: {e}"

    def toggle_record(self) -> Tuple[bool, str, Optional[bool]]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado", None
            try:
                resp = self._client.toggle_record()
                active = getattr(resp, "output_active", None)
                msg = "Grabación iniciada" if active else "Grabación detenida"
                return True, msg, active
            except Exception as e:
                return False, f"Error alternando grabación: {e}", None

    def start_record(self) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.start_record()
                return True, "Grabación iniciada"
            except Exception as e:
                return False, f"Error iniciando grabación: {e}"

    def stop_record(self) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.stop_record()
                return True, "Grabación detenida"
            except Exception as e:
                return False, f"Error deteniendo grabación: {e}"

    def save_replay_buffer(self) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.save_replay_buffer()
                return True, "Replay buffer guardado en OBS"
            except Exception as e:
                return False, f"Error guardando replay buffer: {e}"

    def start_replay_buffer(self) -> Tuple[bool, str]:
        with self._lock:
            if not self.is_connected or not self._client:
                return False, "OBS no está conectado"
            try:
                self._client.start_replay_buffer()
                return True, "Replay buffer encendido"
            except Exception as e:
                return False, f"No se pudo encender el replay buffer: {e}"

    def replay_buffer_active(self) -> Optional[bool]:
        """True/False si está encendido; None si OBS no lo tiene habilitado (o no responde)."""
        with self._lock:
            if not self.is_connected or not self._client:
                return None
            try:
                return bool(getattr(self._client.get_replay_buffer_status(), "output_active", False))
            except Exception as e:
                self.last_error = str(e)
                return None

    def last_replay_path(self) -> str:
        with self._lock:
            if not self.is_connected or not self._client:
                return ""
            try:
                return getattr(self._client.get_last_replay_buffer_replay(), "saved_replay_path", "") or ""
            except Exception:
                return ""
