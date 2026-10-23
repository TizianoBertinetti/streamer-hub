# Streamer Hub

[![Tests](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/tests.yml/badge.svg)](https://github.com/TizianoBertinetti/streamer-hub/actions/workflows/tests.yml)
![Python](https://img.shields.io/badge/Python-3.12%2B-3776AB?logo=python&logoColor=white)
![PySide6](https://img.shields.io/badge/Qt-PySide6-41CD52?logo=qt&logoColor=white)
![Node.js](https://img.shields.io/badge/Node.js-18%2B-339933?logo=nodedotjs&logoColor=white)
![Windows](https://img.shields.io/badge/plataforma-Windows%2010%2F11-0078D6?logo=windows&logoColor=white)

**Una sola app de escritorio con todas las herramientas de un streamer.** Streamer Hub une los
chats de **Kick, Twitch, TikTok y YouTube**, genera las fuentes de navegador para OBS (chat,
alertas, videos pedidos por el chat, encuestas, juegos) y suma herramientas que normalmente
viven en programas separados: texto a voz, un Control Deck con hotkeys globales, un clipper
automático y juegos manejados por el chat.

Todo corre en la PC del streamer: sin cuentas, sin API keys y sin servicios pagos. La excepción es
Personajes IA, que necesita una clave de Gemini u OpenAI y les manda lo que contesta (mensajes del chat,
donaciones y lo que digas por micrófono, ya pasado a texto en tu PC).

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

Las herramientas están ordenadas según cuándo se usan:

| Sección | Herramienta | Para qué sirve | Fuente de OBS |
|---|---|---|---|
| **En vivo** | **Chat** | Chat unificado de las 4 plataformas con badges, emotes (Kick, 7TV, Twitch, YouTube), filtros y menciones; escribir y moderar en Kick (API oficial con OAuth). | `:3000` |
| | **Texto a voz** | Lee el chat, canjes y alertas con voces de Windows, neuronales (Piper, offline) o en línea; permisos por rol, voz por usuario y moderación por chat. | — |
| | **Control Deck** | Botonera estilo Stream Deck (3 páginas, acciones encadenadas) con hotkeys globales, cliente de OBS (obs-websocket v5), "pánico" que silencia todo y reglas por evento del stream. | — |
| | **Personajes IA** | Personajes con personalidad propia que leen el chat o te escuchan por micrófono, contestan con Gemini u OpenAI y hablan en OBS con las voces del TTS, con avatar (imagen o Live2D) que mueve la boca; también comentan solos lo que pasa en el chat. Por defecto solo para subs, VIPs y mods, con moderación de lo que dicen, palabras prohibidas (aunque vengan disfrazadas) y un tope de pedidos por hora. | `:3010` |
| **En pantalla** | **Alertas** | Follows, subs, regalos, bits, donaciones y raids en una cola animada, con mensaje, sonido e imagen por tipo; importa donaciones de Streamlabs y StreamElements. | `:3002` |
| | **VideoShare** | El chat pide videos (`!play`) y canciones (`!sr`) de YouTube y TikTok; cola con límites por tipo, formato vertical, votos para saltar y moderación. | `:3001` |
| | **Emotes** | Biblioteca de 7TV cargada desde links; combos y lluvia de emotes en pantalla. | `:3004` |
| | **Ahora suena** | Muestra lo que suena en Windows (Spotify, navegador…) leyendo las sesiones multimedia del sistema, sin cuentas. | `:3005` |
| | **Votaciones y metas** | Encuestas, predicciones, metas que avanzan con subs/donaciones y rankings del chat. | `:3008` |
| | **Extensible** | Contador de subathon que alargan follows, subs, regalos, raids y canjes. | `:3009` |
| **El chat juega** | **Chaos Mod** | El chat de las 4 plataformas vota efectos en GTA San Andreas o Red Dead Redemption 2 (185 efectos), con gravedad, rareza y metaefectos. | `:3007` |
| | **Kick Plays** | Cada comando del chat aprieta teclas en el juego, en anarquía o democracia, solo con el juego en primer plano. | `:3003` |
| | **Puntos del chat** | Puntos propios del canal, casino (tragamonedas, ruleta, blackjack) y sorteos. | `:3006` |
| **Después del directo** | **Clipper** | Encuentra momentos por picos de chat y de voz en vivo o en VODs de Kick, los edita en vertical 9:16 con subtítulos automáticos (Whisper) y los sube a YouTube Shorts. | — |
| | **Resumen** | Lo que pasó en el directo: mensajes, pico del chat, eventos, los que más escribieron y clips. | — |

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
- **Solo local y con control de origen.** El servidor escucha únicamente en `127.0.0.1` y solo acepta
  pedidos y sockets de sus propias páginas o de la app ([`backend/origin.js`](backend/origin.js)),
  dirigidos a `127.0.0.1` o `localhost` (contra el DNS rebinding). Lo que sale al aire (alertas,
  videos, la voz de los personajes) exige además el token de sesión que la app le pasa a Node al
  lanzarlo (`HUB_TOKEN`): ni una página del navegador ni otro programa de la PC pueden mandarlo. Los mensajes del
  chat se sanean antes de dibujarse (XSS) y `POST /api/config` valida cada campo.
- **Claves cifradas.** Contraseñas y tokens (OBS, Kick, YouTube, Streamlabs) se guardan cifrados con
  DPAPI de Windows ([`app/secret_store.py`](app/secret_store.py)) y nunca entran en las copias ni en el paquete.
- **Lógica separada de la interfaz.** Todo el código está en [`app/`](app/). Cada herramienta tiene
  un motor sin widgets (`tts.py`, `videoshare.py`, `chaos.py`, `community.py`…) y su pantalla en `<herramienta>_ui.py`.
  Los motores se prueban solos; las señales que llegan desde otros hilos (red, OBS) se
  reciben en `QObject` para no tocar la interfaz fuera del hilo principal.
- **Ajustes** en `hub_settings.json` (con valores por defecto en [`app/hub_settings.py`](app/hub_settings.py)),
  exportables a un `.zip` desde *Ajustes → Copia de seguridad*.

<details>
<summary>Mapa de archivos</summary>

| Archivo | Rol |
|---|---|
| `streamer_hub.pyw` | Ventana principal: crea los motores, conecta señales y arma el índice. |
| `app/hub_server.py` | Rutas, puertos, cliente Socket.IO y `ServerManager` (lanza el servidor Node). |
| `app/hub_settings.py` · `app/backup.py` · `app/secret_store.py` | Ajustes, copias de seguridad y claves cifradas. |
| `app/ui_theme.py` · `app/ui_kit.py` | Sistema de diseño: paletas clara/oscura, tipografía, hoja de estilos y componentes. |
| `app/tts*.py` | Texto a voz: SAPI, Piper y voces en línea, cada una como un worker del mismo motor. |
| `app/videoshare.py` | Cola de videos y canciones pedidos por chat. |
| `app/deck.py` | Control Deck: hotkeys globales (`RegisterHotKey`), OBS y automatizaciones. |
| `app/chaos*.py` | Chaos Mod: servidor/cliente WebSocket para los mods de GTA SA y RDR2, rondas y reglas. |
| `app/kickplays.py` | Comandos del chat → teclas (`SendInput`), solo con el juego en primer plano. |
| `app/community.py` · `app/subathon.py` · `app/points.py` · `app/giveaway.py` · `app/casino.py` | Votaciones, metas, extensible, puntos, sorteos y casino. |
| `app/clipper*.py` · `app/clip_*.py` | Detección de momentos (chat y voz), fuentes (Kick HLS, VODs, OBS), ffmpeg, subtítulos y exportación. |
| `app/kick_api.py` · `app/youtube_upload.py` | OAuth con PKCE para escribir en Kick y subir a YouTube, sin librerías externas. |
| `backend/server.js` | Servidor Node: chats, API y fuentes de OBS. |
| `backend/kick_events.js` · `backend/origin.js` · `backend/config_schema.js` | Eventos de Kick → alertas, control de origen y validación de la config. |
| `backend/public_*/` | Páginas de cada fuente de navegador. |
| `tools/empaquetar.py` · `tools/armar_instalador.py` · `tools/backend/` · `installer/` | Paquete .zip por lista blanca (sin ajustes ni cuentas), instalador de Windows con Inno Setup y utilidades de desarrollo. |

</details>

## Instalación

**Requisitos:** Windows 10/11, [Python 3.12+](https://www.python.org/) (el instalador usa 3.14), [Node.js 18+](https://nodejs.org/)
y, para el Clipper, [ffmpeg](https://ffmpeg.org/) en el `PATH`.

**Con el instalador:** el workflow [`instalador.yml`](.github/workflows/instalador.yml) arma un
instalador de Windows (Inno Setup, `installer/streamer_hub.iss`) que crea el entorno de Python con
las versiones fijas de `requirements-lock.txt`, trae los paquetes de Node y ofrece instalar ffmpeg.
Se genera en cada tag `v*` y queda como artefacto del run.

**Desde el código:**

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
el servidor sola; las cuentas de cada plataforma se cargan en *Chat → Panel* y los links
para OBS están en *Ajustes → Puertos y fuentes para OBS*. *Inicio → Requisitos* revisa que esté todo instalado.

Para pasarle la app a otra persona sin instalador: `python tools/empaquetar.py` arma un .zip
por lista blanca (sin ajustes, cuentas ni clips).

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
| Votaciones y metas | `http://127.0.0.1:3008/` · `/goals.html` · `/leaderboard.html` · `/all.html` |
| Extensible | `http://127.0.0.1:3009/` |
| Personajes IA | `http://127.0.0.1:3010/` |

</details>

## Tests

La suite tiene **más de 350 tests** entre `pytest` y `node --test`: la lógica de cada herramienta (TTS, VideoShare,
Deck, Chaos Mod de GTA SA y RDR2, Kick Plays, puntos, sorteos, casino, extensible, Clipper y VODs,
copias de seguridad, claves cifradas, el paquete para repartir), los eventos de Kick, el control de origen y la validación de la config en Node, el
sistema de diseño (contraste de las paletas, hoja de estilos completa) y una prueba de humo que
arranca el servidor Node real y revisa cada puerto, la API, Socket.IO y que otras páginas no puedan
conectarse. Corren también en Linux y en CI con Qt sin pantalla (los que dependen de Windows se saltean).

```bash
pip install -r requirements.txt -r requirements-dev.txt
cd backend && npm install && npm test && cd ..
pytest
```

Cada push y pull request corre las dos suites en GitHub Actions ([`tests.yml`](.github/workflows/tests.yml)).

## Estado y próximos pasos

El detalle de lo hecho y lo pendiente está en [`backend/project_status.md`](backend/project_status.md).
Lo próximo: escribir y moderar también en Twitch y YouTube, apuestas con puntos en las
predicciones, probar la subida a YouTube con una cuenta real y confirmar en vivo los eventos de
Kick, que la plataforma no documenta.

## Datos de tus espectadores

Qué guarda la app en tu PC (chat, puntos, clips, registros), qué manda a servicios de terceros
(Personajes IA, voces en línea) y cómo borrarlo: [POLITICA_DE_DATOS.md](POLITICA_DE_DATOS.md). También se
abre desde Ajustes → Copia de seguridad.

## Licencia

[MIT](LICENSE) © 2026 Tiziano Bertinetti

El mod de RDR2 incluido en `assets/mods/rdr2/` es un fork de
[ChaosModRDR](https://github.com/clixff/ChaosModRDR) y conserva su licencia GPL-3.0.
