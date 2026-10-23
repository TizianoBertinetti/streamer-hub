"""Arma el .zip para pasarle la app a otra persona.

    python tools/empaquetar.py [carpeta de salida]

Deja `Streamer Hub AAAA-MM-DD.zip` (por defecto, al lado de la carpeta del proyecto) con el código, un
instalador (`1_Instalar.bat`: instala con winget lo que falte y las dependencias), un acceso para abrirla,
un LEEME y una configuración en blanco. No lleva tus ajustes, cuentas, emotes, clips ni registros.
"""
import datetime
import json
import os
import re
import sys
import zipfile

SRC = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ROOT = "Streamer Hub"
# Lista blanca: solo esto entra al .zip. Cualquier archivo nuevo (ajustes, cuentas, estado de una
# herramienta) queda afuera hasta que se sume acá a propósito.
INCLUDE = (
    "streamer_hub.pyw", "requirements.txt", "POLITICA_DE_DATOS.md",
    "app/", "assets/",
    "backend/package.json", "backend/package-lock.json",
    "backend/tools.json", "backend/public",   # backend/public y backend/public_<herramienta>/
)
# Los módulos del servidor (server.js y lo que requiere) van todos: si se suma uno nuevo y quedara
# afuera, el servidor no arranca en la PC del que instala. Los tests del servidor no.
BACKEND_JS = re.compile(r"backend/[\w-]+\.js")
BACKEND_JS_SKIP = re.compile(r".*\.test\.js")
# Aun dentro de la lista blanca, nunca: estado del usuario y basura de ejecución
SKIP_DIRS = {"__pycache__", "custom", "chars", "speech", "node_modules", "_archive", ".pytest_cache"}
SKIP_FILES = {"hub_settings.json", "emotes_cache.json", "points.json", "subathon.json", "chat_history.json",
              "config.json", "kick.json", "youtube.json", "alert_sources.json", ".server.pid",
              "live2dcubismcore.min.js"}   # licencia de Live2D: lo baja cada uno desde la app
SKIP_EXT = {".pyc", ".log", ".zip", ".rar", ".exe", ".tmp", ".hprof", ".bak"}
# El config.json del Chaos Mod de RDR2 sí va: es parte del mod, no del usuario
ALLOW = {"assets/mods/rdr2/ChaosMod/config.json"}


def files_to_pack(src=SRC):
    """Rutas relativas (con /) de lo que va al .zip."""
    out = []
    for base, dirs, files in os.walk(src):
        rel_base = os.path.relpath(base, src).replace(os.sep, "/")
        rel_base = "" if rel_base == "." else rel_base + "/"
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS and not d.startswith("."))
        for f in sorted(files):
            rel = rel_base + f
            if rel not in ALLOW:
                server_module = BACKEND_JS.fullmatch(rel) and not BACKEND_JS_SKIP.fullmatch(rel)
                if not (rel.startswith(INCLUDE) or server_module):
                    continue
                if f in SKIP_FILES or f.startswith(".") or os.path.splitext(f)[1].lower() in SKIP_EXT:
                    continue
            out.append(rel)
    return out


INSTALAR = r"""@echo off
title Instalador de Streamer Hub
cd /d "%~dp0"
echo =======================================================
echo              INSTALADOR DE STREAMER HUB
echo =======================================================
echo.

set WINGET=
where winget >nul 2>nul && set WINGET=1
set REABRIR=

set PY=
where py >nul 2>nul && set PY=py
if not defined PY where python >nul 2>nul && set PY=python
if not defined PY (
  if defined WINGET (
    echo [ ] Falta Python: se instala ahora...
    winget install -e --id Python.Python.3.12 --accept-source-agreements --accept-package-agreements
    set REABRIR=1
  ) else (
    echo [X] Falta Python. Bajalo de https://www.python.org/downloads/
    echo     Al instalarlo, marca la casilla "Add python.exe to PATH".
    echo     Despues volve a abrir este instalador.
    goto fin
  )
)

where node >nul 2>nul
if errorlevel 1 (
  if defined WINGET (
    echo [ ] Falta Node.js: se instala ahora...
    winget install -e --id OpenJS.NodeJS.LTS --accept-source-agreements --accept-package-agreements
    set REABRIR=1
  ) else (
    echo [X] Falta Node.js. Bajalo de https://nodejs.org ^(version LTS^)
    echo     Despues volve a abrir este instalador.
    goto fin
  )
)

where ffmpeg >nul 2>nul
if errorlevel 1 (
  if defined WINGET (
    echo [ ] Falta ffmpeg ^(lo usa el Clipper^): se instala ahora...
    winget install -e --id Gyan.FFmpeg --accept-source-agreements --accept-package-agreements
  ) else (
    echo [!] Falta ffmpeg: sin el, el Clipper no corta ni exporta. El resto anda igual.
    echo     Se baja de https://www.gyan.dev/ffmpeg/builds/
  )
)

if defined REABRIR (
  echo.
  echo =======================================================
  echo  Se instalaron programas nuevos. CERRA esta ventana y
  echo  volve a abrir "1_Instalar.bat" para terminar.
  echo =======================================================
  goto fin
)

echo [1/2] Instalando lo que usa la app ^(Python^)...
%PY% -m pip install -r requirements.txt
if errorlevel 1 (
  echo [X] Fallo la instalacion de las dependencias de Python.
  goto fin
)

echo.
echo [2/2] Instalando lo que usa el servidor local ^(Node.js^)...
cd backend
call npm install --omit=dev --no-audit --no-fund
if errorlevel 1 (
  cd ..
  echo [X] Fallo la instalacion de las dependencias de Node.js.
  goto fin
)
cd ..

echo.
echo =======================================================
echo  Listo. Abri la app con "2_Abrir Streamer Hub.bat"
echo =======================================================
:fin
echo.
pause
"""

