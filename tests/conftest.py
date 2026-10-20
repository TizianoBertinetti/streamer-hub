"""Configuración común de los tests: el código de la app (`app/`) en el path y Qt sin pantalla."""
import os
import sys

# Sin ventana: los tests corren igual en una PC sin monitor o en CI
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
for path in (os.path.join(ROOT, "app"), ROOT):
    if path not in sys.path:
        sys.path.insert(0, path)

# Una sola QApplication para toda la corrida: algunos tests necesitan widgets y estilos
# (QCoreApplication no alcanza) y Qt no deja crear otra después.
from PySide6.QtWidgets import QApplication  # noqa: E402

QT_APP = QApplication.instance() or QApplication([])
