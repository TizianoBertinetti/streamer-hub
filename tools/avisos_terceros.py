# Arma AVISOS-DE-TERCEROS.txt: lo que va enlazado o metido dentro de streamer_hub.exe, con sus licencias.
# Uso: python tools/avisos_terceros.py <salida>
# Los crates salen de `cargo metadata` (solo dependencias normales para Windows, sin las features apagadas)
# y los textos, de los archivos de licencia que trae cada uno. Si un crate no trae ninguno, va el texto estándar
# de su licencia (tools/licencias/) con los autores de su Cargo.toml; si tampoco hay, el script falla.
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PATTERNS = ("LICENSE*", "LICENCE*", "COPYING*", "NOTICE*", "UNLICENSE*", "license*")
# En este orden se elige cuando un crate ofrece varias licencias
STANDARD = ("MIT", "BSL-1.0", "MPL-2.0", "BSD-3-Clause")

# Lo que Vite mete en la ventana: (paquete de npm, archivos de licencia)
WINDOW = [
    ("svelte", ["LICENSE.md"]),
    ("@tauri-apps/api", ["LICENSE-MIT"]),
    ("@fontsource-variable/atkinson-hyperlegible-next", ["LICENSE"]),
]

# Lo que no es un crate: (nombre, licencia, origen, archivo de licencia dentro del repo)
OTHERS = [
    ("WebView2 SDK (WebView2LoaderStatic.lib, dentro de webview2-com-sys)", "BSD-3-Clause",
     "https://www.nuget.org/packages/Microsoft.Web.WebView2", "tools/licencias/WebView2.txt"),
    ("Socket.IO (cliente JavaScript 4.8.3)", "MIT", "https://github.com/socketio/socket.io",
     "crates/hub/assets/LICENSE-socket.io.txt"),
    ("PixiJS 6.5.10", "MIT", "https://github.com/pixijs/pixijs", "backend/public_aichar/vendor/LICENSE-pixi.txt"),
    ("pixi-live2d-display 0.4.0", "MIT", "https://github.com/guansss/pixi-live2d-display",
     "backend/public_aichar/vendor/LICENSE-pixi-live2d-display.txt"),
    ("Moveable 0.53.0", "MIT", "https://github.com/daybrush/moveable", "backend/public_canvas/vendor/LICENSE-moveable.txt"),
    ("ChaosMod.asi (fork de ChaosModRDR de clixff; la versión exacta está en su LEEME.md)", "GPL-3.0",
     "https://github.com/TizianoBertinetti/chaos-rdr2/tree/64c99c9489a1d8ef188b829578a64301e271cecc/mod/codigo", "backend/assets/mods/rdr2/LICENSE-ChaosMod.txt"),
    ("WebSocket++ (dentro de ChaosMod.asi)", "BSD-3-Clause y otras", "https://github.com/zaphoyd/websocketpp",
     "backend/assets/mods/rdr2/LICENSE-websocketpp.txt"),
    ("Asio (dentro de ChaosMod.asi)", "BSL-1.0", "https://github.com/chriskohlhoff/asio",
     "backend/assets/mods/rdr2/LICENSE-asio.txt"),
    ("RapidJSON (dentro de ChaosMod.asi)", "MIT", "https://github.com/Tencent/rapidjson",
     "backend/assets/mods/rdr2/LICENSE-rapidjson.txt"),
]

NOTES = """Streamer Hub: avisos de terceros
================================

El código de Streamer Hub es MIT (LICENSE.txt). streamer_hub.exe enlaza espeak-ng, que es GPL-3.0, así que el
ejecutable compilado se distribuye bajo GPL-3.0 (LICENSE-GPL-3.0.txt). El código fuente correspondiente a cada
versión es su tag en https://github.com/TizianoBertinetti/streamer-hub, con Cargo.lock fijando cada dependencia;
el de espeak-ng va además en el archivo «fuentes-espeak-ng» de la misma release.

La carpeta motor-voz, si vino en el instalador, trae ONNX Runtime (MIT, Microsoft), con sus avisos adentro, y
espeak-ng-data (GPL-3.0, de espeak-ng). Con ella van, junto al exe, las DLL redistribuibles de
Visual C++ (msvcp140 y vcruntime140, de Microsoft), que ONNX Runtime necesita.

Los logos de Kick, TikTok, Twitch y YouTube son marcas de sus dueños. Streamer Hub no está afiliado a ninguno.
"""


