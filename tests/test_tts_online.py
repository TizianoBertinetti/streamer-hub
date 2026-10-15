"""Voces en línea del TTS: catálogo, voces elegidas y el pedido a Streamlabs (sin red)."""
import io
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import tts_online as online
from tts import default_command_for, short_voice_name


class FakeResponse(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def test_catalog_has_no_repeated_names_or_keys():
    assert len(online.BY_KEY) == len(online.CATALOG) == len(online.BY_NAME)
    assert {provider for _k, _n, provider, _v in online.CATALOG} == set(online.PROVIDERS)


def test_names_and_commands():
    name = online.voice_name("edge-es-AR-Tomas")
    assert name == "En línea · Tomás (Argentina)"
    assert short_voice_name(name) == "Tomás (en línea)"
    assert default_command_for(name) == "!tomas"
    assert default_command_for(online.voice_name("sl-Penelope")) == "!penelope"


def test_enabled_keys_follow_the_catalog_and_skip_microsoft_without_its_package(monkeypatch):
    settings = {"online_voices": ["sl-Miguel", "edge-es-AR-Tomas", "ya-no-existe"]}
    monkeypatch.setattr(online, "edge_available", lambda: False)
    assert online.enabled_keys(settings) == ["sl-Miguel"]
    monkeypatch.setattr(online, "edge_available", lambda: True)
    assert online.enabled_keys(settings) == ["edge-es-AR-Tomas", "sl-Miguel"]
    assert online.enabled_keys({}) == []


def test_rate_percent_is_clamped():
    assert [online.rate_percent(r) for r in (-10, -2, 0, 3, 10)] == [-50, -16, 0, 24, 80]


def test_streamlabs_asks_for_the_link_and_saves_the_audio(tmp_path):
    calls = []

    def opener(req, timeout=None):
        calls.append(req)
        if req.full_url == online.STREAMLABS_URL:
            return FakeResponse(json.dumps({"success": True, "speak_url": "https://polly.example/a.mp3"}).encode())
        return FakeResponse(b"ID3audio")

    dest = tmp_path / "a.mp3"
    online.streamlabs("Miguel", "hola ñandú", str(dest), opener=opener)
    assert json.loads(calls[0].data) == {"voice": "Miguel", "text": "hola ñandú"}
    assert calls[1].full_url == "https://polly.example/a.mp3"
    assert dest.read_bytes() == b"ID3audio"


def test_streamlabs_error_says_why(tmp_path):
    def opener(req, timeout=None):
        return FakeResponse(json.dumps({"success": False, "message": "Voice not found"}).encode())

    try:
        online.streamlabs("Nadie", "hola", str(tmp_path / "a.mp3"), opener=opener)
    except RuntimeError as e:
        assert "Voice not found" in str(e)
    else:
        raise AssertionError("tenía que fallar")
