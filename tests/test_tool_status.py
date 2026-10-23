"""Badge de estado de cada herramienta (U-08 de la auditoría v2)."""
from tool_status import tool_status


def test_off_is_off():
    assert tool_status("alerts", {"alerts": {"enabled": False}}, True) == ("idle", "Apagado")


def test_overlay_tools_need_the_server_but_tts_does_not():
    assert tool_status("alerts", {"alerts": {"enabled": True}}, False) == ("warn", "Sin servidor")
    assert tool_status("alerts", {"alerts": {"enabled": True}}, True) == ("ok", "Activo")
    assert tool_status("tts", {"tts": {"enabled": True}}, False) == ("ok", "Activo")


def test_ai_characters_need_the_key_of_the_chosen_service():
    gemini = {"aichar": {"enabled": True, "provider": "gemini", "gemini_key": "", "openai_key": "sk"}}
    assert tool_status("aichar", gemini, True) == ("warn", "Falta la clave")
    gemini["aichar"]["gemini_key"] = "clave"
    assert tool_status("aichar", gemini, True) == ("ok", "Activo")
    assert tool_status("aichar", gemini, False) == ("warn", "Sin servidor")
