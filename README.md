# Streamer Hub de Uplifto, en Rust

Reescritura del Streamer Hub (PySide6 + Node, ~1 GB instalado) como un solo ejecutable nativo.
La interfaz usa [CreamUI](https://github.com/sammwyy/creamui) (fijado al commit probado en Windows).

## Estado

| Parte | Estado |
|---|---|
| Servidor de overlays (11 puertos de `tools.json`, Socket.IO, `/shared`) | hecho; reemplaza a `server.js` |
| Protección Host/Origin (port de `origin.js`, con sus tests) | hecho |
| Kick por Pusher: chat, canjes y alertas (subs, regalos, raids, follows, KICKs) | hecho (`kick_events.js` portado con sus tests) |
| Twitch por IRC anónimo: chat, insignias, emotes, subs, regalos masivos, bits, raids | hecho (`gift_bombs.js` portado con sus tests) |
| Alertas: `stream_event`, `chat_alert`, `/api/alerts-config` (lee `hub_settings.json`) | hecho (`alerts.js` portado con sus tests) |
| Ventana: índice, Inicio, Chat en vivo con avisos de alertas, Registro | hecho |
| YouTube sin API key: chat, emojis propios, insignias, Super Chats, Super Stickers, miembros nuevos | hecho (`parseMoney` portado; ver abajo) |
| TikTok por Euler Stream: chat, insignias, regalos (con combos), follows, suscripciones | hecho (protobuf con `prost`; ver abajo) |
| Texto a voz con las voces de Windows (SAPI): comandos, `!voz`, permisos, cooldown, filtros, cola, canjes y alertas | hecho (`tts.py` portado con sus tests; ver abajo) |
| Interfaz con el diseño de la app en Python: índice, barra de estado, Inicio, Chat, Texto a voz y Ajustes | hecho, en tema claro y oscuro |
| Texto a voz editable: voces, comando, volumen y velocidad, diccionario, reglas y plantillas de alertas | hecho |
| Filtros del chat (comandos, usuarios, palabras, minutos de historial), insignias y menciones | hecho |
| Cuentas de cada plataforma en Chat → Panel (reconecta sin reiniciar), puertos y links para OBS en Ajustes | hecho |
| Ajustes: tema, tamaño del texto, inicio con Windows, bandeja, copia de seguridad (mismo formato que la app en Python) y foto del perfil de Kick | hecho |
| Guardado propio en `%APPDATA%\Streamer Hub\rust` | hecho (ver abajo) |
| Alertas: ajustes del overlay, alertas de prueba, actividad, personalización por tipo de evento, sonidos e imágenes propios | hecho |
| Streamlabs y StreamElements | hecho |
| Relay oficial de Kick | hecho: el relay está en [`relay/`](relay/) (Cloudflare Workers + panel en Next.js) y publicado |
| Resumen, Extensible, Ahora suena, Votaciones y metas, Puntos, Casino, Sorteos, Emotes, VideoShare, Canciones y Kick Plays, con portadas y emotes en la ventana | hecho |
| Chaos Mod (GTA San Andreas y RDR2) | hecho |
| Control Deck: botonera, hotkeys globales, OBS y reglas por evento | hecho |
| Personajes IA: Gemini, OpenAI, voces, PNG, Live2D, micrófono y salida de audio propia | hecho; el micrófono necesita el reconocimiento de voz (aparte) |
| Clipper: canales de Kick, Mi stream, biblioteca, exportar, picos de voz, VODs, editor con reproductor, recorte y zonas arrastrando, atajos, gráficos, subtítulos y subida a YouTube | hecho |
| Voces en línea y neuronales desde la ventana | hecho; las de Streamlabs no se portaron |
| Chat: insignias, menciones, escribir y moderar, ventana flotante | hecho |
| Registro en archivo (`logs/streamer_hub.log`), asistente de primeros pasos y ayuda de las 13 herramientas | hecho |
| Vista previa de overlays y Reproductor de VideoShare, con WebView2 | hecho; WebView2 viene con Windows 11 |
| Temas de overlays: galería, color, letra, CSS propio, tema por overlay, exportar e importar, con cambios en vivo | hecho |
| Comandos propios del chat (respuestas con variables, permisos, esperas, contador) y mensajes automáticos, por la cuenta de Kick | hecho |
| Clipper: clips de videos propios (gritos); editor con zoom, velocidad, textos en momentos, subtítulos con color/letra/palabras por línea, música con ducking, onda de audio, deshacer, atajos y plantillas; quitar silencios, chat del momento quemado y recorte que sigue la cara | hecho |
| Clipper: ánimo del chat (risas, hype, piden clip), chat escribiendo lo mismo, clips de la gente en los VODs y filtro por motivo | hecho |

Todo esto pasa los tests, pero falta probarlo en uso real: con OBS, los juegos, Kick en vivo, las claves de IA, las cuentas de Kick, YouTube, Streamlabs y StreamElements, y el micrófono.

Los overlays (`backend/public_*`, copiados tal cual de la versión en Python) se sirven **sin cambios**: el MultiChat original
muestra el chat que manda este servidor.

## Errores del original que se corrigieron al portar

- **YouTube:** `youtube-chat` marca `isMembership` en cualquier mensaje de un miembro, y server.js
  lanzaba con eso la alerta «¡Se hizo miembro!» **con cada mensaje de un miembro**. Ahora sale solo
  cuando alguien se hace miembro. La insignia de miembro, que server.js buscaba en un campo que no
  existía (`isSponsor`), ahora se ve.
- **TikTok:** server.js leía campos de la versión 1 de tiktok-live-connector (`giftName`,
  `giftPictureUrl`, `profilePictureUrl`) que en la 2.x ya no existen: las alertas de regalos decían
  «¡Envió 1x undefined!» y salían sin imagen. Ahora dicen el regalo («¡Envió 1x Doughnut!») con su
  imagen. Además, los comentarios recientes que llegan al conectar ya no se repiten.

## TikTok y Euler Stream

Como la app en Python, TikTok depende de **Euler Stream** (`api.eulerstream.com`), el servidor de
firmas que usaba tiktok-live-connector: se le pasa el `roomId` y el user agent, y devuelve la conexión
firmada al WebSocket de TikTok. Sin cuenta tiene un límite de conexiones; si se satura, el Hub lo
dice y reintenta. El `roomId` sale de `tiktok.com/api-live/user/room` (la página del directo suele
pedir un desafío anti-bots).

## Dónde se guardan los ajustes

En `%APPDATA%\Streamer Hub\rust` (`hub_settings.json` y `config.json`). La primera vez se copian los de
la app en Python y después cada versión usa los suyos: esta nunca modifica la carpeta `streamer_hub/`.
Cada guardado deja una copia `.bak`; si un archivo se daña, la app vuelve a esa copia y conserva el
dañado como `.danado`. Los puertos nuevos se aplican al abrir la app de nuevo.

## Texto a voz

La voz que cada usuario elige con `!voz` queda guardada.

| Voces | Cómo se generan | Qué necesitan |
| --- | --- | --- |
| Windows (SAPI) | directo desde Rust | nada; las de 32 bits (Loquendo) no cargan en un proceso de 64 bits |
| Neuronales (Piper) | directo desde Rust, con `espeak-ng` y ONNX Runtime | la voz bajada en `%APPDATA%\Streamer Hub\voces` y los archivos de `motor-voz` |
| En línea (Microsoft) | el comando de `edge-tts` | `edge-tts` e internet; el texto de cada mensaje viaja a Microsoft |

El reconocimiento de voz (micrófono de los Personajes IA y subtítulos del Clipper) usa
[whisper.cpp](https://github.com/ggml-org/whisper.cpp) (MIT). No viene en el exe: desde Personajes IA → IA y
chat se baja la versión oficial (`whisper-cli.exe` y sus DLL, unos 12 MB) y el modelo comprimido (small, 190 MB)
a la carpeta que elija el usuario (por defecto `%APPDATA%\Streamer Hub\whisper`); la carpeta queda anotada en
`whisper.json`. Si no está, usa `faster-whisper` de Python cuando ya estaba instalado.

Las neuronales y en línea son opcionales: sin lo que necesitan la app anda con las voces de Windows y
lo avisa en el registro. `edge-tts` se usa como paquete aparte a propósito: Microsoft cambia seguido
la firma que pide, y ese paquete la mantiene al día. Las voces de Streamlabs no se portaron (usan un
servicio que Streamlabs no ofrece al público y venían apagadas).

### Motor de las voces neuronales

No usa Python. Busca estos archivos al lado del `.exe` o en `%APPDATA%\Streamer Hub\motor-voz` (27 MB):

- `onnxruntime.dll` y `onnxruntime_providers_shared.dll`: se cargan recién al usar una voz neuronal.
- `espeak-ng-data/`: sale de compilar el proyecto, en `target/*/build/espeak-rs-sys/*/out/share`.

El instalador todavía no los copia. Compilar necesita CMake y Visual Studio Build Tools (el generador
está en `.cargo/config.toml`).

`espeak-ng` es GPL-3 y queda enlazado dentro del `.exe`, así que el ejecutable compilado se distribuye
bajo GPL-3 (ver [Licencia](#licencia)).

Contra Piper en Python, con la misma voz y frase: mismos fonemas en 19 de 20 frases en español, misma
duración (3,91 s contra 3,92 s) y tiempo de generación parecido (0,9 s contra 1,1 s). En inglés y
portugués hay diferencias de pronunciación, porque esta versión de `espeak-ng` es más vieja.

## Medido (Windows, release)

- `streamer_hub.exe`: 14,9 MB con Texto a voz y la interfaz completa (la prueba solo con la interfaz: 3,5 MB).
- Con una voz neuronal cargada: ~255 MB de RAM (~57 MB sin cargar ninguna).
- Con el chat en vivo de un canal grande y los 11 servidores: ~46 MB de RAM, ~3 % de un núcleo.
- Con las 4 plataformas a la vez (Kick ~25 mensajes/s + Twitch + YouTube + TikTok): ~53 MB de RAM,
  ~13 % de un núcleo.

## Compartir el exe

`streamer_hub.exe` anda solo y no usa la versión en Python. Trae adentro lo que está en `backend/` de este
repo (unos 1,7 MB): `tools.json`, los overlays (`public_*`), los efectos y el mod de RDR2 del Chaos Mod
(`assets/`) y la política de datos. La primera vez (y con cada versión nueva) lo extrae a
`%APPDATA%\Streamer Hub\rust\backend`. No lleva los personajes, sus audios ni las imágenes propias de las
alertas (son datos de cada usuario), ni el motor de Live2D, que se baja desde Personajes IA. Se compila
solo con este repo; `HUB_EMBED_BACKEND` usa otra carpeta.

El mod de RDR2 (`backend/assets/mods/rdr2/`) es un fork de [ChaosModRDR](https://github.com/clixff/ChaosModRDR)
y conserva su licencia GPL-3.0. Su código fuente está en
[TizianoBertinetti/ChaosModRDR](https://github.com/TizianoBertinetti/ChaosModRDR) (rama `streamer-hub`).

Para GTA San Andreas el Hub usa, sin cambios, el
[Trilogy Chaos Mod](https://github.com/gta-chaos-mod/Trilogy-ASI-Script) (`TrilogyChaosMod.SA.asi`): no viene
en el exe, cada uno lo instala aparte, y el Hub se conecta a su WebSocket en lugar de la KickChaosGUI.

Lo que el exe no trae: el motor de las voces neuronales, `edge-tts` y el reconocimiento de voz (ver abajo).

## Probar

Con `HUB_BACKEND` usa otra carpeta `backend` (por ejemplo, la de la app en Python, sin escribirla). Sin
esa variable usa lo que trae adentro:

```powershell
$env:HUB_BACKEND = "..\streamer_hub\backend"   # opcional: si no, la que trae adentro
$env:HUB_KICK = "westcol"                      # opcional: si no, kickUsername de config.json
$env:HUB_TWITCH = "summit1g"                   # opcional: si no, twitchUsername de config.json
$env:HUB_YOUTUBE = "@LofiGirl"                 # opcional: si no, youtubeId de config.json
$env:HUB_TIKTOK = "usuario"                    # opcional: si no, tiktokUsername de config.json
$env:HUB_PORT_OFFSET = "100"                   # opcional: puertos 3100–3110, para convivir con la app en Python
cargo run --release -p app
```

Servidor sin ventana: `cargo run -p hub --example serve -- ..\streamer_hub\backend westcol 100 summit1g`
(carpeta backend, canal de Kick, corrimiento de puertos, canal de Twitch, canal de YouTube, usuario de
TikTok; `-` deja una plataforma sin conectar). `HUB_TEST_ALERT=1` manda una alerta de prueba cada 8 s.

Tests: `cargo test --workspace`.

## Estructura

- `crates/hub`: núcleo sin interfaz. `config` (tools.json/config.json), `origin`, `events`
  (los mismos nombres de campo que los overlays), `bus` (overlays + app), `server` (axum +
  socketioxide), `alerts`, `kick` + `kick_events`, `twitch`, `youtube`, `tiktok` + `tiktok_proto`, `tts` (reglas) + `tts_sapi` (voces de Windows) + `tts_piper` (neuronales) + `tts_external` (catálogo y voces en línea) + `tts_service`.
- `relay/`: el relay de la API oficial de Kick (TypeScript, Cloudflare Workers y Durable Objects) y su
  panel web en Next.js, con historial de streams y resúmenes con IA. Tiene su propio [README](relay/README.md) y [cómo se construyó](relay/docs/como-se-construyo.md), con especificaciones primero y un agente de IA.
- `tools/generar_alerta.py`: genera `backend/public_alerts/sounds/alert.wav`, el sonido de alerta por defecto.
- `crates/app`: la ventana. `theme` (paleta de uplifto_ui), `kit` (panel, encabezado, sello,
  estado), `tools` (índice 00–18), `main`.

## Reglas que salieron de la prueba de CreamUI

- Las señales de CreamUI son de un solo hilo: la red corre en tokio y le pasa los datos a la
  ventana con `AppHandle::spawn_stream`.
- CreamUI reconstruye la ventana en cada cambio: los eventos de red van **en lotes cada 100 ms**
  (sin lotes, 200 mensajes/s usaban el 91 % de un núcleo; con lotes, el 14 %).
- La bandeja del sistema de CreamUI no existe en Windows: `win.rs` crea su propio ícono con la API de
  Windows y saca la ventana de la barra de tareas al minimizarla.

## Plataformas sin API oficial

Kick (chat por Pusher, cuando no se usa el relay), YouTube (sin API key) y TikTok (por Euler Stream) se leen
igual que en sus páginas web, no por una API oficial. Pueden dejar de andar si la plataforma cambia algo, y
sus términos de uso pueden no permitirlo: cada uno lo usa bajo su responsabilidad. Para Kick, el camino
oficial es el relay de `relay/`.

## Licencia

El código de este repositorio es [MIT](LICENSE), con dos excepciones:

- El mod de RDR2 (`backend/assets/mods/rdr2/`) es GPL-3.0; ver su [LEEME](backend/assets/mods/rdr2/LEEME.md).
- `streamer_hub.exe` enlaza `espeak-ng` (GPL-3.0), así que el ejecutable compilado se distribuye bajo
  GPL-3.0. Su código fuente es este repositorio.
