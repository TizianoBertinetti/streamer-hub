# Streamer Hub

[![CI](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/Rust-Tokio-B7410E?logo=rust&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
![TypeScript](https://img.shields.io/badge/relay-TypeScript%20%2B%20Cloudflare-3178C6?logo=typescript&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

Todo lo que un streamer usa en varios programas, en una sola app de escritorio.

Chat de Kick, Twitch, YouTube y TikTok en un solo lugar, alertas y overlays para OBS, texto a voz, clips automáticos, personajes con IA que responden al chat y herramientas para la comunidad. Es un programa nativo en Rust para Windows; la versión anterior, en Python y Node, ocupaba casi 1 GB instalada.

> **Es una beta (0.1.0).** Lo único usado en un directo real hasta ahora es leer el chat. El resto pasa los tests pero no se probó en vivo, y la app lo marca como «Experimental».

## Requisitos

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

## Descargar e instalar

Las descargas están en [Releases](https://github.com/TizianoBertinetti/streamer-hub/releases/latest). Si todavía no hay ninguna publicada, no hay nada para bajar: hay que [compilarlo](#compilar).

1. Bajá `StreamerHub-<versión>-instalador.exe` (o `-portable.zip` si preferís no instalar).
2. Opcional, para verificar la descarga: en PowerShell, `Get-FileHash .\StreamerHub-<versión>-instalador.exe` y compará con `SHA256SUMS.txt` de la misma release.
3. Ejecutalo. **Todavía no está firmado**, así que SmartScreen puede mostrar «Windows protegió su PC»: «Más información» → «Ejecutar de todas formas». Algún antivirus puede desconfiar, porque la app registra atajos globales, puede apretar teclas (Kick Plays) y trae un mod `.asi` para RDR2. Hacelo solo si lo bajaste de la página de arriba.
4. Se instala para tu usuario, sin permisos de administrador, en `%LOCALAPPDATA%\Programs\Streamer Hub`.

El zip portable se descomprime en cualquier carpeta y se abre `streamer_hub.exe`; los ajustes quedan igual en `%APPDATA%\Streamer Hub`.

Para actualizar, bajá la versión nueva e instalala encima (cerrá antes la app). Cuando hay una, la app lo avisa abajo; se apaga en Ajustes → Versión.

## Primer uso

1. El asistente te pide tu usuario de Kick. TikTok, Twitch y YouTube se cargan después en Chat → Panel.
2. En OBS: Herramientas → Ajustes del servidor WebSocket → habilitarlo, y copiá la contraseña en el asistente (sirve para el Control Deck, las reglas y el Clipper; se puede saltear).
3. Agregá cada link que muestra la app como Fuente → Navegador (1920×1080). Todos están en Ajustes → Puertos y fuentes para OBS.
4. Mandá una alerta de prueba: tiene que verse en la escena.
5. Cada herramienta tiene un botón «Ayuda» arriba a la derecha.

Los overlays usan los puertos 3000 a 3011 de tu PC. Si otro programa ocupa uno, los demás andan igual: Inicio dice cuál es, y se cambia en Ajustes.

### Desinstalar

Cerrá la app (clic derecho en el ícono de la bandeja → Salir) y desinstalala desde Configuración → Aplicaciones de Windows. En la versión portable, borrá la carpeta.

Quedan y hay que borrar a mano si querés sacar todo: `%APPDATA%\Streamer Hub` (ajustes, claves cifradas, puntos, voces y whisper.cpp) y lo que hayas copiado a la carpeta de un juego (`ChaosMod.asi` y la carpeta `ChaosMod`). Los clips quedan en la carpeta que elegiste. Antes de borrar, desconectá la cuenta de Kick para que el relay borre lo de tu canal.

### Si venís de la versión en Python

La app instalada no encuentra sola los datos de aquella versión. En la app vieja exportá la copia de seguridad y en esta usá Ajustes → Copia de seguridad → Importar. Entran los ajustes (sin claves), los usuarios, y los sonidos y personajes; los puntos y los emotes no.

## Qué hace

| Módulo | Qué hace |
|---|---|
| Chat unificado | Kick, Twitch, YouTube y TikTok juntos, con insignias, emotes, menciones, filtros, escribir y moderar desde la app, y una ventana flotante. |
| Alertas y overlays para OBS | Follows, subs, regalos, raids, bits, Super Chats y KICKs, con sonidos e imágenes propios, 12 overlays servidos por la app (chat, alertas, metas, encuestas…) y temas editables en vivo. |
| Lienzo | Chat, alertas, textos e imágenes en una sola fuente de OBS, ubicados arrastrándolos en la app. |
| Texto a voz | Voces de Windows, neuronales (Piper) y en línea, con `!voz`, permisos, filtros, diccionario, cola y plantillas para las alertas. |
| Clipper | Detecta los mejores momentos por picos de chat y de voz, los edita en 9:16 con subtítulos (Whisper), música, textos y recorte que sigue la cara, y los sube a YouTube. |
| Personajes con IA | Responden al chat con Gemini u OpenAI, con voz, avatar PNG o Live2D, moderación y límites de uso. |
| Comunidad | Puntos, casino, sorteos, votaciones y metas, comandos propios, mensajes automáticos, VideoShare, pedidos de canciones y Kick Plays. |
| Control Deck | Botonera y atajos globales para OBS, con reglas que reaccionan a los eventos del stream. |
| Chaos Mod | El chat vota efectos en GTA San Andreas y Red Dead Redemption 2. |
| Streamlabs y StreamElements | Sus donaciones entran como alertas. |

## Arquitectura

```mermaid
flowchart LR
    subgraph Plataformas
        K["Kick (Relay oficial o Pusher)"]
        TW["Twitch"]
        YT["YouTube"]
        TK["TikTok"]
    end

    subgraph Hub["crates/hub (núcleo Tokio)"]
        ENG["Chat, Alertas, TTS, Clipper, IA y Chaos"]
        SRV["Servidor axum y Socket.IO"]
    end

    Plataformas --> ENG
    ENG --- APP["crates/app (ventana CreamUI)"]
    ENG --> SRV
    SRV --> OBS["12 Overlays OBS y Lienzo"]
    ENG --> MODS["Chaos Mods (GTA SA / RDR2)"]
```

## Relay oficial de Kick

Kick manda sus eventos oficiales solo por webhook y pide una clave secreta que no puede viajar en un `.exe`. Por eso la cuenta de Kick pasa por un relay publicado una sola vez para todos: [`relay/`](relay/), en TypeScript sobre Cloudflare Workers y Durable Objects, con un panel web en Next.js e historial de streams resumido por IA ([README del relay](relay/README.md)).

Con la cuenta conectada, el canal propio llega por el relay. Si en Chat → Panel se escribe el canal de otra persona, se lee por el chat público, y comandos, puntos y lista de moderación quedan en pausa para Kick.

## Tamaño y rendimiento

`streamer_hub.exe` pesa unos 33 MB (32.998.400 bytes, compilado en diciembre de 2026). Los 14,9 MB que figuraban antes son de la primera versión (18/11/2026), que tenía unas 9.800 líneas de Rust; hoy son unas 43.000, con todas las herramientas portadas después.

Reparto aproximado, medido con el mapa del enlazador en una compilación sin LTO de 33,1 MB, anterior al mod de RDR2 actual (unos 0,3 MB más grande):

| Parte | MB |
|---|---|
| Ventana y herramientas (`crates/app`, incluye código genérico de librerías y 1,3 MB de overlays y mod) | ~11,7 |
| Núcleo (`crates/hub`) | ~6,9 |
| Interfaz, texto e imágenes (CreamUI y sus librerías, WebView2) | ~4,6 |
| Red y TLS | ~4,6 |
| Expresiones regulares | ~1,7 |
| `espeak-ng` | ~0,5 |
| Otras librerías, runtime de C++ y datos sin atribuir | el resto |

El motor de voces (`motor-voz`, unos 27 MB) va aparte.

Las mediciones de memoria y procesador son de una versión anterior (noviembre de 2026) y no se repitieron con esta:

- Con el chat en vivo de un canal grande y 11 servidores: ~46 MB de RAM y ~3 % de un núcleo.
- Con las 4 plataformas a la vez (Kick ~25 mensajes/s + Twitch + YouTube + TikTok): ~53 MB de RAM y ~13 % de un núcleo.
- Con una voz neuronal cargada: ~255 MB de RAM.

## Limitaciones

- Solo Windows.
- Sin firma de código todavía.
- Sin probar en vivo: alertas en OBS, texto a voz, Clipper, Personajes IA, juegos, puntos y el resto de lo marcado «Experimental». El instalador tampoco se probó en una Windows recién instalada.
- El relay de Kick depende de un servidor y una app de Kick del autor: puede caerse o tener límites.
- Kick (chat por Pusher), YouTube y TikTok se leen sin API oficial (ver más abajo).

## Datos y privacidad

Los ajustes y datos quedan en tu PC, en `%APPDATA%\Streamer Hub`. Si conectás la cuenta de Kick con el relay, tus eventos pasan por un servidor del autor en Cloudflare; algunas herramientas mandan parte del chat a terceros. Está detallado en [Qué datos guarda y a dónde van](backend/POLITICA_DE_DATOS.md). No hay estadísticas de uso ni informes de errores.

## Reportar un problema

Abrí un [issue](https://github.com/TizianoBertinetti/streamer-hub/issues) con la versión (se ve abajo en la app), qué hiciste, qué esperabas y qué pasó. El registro está en `%APPDATA%\Streamer Hub\rust\logs`: revisalo antes de pegarlo y sacá nombres o mensajes de tu chat. Nunca pegues claves.

## Compilar

Necesita Windows 10/11, [Rust](https://rustup.rs) estable, CMake y Visual Studio Build Tools (para el motor de voces).

```powershell
cargo run --release -p app      # la app
cargo test --workspace          # tests
./tools/release.ps1 -OrtDir <ONNX Runtime>   # paquete en dist\ (necesita Python e Inno Setup 6)
```

Un tag `vX.Y.Z` corre [release.yml](.github/workflows/release.yml), que deja la release en borrador. Los cambios de cada versión están en [CHANGELOG.md](CHANGELOG.md).

Para probar con otros canales o carpetas, antes de abrir la app:

| Variable | Para qué |
|---|---|
| `HUB_KICK`, `HUB_TWITCH`, `HUB_YOUTUBE`, `HUB_TIKTOK` | Canal a leer en cada plataforma |
| `HUB_BACKEND` | Otra carpeta `backend/` en lugar de la que va dentro del `.exe` |
| `HUB_PORT_OFFSET` | Corre todos los puertos (3100–3110) |

Servidor sin ventana: `cargo run -p hub --example serve -- <carpeta backend> <kick> <corrimiento> <twitch> <youtube> <tiktok>` (`-` deja una plataforma sin conectar).

## Detalles técnicos

- **Ajustes:** `%APPDATA%\Streamer Hub\rust`. Cada guardado deja una copia `.bak`; si un archivo se daña, la app vuelve a esa copia y conserva el dañado como `.danado`.
- **Qué trae el `.exe`:** los overlays, los efectos y el mod de RDR2. Los extrae a `%APPDATA%\Streamer Hub\rust\backend`. No trae el motor de voces neuronales, `edge-tts`, el reconocimiento de voz ni Live2D.
- **Texto a voz:** voces de Windows (SAPI), sin nada extra; neuronales (Piper), con `espeak-ng` y ONNX Runtime en la carpeta `motor-voz`; y en línea con `edge-tts`, que manda el texto a Microsoft. Las voces SAPI de 32 bits (Loquendo) no cargan.
- **Reconocimiento de voz:** [whisper.cpp](https://github.com/ggml-org/whisper.cpp), que se baja desde Personajes IA junto con el modelo (unos 200 MB en total).
- **TikTok:** la conexión la firma [Euler Stream](https://www.eulerstream.com/), que sin cuenta tiene un límite de conexiones.
- **Chaos Mod:** en RDR2 usa [nuestro fork de ChaosModRDR](https://github.com/TizianoBertinetti/ChaosModRDR); en GTA San Andreas, el [Trilogy Chaos Mod](https://github.com/gta-chaos-mod/Trilogy-ASI-Script) original, que se instala aparte.

## Estructura

| Carpeta | Qué hay |
|---|---|
| `crates/hub` | El núcleo sin interfaz: configuración, servidor de overlays (`axum` + Socket.IO), conexión con cada plataforma, alertas, texto a voz y el resto de las herramientas |
| `crates/app` | La ventana, en [CreamUI](https://github.com/sammwyy/creamui) |
| `backend/` | Overlays, efectos y recursos que van dentro del `.exe` |
| `relay/` | El relay oficial de Kick y su panel web ([README](relay/README.md)) |
| `tools/` | Armado de la release e instalador, avisos de terceros y `generar_alerta.py` (el sonido por defecto) |

## Plataformas sin API oficial

Kick (chat por Pusher, cuando no se usa el relay), YouTube (sin API key) y TikTok (por Euler Stream) se leen igual que en sus páginas web, no por una API oficial. Pueden dejar de andar si la plataforma cambia algo, y sus términos de uso pueden no permitirlo: cada uno lo usa bajo su responsabilidad. Para Kick, el camino oficial es el relay de `relay/`.

## Licencia

El código de este repositorio es [MIT](LICENSE), con dos excepciones:

- El mod de RDR2 (`backend/assets/mods/rdr2/`) es GPL-3.0; ver su [LEEME](backend/assets/mods/rdr2/LEEME.md).
- `streamer_hub.exe` enlaza `espeak-ng` (GPL-3.0), así que el ejecutable compilado se distribuye bajo GPL-3.0. Su código fuente es este repositorio (el tag de cada versión); el de `espeak-ng` se adjunta a cada release.

El instalador y el zip llevan `LICENSE.txt`, `LICENSE-GPL-3.0.txt`, `AVISOS-DE-TERCEROS.txt` y, en `motor-voz`, los avisos de ONNX Runtime.
