"""Tests del OBSWorker (deck_ui.py): reintentos de conexión y aviso si OBS se cierra."""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication, QEventLoop, QTimer  # noqa: E402

from deck_ui import OBSWorker  # noqa: E402

app = QCoreApplication.instance() or QCoreApplication(sys.argv)


class FakeOBS:
    """Falla las primeras `fails` conexiones; ping responde según `alive`."""

    def __init__(self, fails):
        self.fails = fails
        self.attempts = 0
        self.is_connected = False
        self.alive = True

    def connect(self, host=None, port=None, password=None):
        self.attempts += 1
        self.is_connected = self.attempts > self.fails
        return self.is_connected, "ok" if self.is_connected else "OBS cerrado"

    def disconnect(self):
        self.is_connected = False

    def ping(self):
        return self.alive

    def get_scenes(self):
        return []

    def get_scene_items(self, scene):
        return []

    def get_inputs(self):
        return []


def wait_until(cond, seconds=5.0):
    end = time.time() + seconds
    while not cond() and time.time() < end:
        loop = QEventLoop()
        QTimer.singleShot(20, loop.quit)
        loop.exec()
    return cond()


def make_worker(fails):
    obs = FakeOBS(fails)
    worker = OBSWorker(obs, lambda: ("localhost", 4455, ""))
    worker.BACKOFF_START = worker._backoff = 0.05
    events = []
    worker.signals.connection_changed.connect(lambda ok, msg: events.append((ok, msg)))
    return obs, worker, events


def test_retries_until_obs_opens():
    obs, worker, events = make_worker(fails=2)
    worker.start()
    # Esperar el aviso, no solo la conexión: is_connected se prende un instante antes de que llegue la señal
    assert wait_until(lambda: events and events[-1][0] is True), f"no reintentó: {events}"
    assert obs.attempts == 3
    worker.disconnect_now()


def test_notices_when_obs_closes_and_reconnects():
    obs, worker, events = make_worker(fails=0)
    worker.HEALTH_MS = 50
    worker._health.setInterval(50)
    worker.start()
    assert wait_until(lambda: obs.is_connected)
    obs.alive = False
    obs.fails = obs.attempts + 2      # OBS sigue cerrado un par de intentos
    assert wait_until(lambda: any(not ok and "perdió" in msg for ok, msg in events))
    obs.alive = True
    assert wait_until(lambda: obs.is_connected and obs.attempts >= obs.fails + 1)
    worker.disconnect_now()


def test_no_retry_after_manual_disconnect():
    obs, worker, events = make_worker(fails=100)
    worker.start()
    assert wait_until(lambda: obs.attempts >= 1)
    worker.disconnect_now()
    tries = obs.attempts
    wait_until(lambda: False, 0.4)
    assert obs.attempts <= tries + 1   # a lo sumo el que ya estaba en curso