def metadata():
    out = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"], cwd=ROOT)
    return json.loads(out)


def linked(meta):
    """Los paquetes que llegan a la app por dependencias normales."""
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = next(i for i in meta["workspace_members"] if packages[i]["name"] == "app")
    seen, pending = set(), [start]
    while pending:
        node = pending.pop()
        if node in seen:
            continue
        seen.add(node)
        for dep in nodes[node]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                pending.append(dep["pkg"])
    own = set(meta["workspace_members"])
    return sorted((packages[i] for i in seen - own), key=lambda p: (p["name"], p["version"]))


def license_files(folder):
    """Los archivos de licencia del crate; si vino de un repo git sin ellos, los de la raíz del repo."""
    for base in [folder, *list(folder.parents)[:3]]:
        found = sorted({f for pattern in PATTERNS for f in base.glob(pattern) if f.is_file()})
        if found:
            return found
        # Más arriba solo tiene sentido dentro de un checkout de git
        if "checkouts" not in base.parts or base.parent.parent.name == "checkouts":
            break
    return []


def read(path):
    return path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()


def standard_text(crate):
    """Para un crate que no trae archivo de licencia."""
    declared = crate.get("license") or ""
    chosen = next((n for n in STANDARD if n in declared.replace("/", " ").split()), None)
    if not chosen or " AND " in declared:
        sys.exit(f'{crate["name"]} {crate["version"]}: sin texto de licencia ({declared or "sin declarar"}); agregalo')
    holders = ", ".join(crate.get("authors") or []) or f'los autores de {crate["name"]}'
    text = read(ROOT / "tools" / "licencias" / f"{chosen}.txt")
    if chosen in ("MIT", "BSD-3-Clause"):
        text = f"Copyright (c) {holders}\n\n{text}"
    return (f"El crate no trae archivo de licencia. Va el texto estándar de {chosen}; autores según su Cargo.toml: "
            f"{holders}.\n\n{text}")


def main(target):
    meta = metadata()
    crates = linked(meta)
    texts = {}  # texto -> quiénes lo usan
    listing = []
    for crate in crates:
        name = f'{crate["name"]} {crate["version"]}'
        folder = pathlib.Path(crate["manifest_path"]).parent
        authors = ", ".join(crate.get("authors") or [])
        origin = crate.get("repository") or f'https://crates.io/crates/{crate["name"]}'
        listing.append(f'- {name}: {crate.get("license") or "ver archivo"}. {origin}' + (f" ({authors})" if authors else ""))
        for text in [read(path) for path in license_files(folder)] or [standard_text(crate)]:
            texts.setdefault(text, []).append(name)
    for name, license_name, origin, file in OTHERS:
        listing.append(f"- {name}: {license_name}. {origin}")
        texts.setdefault(read(ROOT / file), []).append(name)

    for package, files in WINDOW:
        folder = ROOT / "node_modules" / package
        info = json.loads(read(folder / "package.json"))
        name = f'{package} {info["version"]}'
        listing.append(f'- {name} (en la ventana): {info["license"]}. https://www.npmjs.com/package/{package}')
        for file in files:
            texts.setdefault(read(folder / file), []).append(name)

    # ucd-tools va dentro de espeak-ng con su propia licencia
    espeak = next(p for p in crates if p["name"] == "espeak-rs-sys")
    ucd = pathlib.Path(espeak["manifest_path"]).parent / "espeak-ng" / "src" / "ucd-tools"
    for file in ("COPYING", "COPYING.UCD"):
        texts.setdefault(read(ucd / file), []).append(f"ucd-tools (dentro de espeak-ng), {file}")
    listing.append("- espeak-ng: GPL-3.0. https://github.com/espeak-ng/espeak-ng (copia incluida en el crate espeak-rs-sys)")

    out = [NOTES, "Componentes\n-----------\n", "\n".join(listing), "\nTextos de licencia\n------------------"]
    for text, users in texts.items():
        out.append(f"\n=== {', '.join(users)} ===\n\n{text}")
    pathlib.Path(target).write_text("\n".join(out) + "\n", encoding="utf-8", newline="\r\n")
    print(f"{target}: {len(crates)} crates, {len(texts)} textos de licencia")


if __name__ == "__main__":
    main(sys.argv[1])
