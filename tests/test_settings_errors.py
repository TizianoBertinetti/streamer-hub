"""Mensajes de error del perfil de Kick en palabras (U-23 de la auditoría v2)."""
from settings_ui import profile_error_text


def test_profile_errors_are_explained():
    assert "No existe" in profile_error_text("HTTP Error 404: Not Found")
    assert "en un rato" in profile_error_text("HTTP Error 403: Forbidden")
    assert "internet" in profile_error_text("<urlopen error [Errno 11001] getaddrinfo failed>")
    assert "HTTP" not in profile_error_text("algo raro")
