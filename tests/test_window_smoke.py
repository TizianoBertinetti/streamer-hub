"""Smoke test de la ventana principal de Streamer Hub (StreamerHub).

Construye la ventana completa sin pantalla y sin red, recorre todas las
herramientas verificando que la interfaz monte y responda sin errores, y limpia
el estado al cerrar sin tocar archivos del repositorio.
"""
import importlib.machinery
import importlib.util
import os

from PySide6.QtWidgets import QApplication

import alert_sources
import emotes
import hub_log
import hub_paths
import hub_server
import hub_settings
import points
import subathon
import tts
import update_check


def test_window_smoke_traverses_all_tools(monkeypatch, tmp_path):
    monkeypatch.setenv("QT_QPA_PLATFORM", "offscreen")

    # Aislar las rutas de ajustes, estado y logs en un directorio temporal
    temp_dir = str(tmp_path)
    monkeypatch.setattr(hub_paths, "ROOT", temp_dir)
    monkeypatch.setattr(hub_settings, "SETTINGS_PATH", os.path.join(temp_dir, "hub_settings.json"))
    monkeypatch.setattr(points, "POINTS_PATH", os.path.join(temp_dir, "points.json"))
    monkeypatch.setattr(subathon, "SUBATHON_PATH", os.path.join(temp_dir, "subathon.json"))
    monkeypatch.setattr(emotes, "CACHE_PATH", os.path.join(temp_dir, "emotes_cache.json"))
    monkeypatch.setattr(hub_log, "LOG_DIR", os.path.join(temp_dir, "logs"))
    monkeypatch.setattr(hub_log, "LOG_PATH", os.path.join(temp_dir, "logs", "streamer_hub.log"))

    # Anular red, servidor local, chequeo de updates y TTS
    monkeypatch.setattr(hub_server.ServerManager, "start", lambda self: None)
    monkeypatch.setattr(hub_server.ServerManager, "connect_socket", lambda self: None)
    monkeypatch.setattr(update_check.UpdateCheck, "start", lambda self: None)
    monkeypatch.setattr(alert_sources.ExternalAlerts, "start", lambda self: None)
    monkeypatch.setattr(tts.TtsEngine, "start", lambda self: None)

    # Cargar streamer_hub.pyw mediante SourceFileLoader
    repo_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    pyw_path = os.path.join(repo_root, "streamer_hub.pyw")
    loader = importlib.machinery.SourceFileLoader("streamer_hub", pyw_path)
    spec = importlib.util.spec_from_loader("streamer_hub", loader)
    assert spec is not None
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)

    app = QApplication.instance() or QApplication([])

    win = mod.StreamerHub()
    try:
        assert win.tool_pages, "win.tool_pages no debería estar vacío"
        for key in list(win.tool_pages.keys()):
            win.show_tool(key)
            app.processEvents()
            assert win.tool_pages[key].isVisible() or win.pages.currentWidget() == win.tool_pages[key]
    finally:
        win.close()
        app.processEvents()

    # Verificar que no se haya escrito hub_settings.json en el repo
    assert not os.path.exists(os.path.join(repo_root, "hub_settings.json"))
