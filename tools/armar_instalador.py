"""Arma el instalador de Windows (Inno Setup) con Python y Node propios.

    python tools/armar_instalador.py [carpeta de salida] [--version AAAA.MM.DD] [--sin-iscc]

Pasos (corre en Windows; lo usa el CI en .github/workflows/instalador.yml):
1. Copia a `build/Streamer Hub/` lo mismo que el .zip (lista blanca de tools/empaquetar.py), más
   `VERSION` y una configuración en blanco.
2. Baja Python (paquete NuGet oficial, sin instalar nada en la PC) a `runtime/python/` e instala ahí
   las versiones exactas de `requirements-lock.txt`.
3. Baja Node.js portable a `runtime/node/` (verifica el SHA-256 con SHASUMS256.txt de nodejs.org) y
   corre `npm ci --omit=dev` en el backend.
4. Compila `installer/streamer_hub.iss` con ISCC: deja `Streamer Hub AAAA.MM.DD - Instalar.exe`.

No firma el .exe: para eso hace falta un certificado de firma de código (ver project_status.md).
"""
import datetime
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import urllib.request
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import empaquetar  # noqa: E402

SRC = empaquetar.SRC
PYTHON_VERSION = "3.14.8"       # la misma serie con la que se desarrolla (3.14)
NODE_VERSION = "24.22.0"        # LTS
PYTHON_URL = f"https://api.nuget.org/v3-flatcontainer/python/{PYTHON_VERSION}/python.{PYTHON_VERSION}.nupkg"
NODE_BASE = f"https://nodejs.org/dist/v{NODE_VERSION}"
NODE_ZIP = f"node-v{NODE_VERSION}-win-x64.zip"
ISS = os.path.join(SRC, "installer", "streamer_hub.iss")


def log(*args):
    print("[instalador]", *args, flush=True)


def download(url):
    log("bajando", url)
    with urllib.request.urlopen(url, timeout=300) as r:
        return r.read()


def stage_app(stage, version):
    """Copia el código (lista blanca) y escribe VERSION y la configuración en blanco."""
    if os.path.isdir(stage):
        shutil.rmtree(stage)
    for rel in empaquetar.files_to_pack():
        dest = os.path.join(stage, *rel.split("/"))
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        shutil.copy2(os.path.join(SRC, *rel.split("/")), dest)
    with open(os.path.join(stage, "VERSION"), "w", encoding="utf-8") as f:
        f.write(version + "\n")
    # El instalador la copia solo si no existe: al actualizar no pisa la del usuario
    with open(os.path.join(stage, "backend", "config.default.json"), "w", encoding="utf-8") as f:
        json.dump(empaquetar.CONFIG, f, indent=2)


def nupkg_members(names):
    """Del paquete NuGet de Python solo sirve `tools/` (es la instalación completa)."""
    return [(n, n[len("tools/"):]) for n in names if n.startswith("tools/") and not n.endswith("/")]


def stage_python(stage, lock):
    dest = os.path.join(stage, "runtime", "python")
    with zipfile.ZipFile(io.BytesIO(download(PYTHON_URL))) as z:
        for name, rel in nupkg_members(z.namelist()):
            out = os.path.join(dest, *rel.split("/"))
            os.makedirs(os.path.dirname(out), exist_ok=True)
            with z.open(name) as src, open(out, "wb") as f:
                shutil.copyfileobj(src, f)
    py = os.path.join(dest, "python.exe")
    subprocess.run([py, "-m", "ensurepip", "--upgrade"], check=True)
    subprocess.run([py, "-m", "pip", "install", "--no-warn-script-location", "--disable-pip-version-check",
                    "-r", lock], check=True)
    # Lo que no hace falta para correr la app (tests de la biblioteca estándar, cachés)
    for rel in ("Lib/test", "Lib/idlelib/idle_test"):
        shutil.rmtree(os.path.join(dest, *rel.split("/")), ignore_errors=True)
    for base, dirs, _files in os.walk(dest):
        if "__pycache__" in dirs:
            shutil.rmtree(os.path.join(base, "__pycache__"))
            dirs.remove("__pycache__")


def sha256_for(shasums, filename):
    for line in shasums.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[1] == filename:
            return parts[0]
    raise ValueError(f"{filename} no está en SHASUMS256.txt")


def stage_node(stage):
    data = download(f"{NODE_BASE}/{NODE_ZIP}")
    expected = sha256_for(download(f"{NODE_BASE}/SHASUMS256.txt").decode(), NODE_ZIP)
    if hashlib.sha256(data).hexdigest() != expected:
        raise SystemExit(f"El SHA-256 de {NODE_ZIP} no coincide con el publicado")
    dest = os.path.join(stage, "runtime", "node")
    os.makedirs(dest, exist_ok=True)
    prefix = NODE_ZIP[:-4] + "/"
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        for name in ("node.exe", "LICENSE"):
            with z.open(prefix + name) as src, open(os.path.join(dest, name), "wb") as f:
                shutil.copyfileobj(src, f)
    # npm del sistema (en el CI, el de setup-node con la misma versión): solo baja los paquetes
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
    if os.name != "nt":
        raise SystemExit("El instalador se arma en Windows (los paquetes de Python son para win_amd64)")
    stage_app(stage, version)
    stage_python(stage, os.path.join(SRC, "requirements-lock.txt"))
    stage_node(stage)
    if not skip_iscc:
        compile_installer(stage, out_dir, version)


if __name__ == "__main__":
    main(sys.argv[1:])
