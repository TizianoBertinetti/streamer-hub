"""Control Deck: filtro de hotkeys de Windows y la conexión con OBS en un hilo (OBSWorker)."""
from __future__ import annotations

import threading
from typing import Callable

from PySide6.QtCore import (
    QAbstractNativeEventFilter,
    QObject,
    QTimer,
    Signal,
)

from deck import (
    MSG,
    OBSController,
)


# ============================================================================
# 1. FILTRO NATIVO PARA MENSAJES DE WINDOWS (HOTKEYS GLOBALES)
# ============================================================================


class WinHotKeyFilter(QAbstractNativeEventFilter):
    """Captura mensajes WM_HOTKEY (0x0312) desde la cola de mensajes de Windows."""

    def __init__(self, hotkey_manager):
        super().__init__()
        self.hotkey_manager = hotkey_manager

    def nativeEventFilter(self, event_type, message):
        if event_type in (b"windows_generic_MSG", "windows_generic_MSG"):
            try:
                addr = int(message)
                msg = MSG.from_address(addr)
                if msg.message == 0x0312:  # WM_HOTKEY
                    hotkey_id = int(msg.wParam)
                    self.hotkey_manager.handle_native_hotkey(hotkey_id)
                    return True, 0
            except Exception:  # noqa: BLE001, S110 - un mensaje de Windows que no es nuestro: se deja pasar
                pass
        return False, 0


# ============================================================================
# 2. WORKER DE OBS EN SEGUNDO PLANO (SIN BLOQUEAR LA GUI)
# ============================================================================


class OBSWorkerSignals(QObject):
    connection_changed = Signal(bool, str)
    data_refreshed = Signal(list, dict, list)  # scenes, sources_by_scene, inputs
    # Los intentos corren en hilos de Python sin event loop: el reintento se agenda en el hilo
    # de la interfaz con esta señal (un QTimer.singleShot desde el hilo nunca se dispararía)
    retry_requested = Signal(int)


class OBSWorker(QObject):
    """Gestiona la conexión y reconexión automática con backoff en hilo secundario."""

    HEALTH_MS = 10000   # cada cuánto se revisa que OBS siga abierto
    BACKOFF_START = 3.0  # segundos hasta el primer reintento (después crece hasta 15)

    def __init__(self, obs_controller: OBSController, get_config_cb: Callable[[], tuple[str, int, str]]):
        super().__init__()
        self.obs = obs_controller
        self.get_config = get_config_cb
        self.signals = OBSWorkerSignals()
        self.auto_reconnect = True
        self._backoff = self.BACKOFF_START
        self._timer = QTimer(self)
        self._timer.setSingleShot(True)
        self._timer.timeout.connect(self._reconnect_tick)
        self.signals.retry_requested.connect(self._timer.start)
        self._health = QTimer(self)
        self._health.setInterval(self.HEALTH_MS)
        self._health.timeout.connect(self._check_alive)
        self._is_connecting = False

    def start(self):
        self._health.start()
        self._attempt_connect()

    def connect_now(self):
        self._backoff = self.BACKOFF_START
        self.auto_reconnect = True
        self._health.start()
        self._attempt_connect()

    def disconnect_now(self):
        self.auto_reconnect = False
        self._timer.stop()
        self._health.stop()
        self.obs.disconnect()
        self.signals.connection_changed.emit(False, "Desconectado manualmente")

    def refresh_data(self):
        if not self.obs.is_connected:
            return

        def task():
            scenes = self.obs.get_scenes()
            sources_map = {}
            for s in scenes:
                sources_map[s] = self.obs.get_scene_items(s)
            inputs = self.obs.get_inputs()
            self.signals.data_refreshed.emit(scenes, sources_map, inputs)

        threading.Thread(target=task, daemon=True).start()

    def _attempt_connect(self):
        if self._is_connecting:
            return
        self._is_connecting = True

        def run():
            host, port, pwd = self.get_config()
            ok, msg = self.obs.connect(host=host, port=port, password=pwd)
            self._is_connecting = False
            self.signals.connection_changed.emit(ok, msg)
            if ok:
                self._backoff = self.BACKOFF_START
                self.refresh_data()
            else:
                self._schedule_retry()

        threading.Thread(target=run, daemon=True).start()

    def _schedule_retry(self):
        """Se puede llamar desde cualquier hilo."""
        if self.auto_reconnect:
            delay_ms = int(self._backoff * 1000)
            self._backoff = min(self._backoff * 1.5, 15.0)
            self.signals.retry_requested.emit(delay_ms)

    def _reconnect_tick(self):
        if self.auto_reconnect and not self.obs.is_connected:
            self._attempt_connect()

    def _check_alive(self):
        """Si OBS se cerró con la app abierta, marcarlo desconectado y empezar a reintentar."""
        if self._is_connecting or not self.obs.is_connected:
            return

        def run():
            if self.obs.ping():
                return
            self.obs.disconnect()
            self.signals.connection_changed.emit(False, "Se perdió la conexión con OBS")
            self._backoff = self.BACKOFF_START
            self._schedule_retry()

        threading.Thread(target=run, daemon=True).start()


# ============================================================================
# 3. DIÁLOGO PARA CAPTURAR TECLAS O COMBINACIONES
# ============================================================================
