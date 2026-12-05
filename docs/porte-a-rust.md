# El pase de Python a Rust

Streamer Hub empezó como una app en PySide6 + Node (unos 1 GB instalado, con Python, Node y sus dependencias).
En noviembre de 2026 se reescribió como un solo ejecutable nativo en Rust, con la interfaz en
[CreamUI](https://github.com/sammwyy/creamui), fijado al commit probado en Windows. La versión en Python quedó
como referencia privada; este repositorio es la versión en Rust.

## Qué se portó

| Parte | Estado |
|---|---|
| Servidor de overlays (11 puertos de `tools.json`, Socket.IO, `/shared`) | hecho; reemplaza a `server.js` |
| Protección Host/Origin (port de `origin.js`, con sus tests) | hecho |
| Kick por Pusher: chat, canjes y alertas (subs, regalos, raids, follows, KICKs) | hecho (`kick_events.js` portado con sus tests) |
| Twitch por IRC anónimo: chat, insignias, emotes, subs, regalos masivos, bits, raids | hecho (`gift_bombs.js` portado con sus tests) |
| Alertas: `stream_event`, `chat_alert`, `/api/alerts-config` (lee `hub_settings.json`) | hecho (`alerts.js` portado con sus tests) |
| YouTube sin API key: chat, emojis propios, insignias, Super Chats, Super Stickers, miembros nuevos | hecho (`parseMoney` portado) |
| TikTok por Euler Stream: chat, insignias, regalos (con combos), follows, suscripciones | hecho (protobuf con `prost`) |
| Texto a voz con las voces de Windows (SAPI): comandos, `!voz`, permisos, cooldown, filtros, cola, canjes y alertas | hecho (`tts.py` portado con sus tests) |
| Interfaz con el diseño de la versión anterior, en tema claro y oscuro | hecho |
| Ajustes: tema, tamaño del texto, inicio con Windows, bandeja, copia de seguridad con los archivos de cada herramienta (lee también las copias de antes; ver [003](specs/003-copia-con-archivos.md)) y foto del perfil de Kick | hecho |
| Streamlabs y StreamElements | hecho |
| Resumen, Extensible, Ahora suena, Votaciones y metas, Puntos, Casino, Sorteos, Emotes, VideoShare, Canciones y Kick Plays | hecho |
| Chaos Mod (GTA San Andreas y RDR2), Control Deck, Personajes IA y Clipper | hecho |
| Voces en línea y neuronales | hecho; las de Streamlabs no se portaron (usan un servicio que Streamlabs no ofrece al público) |

Los overlays (`backend/public_*`) se copiaron tal cual y se sirven **sin cambios**: el MultiChat de antes muestra el
chat que manda este servidor.

## Errores del original que se corrigieron al portar

- **YouTube:** `youtube-chat` marca `isMembership` en cualquier mensaje de un miembro, y `server.js`
  lanzaba con eso la alerta «¡Se hizo miembro!» **con cada mensaje de un miembro**. Ahora sale solo
  cuando alguien se hace miembro. La insignia de miembro, que `server.js` buscaba en un campo que no
  existía (`isSponsor`), ahora se ve.
- **TikTok:** `server.js` leía campos de la versión 1 de tiktok-live-connector (`giftName`,
  `giftPictureUrl`, `profilePictureUrl`) que en la 2.x ya no existen: las alertas de regalos decían
  «¡Envió 1x undefined!» y salían sin imagen. Ahora dicen el regalo («¡Envió 1x Doughnut!») con su
  imagen. Además, los comentarios recientes que llegan al conectar ya no se repiten.

## Reglas que salieron de la prueba de CreamUI

- Las señales de CreamUI son de un solo hilo: la red corre en tokio y le pasa los datos a la
  ventana con `AppHandle::spawn_stream`.
- CreamUI reconstruye la ventana en cada cambio: los eventos de red van **en lotes cada 100 ms**
  (sin lotes, 200 mensajes/s usaban el 91 % de un núcleo; con lotes, el 14 %).
- La bandeja del sistema de CreamUI no existe en Windows: `win.rs` crea su propio ícono con la API de
  Windows y saca la ventana de la barra de tareas al minimizarla.

## Voces neuronales: Rust contra Python

Contra Piper en Python, con la misma voz y frase: mismos fonemas en 19 de 20 frases en español, misma
duración (3,91 s contra 3,92 s) y tiempo de generación parecido (0,9 s contra 1,1 s). En inglés y
portugués hay diferencias de pronunciación, porque esta versión de `espeak-ng` es más vieja.

## Convivir con la versión anterior

- Los ajustes viven en `%APPDATA%\Streamer Hub\rust`. La primera vez se copian los de la versión en Python y
  después cada una usa los suyos: esta nunca modifica la carpeta de la anterior.
- `HUB_BACKEND` usa otra carpeta `backend` (por ejemplo, la de la versión anterior, sin escribirla) y
  `HUB_PORT_OFFSET` corre los puertos (por ejemplo, 3100–3110) para que las dos anden a la vez.
