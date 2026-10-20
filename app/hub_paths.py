"""Carpeta de la app (donde está streamer_hub.pyw). El código vive en `app/`; los ajustes, `assets/`,
`backend/` y los registros quedan en la de arriba.

La copia instalada (tools/armar_instalador.py) trae su propio Python y Node en `runtime/`: con eso no
depende de lo que tenga instalado la PC."""
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RUNTIME = os.path.join(ROOT, "runtime")
BUNDLED = os.path.isdir(RUNTIME)
# Los extras opcionales (voces, subtítulos) se instalan en el Python de la app si es el propio:
# la carpeta es del usuario. Con el Python del sistema van a la carpeta del usuario (--user).
PIP_USER = [] if BUNDLED else ["--user"]


def add_bundled_runtime(root=ROOT, environ=os.environ):
    """Pone `runtime/node` (y `runtime/ffmpeg`, si está) al principio del PATH, para que `node` y
    `ffmpeg` sean los de la app aunque la PC tenga otros o ninguno."""
    extra = [os.path.join(root, "runtime", name) for name in ("node", "ffmpeg")]
    extra = [p for p in extra if os.path.isdir(p)]
    if extra:
        environ["PATH"] = os.pathsep.join(extra + [environ.get("PATH", "")])
    return extra
