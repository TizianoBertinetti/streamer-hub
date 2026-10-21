# Streamer Hub

[![Tests](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/tests.yml/badge.svg)](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/tests.yml)
![Python](https://img.shields.io/badge/Python-3.10%2B-3776AB?logo=python&logoColor=white)
![PySide6](https://img.shields.io/badge/Qt-PySide6-41CD52?logo=qt&logoColor=white)
![Node.js](https://img.shields.io/badge/Node.js-18%2B-339933?logo=nodedotjs&logoColor=white)
![Windows](https://img.shields.io/badge/plataforma-Windows%2010%2F11-0078D6?logo=windows&logoColor=white)

**Una sola app de escritorio con todas las herramientas de un streamer.** Streamer Hub une los
chats de **Kick, Twitch, TikTok y YouTube**, genera las fuentes de navegador para OBS (chat,
alertas, videos pedidos por el chat, encuestas, juegos) y suma herramientas que normalmente
viven en programas separados: texto a voz, un Control Deck con hotkeys globales, un clipper
automático y juegos manejados por el chat.

Todo corre en la PC del streamer: sin cuentas, sin API keys y sin servicios pagos.

<!--
## Capturas

Guardar las capturas en docs/screenshots/ (ver docs/screenshots/README.md) y descomentar:

| Inicio | MultiChat en OBS |
|---|---|
| ![Inicio](docs/screenshots/inicio.png) | ![MultiChat](docs/screenshots/multichat-obs.png) |
| **Control Deck** | **Clipper** |
| ![Control Deck](docs/screenshots/deck.png) | ![Clipper](docs/screenshots/clipper.png) |
-->

## Qué hace

| Herramienta | Para qué sirve | Fuente de OBS |
|---|---|---|
| **MultiChat** | Chat unificado de las 4 plataformas con badges, emotes de Kick, 7TV, Twitch y YouTube, y resaltado de menciones. | `:3000` |
| **VideoShare** | El chat pide videos de YouTube y TikTok con `!play`; cola con límites por tipo (cortos, música, videos), votos para saltar y moderación. | `:3001` |
| **Texto a voz** | Lee el chat, canjes y alertas con voces de Windows; permisos por rol, voz por usuario, diccionario de pronunciación y comandos de moderación. | — |
| **Alertas** | Follows, subs, regalos, bits, donaciones (Super Chat) y raids en una cola animada, con mensaje, sonido e imagen propios por tipo. | `:3002` |
| **Control Deck** | Botonera estilo Stream Deck con hotkeys globales, cliente de OBS (obs-websocket v5), "pánico" que silencia todo y automatizaciones por eventos del stream. | — |
| **Emotes** | Biblioteca de 7TV cargada desde links; combos y lluvia de emotes en pantalla. | `:3004` |
| **Ahora suena** | Muestra lo que suena en Windows (Spotify, navegador…) leyendo las sesiones multimedia del sistema, sin cuentas. | `:3005` |
| **Comunidad** | Encuestas, predicciones, metas que avanzan con subs/donaciones y rankings del chat. | `:3008` |
| **Clipper** | Detecta momentos por picos de chat, `!clip` o eventos; corta desde el HLS de Kick o el replay buffer de OBS, arma verticales 9:16 y subtítulos automáticos (Whisper). | — |
| **Juegos** | *Chaos Mod* de GTA San Andreas votado por el chat de las 4 plataformas, *Kick Plays* (el chat maneja el teclado) y un *Casino* sin puntos. | `:3003` `:3006` `:3007` |

## Arquitectura

```mermaid
flowchart LR
    subgraph Plataformas
        K[Kick<br/>Pusher]
        T[Twitch<br/>IRC]
        TT[TikTok Live]
        Y[YouTube<br/>live chat]
    end

    subgraph Node["Servidor local (Node.js · 127.0.0.1)"]
        S[server.js<br/>Express + Socket.IO]
        KE[kick_events.js]
    end

    subgraph App["App de escritorio (Python · PySide6)"]
        H[streamer_hub.pyw<br/>ventana e índice]
        E[Motores<br/>tts · videoshare · deck · chaos<br/>community · clipper · casino…]
        UI[Pantallas<br/>*_ui.py + ui_kit]
    end

    OBS[OBS Studio<br/>fuentes de navegador]

    K & T & TT & Y --> S
    KE --- S
    S <-- Socket.IO --> H
    H --- E
    H --- UI
    S -- un puerto por herramienta --> OBS
    E -- obs-websocket v5 --> OBS
```

- **Dos procesos.** La app de escritorio (PySide6) lanza y vigila el servidor Node, que se
  conecta a las plataformas y reparte los mensajes por Socket.IO. La app procesa la lógica
  (comandos, colas, votaciones) y le devuelve al servidor lo que las fuentes de OBS tienen que dibujar.
- **Un puerto por herramienta.** Cada fuente de navegador tiene su propio servidor HTTP
  (registrado en [`backend/tools.json`](backend/tools.json)), editable desde *Ajustes → Puertos locales*.
  `io.emit` llega a todos los puertos, así herramientas en puertos distintos se hablan entre sí.
- **Solo local.** El servidor escucha únicamente en `127.0.0.1`: nadie de la red puede abrir el
  panel ni mandar eventos falsos. Los mensajes del chat se sanean antes de dibujarse (XSS).
- **Lógica separada de la interfaz.** Cada herramienta tiene un motor sin widgets
  (`tts.py`, `videoshare.py`, `chaos.py`, `community.py`…) y su pantalla en `<herramienta>_ui.py`.
  Los motores se prueban solos; las señales que llegan desde otros hilos (red, OBS) se
  reciben en `QObject` para no tocar la interfaz fuera del hilo principal.
- **Ajustes** en `hub_settings.json` (con valores por defecto en [`hub_settings.py`](hub_settings.py)),
  exportables a un `.zip` desde *Ajustes → Copia de seguridad*.

<details>
<summary>Mapa de archivos</summary>

| Archivo | Rol |
|---|---|
| `streamer_hub.pyw` | Ventana principal: crea los motores, conecta señales y arma el índice. |
| `hub_server.py` | Rutas, puertos, cliente Socket.IO y `ServerManager` (lanza el servidor Node). |
| `hub_settings.py` · `backup.py` | Ajustes de la app y copias de seguridad. |
| `ui_theme.py` · `ui_kit.py` | Sistema de diseño: paletas clara/oscura, tipografía, hoja de estilos y componentes. |
| `tts.py` + `tts_worker.ps1` | Texto a voz con voces SAPI de Windows. |
| `videoshare.py` | Cola de videos pedidos por chat. |
| `deck.py` | Control Deck: hotkeys globales (`RegisterHotKey`), OBS y automatizaciones. |
| `chaos.py` · `chaos_levels.py` | Chaos Mod: servidor WebSocket para el mod de GTA SA, rondas y reglas. |
| `kickplays.py` | Comandos del chat → teclas (`SendInput`), solo con el juego en primer plano. |
| `casino.py` · `community.py` · `emotes.py` · `media.py` | Casino, encuestas/metas/rankings, emotes de 7TV y "Ahora suena". |
| `clipper*.py` · `clip_*.py` | Detección de momentos, fuentes (Kick HLS / OBS), biblioteca, ffmpeg y subtítulos. |
| `backend/server.js` | Servidor Node: chats, API y fuentes de OBS. |
| `backend/kick_events.js` | Traduce los eventos de Kick (subs, regalos, raids…) a alertas. |
| `backend/public_*/` | Páginas de cada fuente de navegador. |

</details>

## Instalación

**Requisitos:** Windows 10/11, [Python 3.10+](https://www.python.org/), [Node.js 18+](https://nodejs.org/)
y, para el Clipper, [ffmpeg](https://ffmpeg.org/) en el `PATH`.

```bash
git clone https://github.com/TizianoBertinetti/streamer-hub.git
cd streamer-hub

# App de escritorio
py -m pip install -r requirements.txt

# Servidor local (o doble clic en backend/0_Instalar.bat)
cd backend
npm install
```

Para abrir la app: doble clic en `streamer_hub.pyw` (o `pyw streamer_hub.pyw`). La app levanta
el servidor sola; las cuentas de cada plataforma se cargan en *MultiChat → Panel* y los links
para OBS están en *Inicio → Fuentes para OBS*.

<details>
<summary>Fuentes para OBS (puertos por defecto)</summary>

| Fuente | URL |
|---|---|
| MultiChat | `http://127.0.0.1:3000/` |
| VideoShare | `http://127.0.0.1:3001/` |
| Alertas | `http://127.0.0.1:3002/` |
| Kick Plays | `http://127.0.0.1:3003/` |
| Emotes | `http://127.0.0.1:3004/` |
| Ahora suena | `http://127.0.0.1:3005/` |
| Casino | `http://127.0.0.1:3006/` |
| Chaos Mod | `http://127.0.0.1:3007/` |
| Comunidad | `http://127.0.0.1:3008/` · `/goals.html` · `/leaderboard.html` |

</details>

## Tests

La suite tiene **150 tests** con `pytest`: la lógica de cada herramienta (TTS, VideoShare,
Deck, Chaos Mod, Kick Plays, Casino, Comunidad, Emotes, Clipper, copias de seguridad), los
eventos de Kick en Node, el sistema de diseño (contraste de las paletas, hoja de estilos
completa) y una prueba de humo que arranca el servidor Node real y revisa cada puerto, la API
y Socket.IO. Corren también en Linux y en CI con Qt sin pantalla.

```bash
pip install -r requirements.txt -r requirements-dev.txt
cd backend && npm install && cd ..
pytest
```

Cada push y pull request corre la suite en GitHub Actions ([`tests.yml`](.github/workflows/tests.yml)).

## Estado y próximos pasos

El detalle de lo hecho y lo pendiente está en [`backend/project_status.md`](backend/project_status.md).
Lo próximo: subir los clips automáticamente (YouTube/TikTok), un resumen de fin de stream y
confirmar en vivo los eventos de Kick, que la plataforma no documenta.

## Licencia

[MIT](LICENSE) © 2026 Tiziano Bertinetti
