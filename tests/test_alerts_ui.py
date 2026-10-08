"""Tests de los ayudantes de Alertas (alerts_ui.py) y de la plantilla de TTS para alertas."""
import copy
import os
import sys

import pytest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import alerts_ui  # noqa: E402
from alerts_ui import TYPES, copy_custom_file, sample_event  # noqa: E402
from hub_settings import DEFAULTS  # noqa: E402


def test_sample_events_cover_every_type():
    for key, *_ in TYPES:
        ev = sample_event(key, "kick", "ana", 3)
        assert ev["type"] == key and ev["username"] == "ana" and ev["title"]
    don = sample_event("donation")
    assert don["platform"] == "youtube" and don["amountText"].startswith("ARS") and don["message"]
    assert sample_event("bits", amount=2)["amount"] == 200
    assert sample_event("resub", message="hola")["message"] == "hola"


def test_defaults_know_every_type():
    alerts = DEFAULTS["alerts"]
    for key, *_ in TYPES:
        assert key in alerts["types"] and key in alerts["seals"]
    assert "donation" in DEFAULTS["tts"]["alert_templates"]


def test_copy_custom_file(tmp_path, monkeypatch):
    monkeypatch.setattr(alerts_ui, "CUSTOM_DIR", str(tmp_path / "custom"))
    src = tmp_path / "Mi Sonido (final)!.MP3"
    src.write_bytes(b"ID3" + b"0" * 100)
    value = copy_custom_file(str(src), "sonido_sub")
    assert value == "custom/sonido_sub_Mi_Sonido_final.mp3"
    assert (tmp_path / "custom" / "sonido_sub_Mi_Sonido_final.mp3").exists()
    big = tmp_path / "grande.gif"
    with open(big, "wb") as fh:
        fh.truncate(16 * 1024 * 1024)
    with pytest.raises(ValueError):
        copy_custom_file(str(big), "imagen_raid")


def test_tts_reads_amount_text_and_message():
    from tts import TtsEngine
    from PySide6.QtCore import QCoreApplication
    QCoreApplication.instance() or QCoreApplication(sys.argv)
    cfg = copy.deepcopy(DEFAULTS["tts"])
    cfg.update(enabled=True, read_alerts=True)
    eng = TtsEngine(cfg)
    spoken = []
    eng._enqueue = lambda user, plat, text, voice, source="chat": spoken.append(text)
    eng.handle_alert({"type": "donation", "platform": "youtube", "username": "ana", "amount": 500,
                      "amountText": "ARS 500", "message": "¡Saludos!"})
    assert spoken == ["ana donó ARS 500 en Youtube. ¡Saludos!"]
