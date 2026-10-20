"""Arma el instalador de Windows (Inno Setup).

    python tools/armar_instalador.py [carpeta de salida] [--version AAAA.MM.DD] [--sin-iscc]

El instalador no trae Python ni Node.js: los instala el usuario (lo explica la pantalla «Antes de
instalar», `installer/antes_de_instalar.txt`). Pasos (lo usa el CI en .github/workflows/instalador.yml):
1. Copia a `build/Streamer Hub/` lo mismo que el .zip (lista blanca de tools/empaquetar.py), más
   `requirements-lock.txt`, `VERSION` y una configuración en blanco.
2. Corre `npm ci --omit=dev` en el backend: los paquetes de Node van adentro (pesan poco y así el
   usuario solo necesita Node, no npm ni internet para eso).
3. Compila `installer/streamer_hub.iss` con ISCC: deja `Streamer Hub AAAA.MM.DD - Instalar.exe`.
   Al instalar, crea `.venv` con el Python de la PC e instala ahí las versiones de requirements-lock.txt.

No firma el .exe: para eso hace falta un certificado de firma de código (ver project_status.md).
"""
import datetime
import json
import os
import shutil
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import empaquetar  # noqa: E402

SRC = empaquetar.SRC
ISS = os.path.join(SRC, "installer", "streamer_hub.iss")


def log(*args):
    print("[instalador]", *args, flush=True)


def stage_app(stage, version):
    """Copia el código (lista blanca) y escribe VERSION y la configuración en blanco."""
    if os.path.isdir(stage):
        shutil.rmtree(stage)
    for rel in empaquetar.files_to_pack() + ["requirements-lock.txt"]:
        dest = os.path.join(stage, *rel.split("/"))
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        shutil.copy2(os.path.join(SRC, *rel.split("/")), dest)
    with open(os.path.join(stage, "VERSION"), "w", encoding="utf-8") as f:
        f.write(version + "\n")
    # El instalador la copia solo si no existe: al actualizar no pisa la del usuario
    with open(os.path.join(stage, "backend", "config.default.json"), "w", encoding="utf-8") as f:
        json.dump(empaquetar.CONFIG, f, indent=2)


def stage_node_modules(stage):
    npm = shutil.which("npm") or shutil.which("npm.cmd")
    if not npm:
        raise SystemExit("Falta npm para instalar las dependencias del backend")
    subprocess.run([npm, "ci", "--omit=dev", "--no-audit", "--no-fund"], cwd=os.path.join(stage, "backend"),
                   check=True)


def find_iscc():
    for path in (shutil.which("iscc"),
                 os.path.expandvars(r"%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe"),
                 os.path.expandvars(r"%ProgramFiles%\Inno Setup 6\ISCC.exe"),
                 os.path.expandvars(r"%LocalAppData%\Programs\Inno Setup 6\ISCC.exe")):
        if path and os.path.isfile(path):
            return path
    return None


def compile_installer(stage, out_dir, version):
    iscc = find_iscc()
    if not iscc:
        raise SystemExit("Falta Inno Setup 6 (ISCC.exe): winget install JRSoftware.InnoSetup")
    subprocess.run([iscc, f"/DAppVersion={version}", f"/DSourceDir={stage}", f"/O{out_dir}", ISS], check=True)
    exe = os.path.join(out_dir, f"Streamer Hub {version} - Instalar.exe")
    log("listo:", exe, round(os.path.getsize(exe) / 1024 / 1024), "MB")
    return exe


def main(argv):
    args = list(argv)
    version = f"{datetime.date.today():%Y.%m.%d}"
    if "--version" in args:
        i = args.index("--version")
        version = args[i + 1]
        del args[i:i + 2]
    skip_iscc = "--sin-iscc" in args
    args = [a for a in args if a != "--sin-iscc"]
    out_dir = os.path.abspath(args[0] if args else os.path.join(SRC, "build"))
    stage = os.path.join(out_dir, "Streamer Hub")
    stage_app(stage, version)
    stage_node_modules(stage)
    if not skip_iscc:
        compile_installer(stage, out_dir, version)


if __name__ == "__main__":
    main(sys.argv[1:])
