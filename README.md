# Streamer Hub

[![CI](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml/badge.svg)](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/Rust-Tokio-B7410E?logo=rust&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D6?logo=windows&logoColor=white)
![TypeScript](https://img.shields.io/badge/relay-TypeScript%20%2B%20Cloudflare-3178C6?logo=typescript&logoColor=white)
[![Licencia: MIT](https://img.shields.io/badge/licencia-MIT-blue)](LICENSE)

Todo lo que un streamer usa en varios programas, en una sola app de escritorio.

Chat de Kick, Twitch, YouTube y TikTok en un solo lugar, alertas y overlays para OBS, texto a voz, clips automáticos, personajes con IA que responden al chat y herramientas para la comunidad. Es un solo ejecutable nativo en Rust de unos 15 MB; la versión anterior, en Python y Node, ocupaba casi 1 GB instalada ([cómo fue el pase](docs/porte-a-rust.md)).

![Interfaz principal de Streamer Hub en Windows](docs/capturas/app.png)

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

Kick manda sus eventos oficiales solo por webhook y pide una clave secreta que no puede viajar en un `.exe`. Por eso la cuenta de Kick pasa por un relay publicado una sola vez para todos: [`relay/`](relay/), en TypeScript sobre Cloudflare Workers y Durable Objects, con un panel web en Next.js e historial de streams resumido por IA ([cómo se construyó](relay/docs/como-se-construyo.md)).

Con la cuenta conectada, el canal propio llega por el relay. Si en Chat → Panel se escribe el canal de otra persona, se lee por el chat público, y comandos, puntos y lista de moderación quedan en pausa para Kick.

## Rendimiento (Windows, release)

- `streamer_hub.exe`: 14,9 MB con texto a voz y la interfaz completa.
- Con el chat en vivo de un canal grande y los 11 servidores: ~46 MB de RAM y ~3 % de un núcleo.
- Con las 4 plataformas a la vez (Kick ~25 mensajes/s + Twitch + YouTube + TikTok): ~53 MB de RAM y ~13 % de un núcleo.
- Con una voz neuronal cargada: ~255 MB de RAM.

## Estado

Todas las funciones están hechas y pasan los tests (433 en Rust y 102 en el relay), pero falta probarlas en uso real: con OBS, los juegos, Kick en vivo, las claves de IA, las cuentas de cada plataforma y el micrófono. El relay está en producción y probado con un canal real.

## Compilar

Necesita Windows 10/11, [Rust](https://rustup.rs) estable, CMake y Visual Studio Build Tools (para el motor de voces).

```powershell
cargo run --release -p app      # la app
cargo test --workspace          # tests
```

Las variables para probar con otros canales o carpetas, y qué trae y qué no el `.exe`, están en [detalles técnicos](docs/detalles-tecnicos.md).

## Estructura

| Carpeta | Qué hay |
|---|---|
| `crates/hub` | El núcleo sin interfaz: configuración, servidor de overlays (`axum` + Socket.IO), conexión con cada plataforma, alertas, texto a voz y el resto de las herramientas |
| `crates/app` | La ventana, en [CreamUI](https://github.com/sammwyy/creamui) |
| `backend/` | Overlays, efectos y recursos que van dentro del `.exe` |
| `relay/` | El relay oficial de Kick y su panel web ([README](relay/README.md)) |
| `docs/` | [Detalles técnicos](docs/detalles-tecnicos.md) y [el pase de Python a Rust](docs/porte-a-rust.md) |
| `tools/` | `generar_alerta.py`, que genera el sonido de alerta por defecto |

## Plataformas sin API oficial

Kick (chat por Pusher, cuando no se usa el relay), YouTube (sin API key) y TikTok (por Euler Stream) se leen igual que en sus páginas web, no por una API oficial. Pueden dejar de andar si la plataforma cambia algo, y sus términos de uso pueden no permitirlo: cada uno lo usa bajo su responsabilidad. Para Kick, el camino oficial es el relay de `relay/`.

## Licencia

El código de este repositorio es [MIT](LICENSE), con dos excepciones:

- El mod de RDR2 (`backend/assets/mods/rdr2/`) es GPL-3.0; ver su [LEEME](backend/assets/mods/rdr2/LEEME.md).
- `streamer_hub.exe` enlaza `espeak-ng` (GPL-3.0), así que el ejecutable compilado se distribuye bajo GPL-3.0. Su código fuente es este repositorio.
