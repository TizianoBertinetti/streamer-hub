# Detalles técnicos

## Dónde se guardan los ajustes

En `%APPDATA%\Streamer Hub\rust` (`hub_settings.json` y `config.json`). Cada guardado deja una copia `.bak`; si un
archivo se daña, la app vuelve a esa copia y conserva el dañado como `.danado`. Los puertos nuevos se aplican al
abrir la app de nuevo.

## Texto a voz

La voz que cada usuario elige con `!voz` queda guardada.

| Voces | Cómo se generan | Qué necesitan |
| --- | --- | --- |
| Windows (SAPI) | directo desde Rust | nada; las de 32 bits (Loquendo) no cargan en un proceso de 64 bits |
| Neuronales (Piper) | directo desde Rust, con `espeak-ng` y ONNX Runtime | la voz bajada en `%APPDATA%\Streamer Hub\voces` y los archivos de `motor-voz` |
| En línea (Microsoft) | el comando de `edge-tts` | `edge-tts` e internet; el texto de cada mensaje viaja a Microsoft |

Las neuronales y en línea son opcionales: sin lo que necesitan la app anda con las voces de Windows y lo avisa en el
registro. `edge-tts` se usa como paquete aparte a propósito: Microsoft cambia seguido la firma que pide, y ese
paquete la mantiene al día.

### Motor de las voces neuronales

Busca estos archivos al lado del `.exe` o en `%APPDATA%\Streamer Hub\motor-voz` (27 MB):

- `onnxruntime.dll` y `onnxruntime_providers_shared.dll`: se cargan recién al usar una voz neuronal.
- `espeak-ng-data/`: sale de compilar el proyecto, en `target/*/build/espeak-rs-sys/*/out/share`.

El instalador todavía no los copia. Compilar necesita CMake y Visual Studio Build Tools (el generador está en
`.cargo/config.toml`). `espeak-ng` es GPL-3 y queda enlazado dentro del `.exe` (ver la licencia en el README).

## Reconocimiento de voz

El micrófono de los Personajes IA y los subtítulos del Clipper usan [whisper.cpp](https://github.com/ggml-org/whisper.cpp)
(MIT). No viene en el exe: desde Personajes IA → IA y chat se baja la versión oficial (`whisper-cli.exe` y sus DLL,
unos 12 MB) y el modelo comprimido (small, 190 MB) a la carpeta que elija el usuario (por defecto
`%APPDATA%\Streamer Hub\whisper`); la carpeta queda anotada en `whisper.json`. Si no está, usa `faster-whisper` de
Python cuando ya estaba instalado.

## TikTok y Euler Stream

TikTok depende de **Euler Stream** (`api.eulerstream.com`), el servidor de firmas que usaba tiktok-live-connector:
se le pasa el `roomId` y el user agent, y devuelve la conexión firmada al WebSocket de TikTok. Sin cuenta tiene un
límite de conexiones; si se satura, el Hub lo dice y reintenta. El `roomId` sale de `tiktok.com/api-live/user/room`
(la página del directo suele pedir un desafío anti-bots).

## Qué trae el exe

`streamer_hub.exe` anda solo. Trae adentro lo que está en `backend/` (unos 1,7 MB): `tools.json`, los overlays
(`public_*`), los efectos, el mod de RDR2 del Chaos Mod (`assets/`) y la política de datos. La primera vez (y con
cada versión nueva) lo extrae a `%APPDATA%\Streamer Hub\rust\backend`. No lleva los personajes, sus audios ni las
imágenes propias de las alertas (son datos de cada usuario), ni el motor de Live2D, que se baja desde Personajes IA.
`HUB_EMBED_BACKEND` compila con otra carpeta.

Tampoco trae el motor de las voces neuronales, `edge-tts` ni el reconocimiento de voz.

## Chaos Mod

- **RDR2:** `backend/assets/mods/rdr2/` es un fork de [ChaosModRDR](https://github.com/clixff/ChaosModRDR) que
  conserva su licencia GPL-3.0. Su código fuente está en
  [TizianoBertinetti/ChaosModRDR](https://github.com/TizianoBertinetti/ChaosModRDR) (rama `streamer-hub`).
- **GTA San Andreas:** el Hub usa, sin cambios, el
  [Trilogy Chaos Mod](https://github.com/gta-chaos-mod/Trilogy-ASI-Script) (`TrilogyChaosMod.SA.asi`): no viene en
  el exe, cada uno lo instala aparte, y el Hub se conecta a su WebSocket.

## Variables para probar

```powershell
$env:HUB_BACKEND = "C:\ruta\a\otro\backend"   # opcional: si no, la que trae adentro
$env:HUB_KICK = "canal"                       # opcional: si no, kickUsername de config.json
$env:HUB_TWITCH = "canal"                     # opcional: si no, twitchUsername de config.json
$env:HUB_YOUTUBE = "@canal"                   # opcional: si no, youtubeId de config.json
$env:HUB_TIKTOK = "usuario"                   # opcional: si no, tiktokUsername de config.json
$env:HUB_PORT_OFFSET = "100"                  # opcional: corre los puertos (3100–3110)
cargo run --release -p app
```

Servidor sin ventana: `cargo run -p hub --example serve -- <carpeta backend> <kick> <corrimiento> <twitch> <youtube> <tiktok>`
(`-` deja una plataforma sin conectar). `HUB_TEST_ALERT=1` manda una alerta de prueba cada 8 s.
