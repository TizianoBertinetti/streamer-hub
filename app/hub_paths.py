"""Carpeta de la app (donde está streamer_hub.pyw). El código vive en `app/`; los ajustes, `assets/`,
`backend/` y los registros quedan en la de arriba."""
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# Los extras opcionales (voces, subtítulos) se instalan con pip. En el entorno propio que arma el
# instalador (.venv) van ahí; con el Python del sistema, a la carpeta del usuario (--user).
PIP_USER = [] if sys.prefix != sys.base_prefix else ["--user"]
