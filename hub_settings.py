"""Ajustes propios de la app de escritorio (TTS, VideoShare, tema...).

Van en hub_settings.json, separados de backend/config.json, porque el servidor
Node reescribe config.json con lo que tiene en memoria y pisaría estas claves.
"""
import copy
import json
import os

SETTINGS_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "hub_settings.json")

DEFAULTS = {
    "tts": {
        "enabled": True,
        "default_command": "!tts",
        "default_voice": "",
        "output": "",
        "read_username": True,
        "max_length": 200,
        "cooldown": 30,
        "max_queue": 20,
        "permission": "all",  # "all" | "mods"
        "platforms": {"kick": True, "tiktok": True, "twitch": True, "youtube": True},
        "kick_reward": "",
        "banned_words": [],
        "voices": {},  # descripción SAPI -> {"enabled", "command", "volume", "rate"}
    },
    "videoshare": {
        "command": "!play",
        "youtube": True,
        "tiktok": True,
        "autoplay": True,
        "max_per_user": 2,
        "max_queue": 30,
    },
    "kick_profile": "",
    "dark_mode": False,
}


def _merge_defaults(data, defaults):
    for key, value in defaults.items():
        if key not in data:
            data[key] = copy.deepcopy(value)
        elif isinstance(value, dict) and isinstance(data[key], dict) and value:
            _merge_defaults(data[key], value)
    return data


def load_settings():
    try:
        with open(SETTINGS_PATH, 'r', encoding='utf-8') as f:
            data = json.load(f)
    except (OSError, json.JSONDecodeError):
        data = {}
    return _merge_defaults(data, DEFAULTS)


def save_settings(data):
    tmp_path = SETTINGS_PATH + ".tmp"
    with open(tmp_path, 'w', encoding='utf-8') as f:
        json.dump(data, f, indent=2, ensure_ascii=False)
    os.replace(tmp_path, SETTINGS_PATH)
