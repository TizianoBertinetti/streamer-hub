"""Aviso de derechos de autor del Clipper (U-21 de la auditoría v2)."""
from clipper_ui import foreign_channels


def test_only_other_channels_need_permission():
    assert foreign_channels(["Uplifto", "uplifto", "Mi stream", ""], "uplifto") == []
    assert foreign_channels(["Julkarr", "uplifto", "Julkarr"], "Uplifto") == ["Julkarr"]
    assert foreign_channels(["Otro"], "") == ["Otro"]
