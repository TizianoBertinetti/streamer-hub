# Streamer Hub

[![CI](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

App de escritorio para Windows que junta en un solo programa lo que un streamer suele tener en varios: el chat de Kick, Twitch, YouTube y TikTok, las alertas, el texto a voz, los clips y la botonera. Es un ejecutable nativo en Rust; la versión anterior, en Python y Node, ocupaba casi 1 GB instalada.

Los overlays (chat, alertas, metas, encuestas, Lienzo y más) los sirve la propia app en tu PC, y se agregan a OBS como fuentes de navegador.

> **Es una beta (0.1.0).** Lo único usado en un directo real hasta ahora es leer el chat. El resto pasa los tests pero no se probó en vivo, y la app lo marca como «Experimental».

![Pantalla de inicio de Streamer Hub](docs/capturas/app.png)

## Qué hace

| Módulo | Qué hace |
|---|---|
| Chat unificado | Kick, Twitch, YouTube y TikTok juntos, con insignias, emotes, menciones, filtros, escribir y moderar desde la app, y una ventana flotante. |
| Alertas y overlays para OBS | Follows, subs, regalos, raids, bits, Super Chats y KICKs, con sonidos e imágenes propios, 12 overlays servidos por la app (chat, alertas, metas, encuestas…) y temas editables en vivo. |
| Lienzo | Chat, alertas, textos e imágenes en una sola fuente de OBS, ubicados arrastrándolos en la app. |
| Texto a voz | Voces de Windows, neuronales (Piper) y en línea, con `!voz`, permisos, filtros, diccionario, cola y plantillas para las alertas. |
| Clipper | Detecta los mejores momentos por picos de chat y de voz, los edita en 9:16 con subtítulos (Whisper), música, textos y recorte que sigue la cara, y los sube a YouTube. |
| Personajes IA | Responden al chat con Gemini u OpenAI, con voz, avatar PNG o Live2D, moderación y límites de uso. |
| Comunidad | Puntos, casino, sorteos, votaciones y metas, comandos propios, mensajes automáticos, VideoShare, pedidos de canciones y Kick Plays. |
| Control Deck | Botonera y atajos globales para OBS, con reglas que reaccionan a los eventos del stream. |
| Chaos Mod | El chat vota efectos en GTA San Andreas y Red Dead Redemption 2. |
| Streamlabs y StreamElements | Sus donaciones entran como alertas. |

## Descargar e instalar

Las descargas están en [Releases](https://github.com/TizianoBertinetti/streamer-hub/releases/latest). Si todavía no hay ninguna publicada, no hay nada para bajar: hay que [compilarlo](#compilar-y-probar).

1. Bajá `StreamerHub-<versión>-instalador.exe` (o `-portable.zip` si preferís no instalar).
2. Opcional, para verificar la descarga: en PowerShell, `Get-FileHash .\StreamerHub-<versión>-instalador.exe` y compará con `SHA256SUMS.txt` de la misma release.
3. Ejecutalo. **Todavía no está firmado**, así que SmartScreen puede mostrar «Windows protegió su PC»: «Más información» → «Ejecutar de todas formas». Algún antivirus puede desconfiar, porque la app registra atajos globales, puede apretar teclas (Kick Plays) y trae un mod `.asi` para RDR2. Hacelo solo si lo bajaste de la página de arriba.
4. Se instala para tu usuario, sin permisos de administrador, en `%LOCALAPPDATA%\Programs\Streamer Hub`.

El zip portable se descomprime en cualquier carpeta y se abre `streamer_hub.exe`; los ajustes quedan igual en `%APPDATA%\Streamer Hub`.

Para actualizar, bajá la versión nueva e instalala encima (cerrá antes la app). Cuando hay una, la app lo avisa abajo; se apaga en Ajustes → Versión.

### Requisitos

- Windows 10 u 11 de 64 bits.
- [OBS Studio](https://obsproject.com/) para mostrar los overlays.
- WebView2 (Lienzo y vistas previas): suele venir con Windows.
- No hace falta instalar Visual C++: la app lo lleva adentro, y el paquete suma las DLL que usan las voces neuronales.

Algunas herramientas piden algo más. La app no instala nada sola: en **Inicio → Requisitos** dice qué falta.

| Para | Hace falta | Cómo se consigue |
|---|---|---|
| Clipper | ffmpeg | `winget install Gyan.FFmpeg` |
| Voces en línea | Python y `edge-tts` | [python.org](https://www.python.org/) y `py -m pip install edge-tts` |
| Voces neuronales | carpeta `motor-voz` y una voz | el motor viene con el instalador; las voces se bajan desde Texto a voz |
| Micrófono de los Personajes IA y subtítulos | whisper.cpp y un modelo | se bajan desde la app, cuando lo pedís |
| Personajes IA | una clave de Gemini u OpenAI | la tuya |
| Chaos Mod de GTA San Andreas | [Trilogy Chaos Mod](https://github.com/gta-chaos-mod/Trilogy-ASI-Script) | se instala aparte en el juego |
| Chaos Mod de Red Dead Redemption 2 | [Script Hook RDR2](http://www.dev-c.com/rdr2/scripthookrdr2/), que trae el cargador de ASI (`dinput8.dll`) | se copian a mano a la carpeta del juego; el mod lo instala la app. Solo modo historia |
| Clipper → subir a YouTube | un ID de cliente OAuth tuyo | se crea en un proyecto de [Google Cloud](https://console.cloud.google.com/) y se carga en la app |

### Desinstalar

Cerrá la app (clic derecho en el ícono de la bandeja → Salir) y desinstalala desde Configuración → Aplicaciones de Windows. En la versión portable, borrá la carpeta.

Quedan y hay que borrar a mano si querés sacar todo: `%APPDATA%\Streamer Hub` (ajustes, claves cifradas, puntos, voces y whisper.cpp) y lo que hayas copiado a la carpeta de un juego (`ChaosMod.asi` y la carpeta `ChaosMod`). Los clips quedan en la carpeta que elegiste. Antes de borrar, desconectá la cuenta de Kick para que el relay borre lo de tu canal.

### Si venís de la versión en Python

La app instalada no encuentra sola los datos de aquella versión. En la app vieja exportá la copia de seguridad y en esta usá Ajustes → Copia de seguridad → Importar. Entran los ajustes (sin claves), los usuarios, y los sonidos y personajes; los puntos y los emotes no.

## Primer uso

La primera vez, una visita guiada te señala en la ventana qué tocar y avanza sola a medida que lo hacés. Se puede saltar y repetir desde Ajustes → Versión.

1. En Chat → Panel, cargá tu usuario de Kick, TikTok, Twitch o YouTube.
2. En OBS: Herramientas → Ajustes del servidor WebSocket → habilitarlo, y copiá la contraseña en Control Deck → OBS (sirve para el Control Deck, las reglas y el Clipper; se puede saltear).
3. Agregá cada link que muestra la app como Fuente → Navegador (1920×1080). Todos están en Ajustes → Puertos y fuentes para OBS.
4. Mandá una alerta de prueba: tiene que verse en la escena.
5. Cada herramienta tiene un botón «Ayuda» arriba a la derecha.

Los overlays usan los puertos 3000 a 3011 de tu PC. Si otro programa ocupa uno, los demás andan igual: Inicio dice cuál es, y se cambia en Ajustes (se aplica al reiniciar la app).

## Cómo funciona por dentro

El repositorio tiene tres piezas: el núcleo sin interfaz (`crates/hub`), la ventana (`crates/app`, en [CreamUI](https://github.com/sammwyy/creamui)) y los overlays en HTML (`backend/`), que van dentro del `.exe` y se extraen a `%APPDATA%\Streamer Hub\rust\backend`. Aparte está el relay de Kick (`relay/`), que corre en Cloudflare.

```mermaid
flowchart LR
    PL["Twitch, YouTube, TikTok"]
    KP["Kick: chat público (Pusher)"]
    KA["Kick: API oficial"]

    subgraph CF["Cloudflare (relay/)"]
        W["Worker"]
        DO["Durable Object por canal"]
        W --> DO
    end

    subgraph EXE["streamer_hub.exe"]
        CON["Conectores (crates/hub)"]
        BUS["Bus de eventos"]
        SRV["axum + Socket.IO, un puerto por herramienta"]
        TTS["Texto a voz"]
        UI["Ventana (crates/app)"]
        CON --> BUS
        BUS --> SRV
        BUS --> TTS
        BUS -->|"lotes cada 100 ms"| UI
    end

    PL --> CON
    KP --> CON
    KA -->|"webhook firmado"| W
    DO -->|"WebSocket"| CON
    SRV --> OBS["Fuentes de navegador en OBS"]
    CON <-->|"obs-websocket"| OBSW["OBS Studio"]
    CON <-->|"WebSocket local"| MOD["Mods de GTA SA y RDR2"]
```

Todo pasa por el bus: los conectores de cada plataforma publican mensajes y alertas, y el bus los reparte a los overlays (Socket.IO), a la voz y a la ventana. Las herramientas tienen un motor en `crates/hub` que no toca red ni procesos y una página en `crates/app`, así que sus reglas se prueban sin conectarse a nada.

Decisiones técnicas, con lo que costaron:

- **Un ejecutable nativo en Rust en vez de PySide6 y Node.** Baja el peso y el consumo: el `.exe` pesa unos 33 MB, y con el chat de un canal grande y los 11 servidores de entonces medimos ~46 MB de RAM y ~3 % de un núcleo (noviembre de 2026, con una versión anterior). Costo: hubo que reescribir las herramientas y portar sus tests.
- **Lotes de 100 ms hacia la ventana, en vez de un aviso por evento.** En una prueba con 200 mensajes por segundo, la ventana pasó de 91 % a 14 % de un núcleo. Costo: hasta 100 ms de demora en pantalla.
- **Colas con tope (4.096 eventos).** Si algo se atrasa, se pierden eventos y queda en el registro, en vez de frenar la lectura del chat o crecer sin límite.
- **Kick por un relay en Cloudflare.** Kick entrega sus eventos oficiales solo por webhook a una URL pública y pide una clave secreta, y ninguna de las dos cosas puede ir dentro de un `.exe`. Costo: todos dependen de una cuenta y una app de Kick del autor; por eso la app también lee el chat público sin cuenta. Con la cuenta conectada, el canal propio llega por el relay; si en Chat → Panel se escribe el canal de otra persona, se lee por el chat público y los comandos, los puntos y la moderación quedan en pausa para Kick.
- **El Lienzo se guarda por el canal interno de WebView2, no por HTTP.** Una página cualquiera abierta en la PC no puede mandar una escena. Costo: el editor solo guarda dentro de la app.

El servidor local escucha solo en `127.0.0.1`, comprueba `Host` y `Origin` contra los puertos propios y no acepta escrituras por HTTP.

## Compilar y probar

Necesita Windows 10/11, [Rust](https://rustup.rs) estable, CMake y Visual Studio Build Tools (para el motor de voces).

```powershell
cargo run --release -p app      # la app
cargo test --workspace          # tests
cargo clippy --workspace --all-targets -- -D warnings
./tools/release.ps1 -OrtDir <ONNX Runtime>   # paquete en dist\ (necesita Python e Inno Setup 6)
```

Un tag `vX.Y.Z` corre [release.yml](.github/workflows/release.yml), que deja la release en borrador. Los cambios de cada versión están en [CHANGELOG.md](CHANGELOG.md). El relay, con Node 20 o más nuevo, se arma desde `relay/` (ver su [README](relay/README.md)).

Para probar con otros canales o carpetas, antes de abrir la app:

| Variable | Para qué |
|---|---|
| `HUB_KICK`, `HUB_TWITCH`, `HUB_YOUTUBE`, `HUB_TIKTOK` | Canal a leer en cada plataforma |
| `HUB_BACKEND` | Otra carpeta `backend/` en lugar de la que va dentro del `.exe` |
| `HUB_PORT_OFFSET` | Corre todos los puertos (3100–3111 con 100) |
| `HUB_DATA_DIR` | Otra carpeta de datos, para no tocar los reales |

Servidor sin ventana: `cargo run -p hub --example serve -- <carpeta backend> <kick> <corrimiento> <twitch> <youtube> <tiktok>` (`-` deja una plataforma sin conectar).

## Limitaciones

- Solo Windows.
- Sin firma de código todavía.
- Sin probar en vivo: alertas en OBS, texto a voz, Clipper, Personajes IA, juegos, puntos y el resto de lo marcado «Experimental». El instalador sí se probó en un Windows 11 limpio: instala, abre y desinstala.
- El relay de Kick depende de un servidor y una app de Kick del autor: puede caerse o tener límites. Si se cae con la sesión iniciada, la app lee el chat público después de tres intentos y vuelve sola al relay; mientras tanto no llegan follows, subs ni canjes.
- Kick (chat por Pusher, cuando no se usa el relay), YouTube (sin API key) y TikTok (por [Euler Stream](https://www.eulerstream.com/), que sin cuenta tiene un límite de conexiones) se leen igual que en sus páginas web, no por una API oficial. Pueden dejar de andar si la plataforma cambia algo, y sus términos de uso pueden no permitirlo: cada uno lo usa bajo su responsabilidad.
- El historial del chat guarda como máximo 200 mensajes, aunque se elijan más minutos.
- Las voces SAPI de 32 bits (Loquendo) no cargan.

## Datos y privacidad

Los ajustes y datos quedan en tu PC, en `%APPDATA%\Streamer Hub\rust`. Cada guardado deja una copia `.bak`; si un archivo se daña, la app vuelve a esa copia y conserva el dañado como `.danado`. Las claves y tokens se cifran con DPAPI, atados a tu usuario de Windows.

Si conectás la cuenta de Kick con el relay, tus eventos pasan por un servidor del autor en Cloudflare; algunas herramientas mandan parte del chat a terceros (Gemini u OpenAI en Personajes IA, Microsoft en las voces en línea). Está detallado en [Qué datos guarda y a dónde van](backend/POLITICA_DE_DATOS.md). No hay estadísticas de uso ni informes de errores.

Notas de terceros:

- **Texto a voz:** voces de Windows (SAPI), sin nada extra; neuronales (Piper), con `espeak-ng` y ONNX Runtime en la carpeta `motor-voz` (unos 27 MB, va aparte del `.exe`); y en línea con `edge-tts`, que manda el texto a Microsoft.
- **Reconocimiento de voz:** [whisper.cpp](https://github.com/ggml-org/whisper.cpp), que se baja desde Personajes IA junto con el modelo (unos 200 MB en total).
- **Chaos Mod:** en RDR2 usa [nuestro fork de ChaosModRDR](https://github.com/TizianoBertinetti/chaos-rdr2/tree/main/mod/codigo); en GTA San Andreas, el [Trilogy Chaos Mod](https://github.com/gta-chaos-mod/Trilogy-ASI-Script) original, que se instala aparte.
- El `.exe` trae los overlays, los efectos y el mod de RDR2. No trae el motor de voces neuronales, `edge-tts`, el reconocimiento de voz ni Live2D.

## Reportar un problema

Abrí un [issue](https://github.com/TizianoBertinetti/streamer-hub/issues) con la versión (se ve abajo en la app), qué hiciste, qué esperabas y qué pasó. El registro está en `%APPDATA%\Streamer Hub\rust\logs`: revisalo antes de pegarlo y sacá nombres o mensajes de tu chat. Nunca pegues claves.

## Licencia

El código de este repositorio es [MIT](LICENSE), con dos excepciones:

- El mod de RDR2 (`backend/assets/mods/rdr2/`) es GPL-3.0; ver su [LEEME](backend/assets/mods/rdr2/LEEME.md).
- `streamer_hub.exe` enlaza `espeak-ng` (GPL-3.0), así que el ejecutable compilado se distribuye bajo GPL-3.0. Su código fuente es este repositorio (el tag de cada versión); el de `espeak-ng` se adjunta a cada release.

El instalador y el zip llevan `LICENSE.txt`, `LICENSE-GPL-3.0.txt`, `AVISOS-DE-TERCEROS.txt` y, en `motor-voz`, los avisos de ONNX Runtime.
