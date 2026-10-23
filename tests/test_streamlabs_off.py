"""Voces de Streamlabs apagadas por defecto (uso no oficial), sin sacárselas a quien ya las usaba."""
import tts_online as online


def keys(settings):
    return {row[0] for row in online.catalog(settings)}


def test_new_installs_do_not_offer_streamlabs():
    settings = {"online_voices": [], "streamlabs_voices": None}
    assert not any(k.startswith("sl-") for k in keys(settings))
    assert any(k.startswith("edge-") for k in keys(settings))


def test_who_already_used_them_keeps_them():
    settings = {"online_voices": ["sl-Miguel"], "streamlabs_voices": None}
    assert "sl-Miguel" in keys(settings)


def test_explicit_choice_wins():
    assert "sl-Mia" in keys({"online_voices": [], "streamlabs_voices": True})
    off = {"online_voices": ["sl-Miguel"], "streamlabs_voices": False}
    assert not any(k.startswith("sl-") for k in keys(off))
    assert online.enabled_keys(off) == []
