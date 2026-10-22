"""El worker de TTS no se reinicia para siempre si se cae apenas arranca (C-12 de la auditoría v2)."""
from PySide6.QtCore import QTimer

import tts


def test_worker_stops_retrying_after_repeated_crashes(monkeypatch):
    scheduled = []
    monkeypatch.setattr(QTimer, "singleShot", lambda ms, fn: scheduled.append(ms))
    worker = tts.SapiWorker("64")
    messages = []
    worker.crashed.connect(messages.append)
    for _ in range(tts.MAX_CRASHES):
        worker._on_finished()
    assert scheduled == [2000 * i for i in range(1, tts.MAX_CRASHES + 1)]   # espera cada vez más
    worker._on_finished()
    assert len(scheduled) == tts.MAX_CRASHES                                # ya no reintenta
    assert "se dejó de reintentar" in messages[-1]


def test_reaching_ready_resets_the_count(monkeypatch):
    monkeypatch.setattr(QTimer, "singleShot", lambda ms, fn: None)
    worker = tts.SapiWorker("64")
    for _ in range(3):
        worker._on_finished()
    worker._buffer = "READY\n"
    worker.process.readAllStandardOutput = lambda: b""
    worker._read_output()
    assert worker._crashes == 0