ABRIR = r"""@echo off
cd /d "%~dp0"
where pyw >nul 2>nul && (start "" pyw streamer_hub.pyw & exit /b)
where pythonw >nul 2>nul && (start "" pythonw streamer_hub.pyw & exit /b)
echo No se encontro Python. Corre primero "1_Instalar.bat".
pause
"""

LEEME = """STREAMER HUB - MultiChat de Uplifto
===================================

App de escritorio para streamers: junta el chat de Kick, TikTok, Twitch y
YouTube, y suma alertas, texto a voz, VideoShare, emotes de 7TV, "Ahora
suena", encuestas y metas, juegos del chat, un Control Deck para OBS y un
Clipper de mejores momentos. Solo para Windows 10/11.


COMO SE INSTALA
---------------
1. Descomprimi la carpeta "Streamer Hub" donde quieras (no la uses desde
   adentro del .zip).
2. Doble clic en "1_Instalar.bat". Hace falta internet. Si te falta
   Python, Node.js o ffmpeg, los instala solo (con winget, que ya viene
   en Windows 10 y 11) y te pide que abras el instalador una vez mas.
3. Doble clic en "2_Abrir Streamer Hub.bat".

Si tu Windows no tiene winget, el instalador te dice que bajar:
- Python 3.10 o mas nuevo   https://www.python.org/downloads/
  (marca la casilla "Add python.exe to PATH")
- Node.js (version LTS)     https://nodejs.org
- ffmpeg, solo para el Clipper (cortar y exportar clips).


PRIMEROS PASOS
--------------
La primera vez la app te pide tu usuario de Kick y te muestra el link del
chat para OBS. Despues:
1. En MultiChat > Panel cargas las otras plataformas (las que no uses,
   dejalas vacias) y tocas "Guardar y conectar".
2. En Inicio > Fuentes para OBS estan los links de todas las herramientas:
   se agregan en OBS como Fuente de navegador.
3. Para el Control Deck: en OBS, Herramientas > Ajustes del servidor
   WebSocket, activalo y copia el puerto y la contrasena en la app.

Cada herramienta tiene una pestana "Informacion" que explica como se usa.


SI ALGO NO ANDA
---------------
- Inicio > Requisitos muestra si falta algo instalado.
- Una plataforma no conecta: el motivo aparece debajo de su estado, en
  Inicio y en MultiChat > Panel. Kick reintenta solo; TikTok y YouTube
  solo conectan cuando el canal esta en vivo.
- Todo lo que pasa queda en logs\\streamer_hub.log (boton "Abrir registro"
  en MultiChat > Panel). Si pedis ayuda, manda ese archivo.
- La ventana no abre: volve a correr "1_Instalar.bat" y fijate si marca
  algun error.

Tus ajustes se guardan en esta misma carpeta (hub_settings.json y
backend/config.json). En Ajustes > Copia de seguridad podes exportarlos.

Version {version}.
"""

CONFIG = {"kickUsername": "", "tiktokUsername": "", "theme": "twd", "twitchUsername": "", "youtubeId": "",
          "mentionKeyword": ""}


def crlf(text):
    return text.replace("\r\n", "\n").replace("\n", "\r\n")


def build(out_dir):
    today = datetime.date.today()
    version = f"{today:%Y.%m.%d}"
    out = os.path.join(out_dir, f"Streamer Hub {today:%Y-%m-%d}.zip")
    n = 0
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for rel in files_to_pack():
            z.write(os.path.join(SRC, *rel.split("/")), f"{ROOT}/{rel}")
            n += 1
        z.writestr(f"{ROOT}/VERSION", version + "\n")
        z.writestr(f"{ROOT}/backend/config.json", json.dumps(CONFIG, indent=2))
        z.writestr(f"{ROOT}/1_Instalar.bat", crlf(INSTALAR).encode("ascii"))
        z.writestr(f"{ROOT}/2_Abrir Streamer Hub.bat", crlf(ABRIR).encode("ascii"))
        z.writestr(f"{ROOT}/LEEME.txt", crlf(LEEME.replace("{version}", version)).encode("utf-8-sig"))
    print(out, n + 5, "archivos", round(os.path.getsize(out) / 1024), "KB", "· versión", version)
    return out


if __name__ == "__main__":
    build(sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(SRC))
