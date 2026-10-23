"""Los ajustes usan DEFAULTS como esquema (A-2 de la auditoría v2)."""
import copy

from hub_settings import DEFAULTS, _merge_defaults


def test_missing_keys_are_filled_and_good_values_kept():
    data = {"tts": {"enabled": False}}
    _merge_defaults(data, DEFAULTS)
    assert data["tts"]["enabled"] is False
    assert data["aichar"]["max_per_hour"] == DEFAULTS["aichar"]["max_per_hour"]


def test_wrong_types_go_back_to_the_default_and_are_reported():
    data = {"tts": {"enabled": "sí"}, "aichar": {"max_per_hour": "mucho", "chat": "no es un dict"},
            "text_scale": 1}
    fixes = []
    _merge_defaults(data, DEFAULTS, fixes)
    assert data["tts"]["enabled"] is DEFAULTS["tts"]["enabled"]
    assert data["aichar"]["max_per_hour"] == DEFAULTS["aichar"]["max_per_hour"]
    assert data["aichar"]["chat"] == DEFAULTS["aichar"]["chat"]
    assert data["text_scale"] == 1                     # un entero vale donde se espera un número con coma
    assert set(fixes) == {"tts.enabled", "aichar.max_per_hour", "aichar.chat"}


def test_bool_and_numbers_are_not_mixed():
    data = {"aichar": {"max_per_hour": True}}
    fixes = []
    _merge_defaults(data, DEFAULTS, fixes)
    assert data["aichar"]["max_per_hour"] == DEFAULTS["aichar"]["max_per_hour"] and fixes == ["aichar.max_per_hour"]


def test_defaults_are_not_shared():
    a, b = {}, {}
    _merge_defaults(a, DEFAULTS)
    _merge_defaults(b, DEFAULTS)
    a["aichar"]["chat"]["ignore"].append("x")
    assert "x" not in b["aichar"]["chat"]["ignore"]
    assert copy.deepcopy(DEFAULTS)["aichar"]["chat"]["ignore"] == DEFAULTS["aichar"]["chat"]["ignore"]


def test_flexible_settings_accept_their_alternatives():
    data = {"clipper": {"vod_count": 20}}
    fixes = []
    _merge_defaults(data, DEFAULTS, fixes)
    assert data["clipper"]["vod_count"] == 20 and fixes == []
    data = {"clipper": {"vod_count": [1, 2]}}
    _merge_defaults(data, DEFAULTS, fixes)
    assert data["clipper"]["vod_count"] == DEFAULTS["clipper"]["vod_count"] and fixes == ["clipper.vod_count"]
