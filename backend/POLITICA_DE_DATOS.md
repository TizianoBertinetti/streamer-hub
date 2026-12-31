# Qué datos guarda Streamer Hub y a dónde van

Streamer Hub corre en la PC del streamer, pero **no todo queda ahí**: si conectás tu cuenta de Kick con el botón del
relay, tus eventos de Kick pasan por un servidor del autor de la app, publicado en Cloudflare. Además guarda datos de
**tus espectadores** y, si usás ciertas herramientas, manda parte del chat a servicios de terceros. Esto es lo que
conviene saber (y contarle a tu comunidad).

> Esto es una descripción de cómo funciona la app, no asesoramiento legal.

## Lo que queda en tu PC

Los ajustes están en `%APPDATA%\Streamer Hub\rust` (Ajustes muestra la carpeta). Las voces y whisper.cpp bajados
quedan al lado, en `%APPDATA%\Streamer Hub`.

| Qué | Dónde | Cuánto tiempo | Cómo se borra |
|---|---|---|---|
| Últimos mensajes del chat (usuario, plataforma, texto) | Solo en memoria | Los de los últimos minutos que elijas en Chat → Panel, hasta cerrar la app | Cerrando la app |
| Puntos del canal de cada espectador (`plataforma:usuario` y su saldo) | `points.json` | Hasta que los pongas en cero | Puntos del chat → «Poner todo en cero», o borrando el archivo |
| Follows que sumaron al Extensible | `subathon.json` | Hasta que empieces un extensible nuevo | Extensible → Empezar o Reiniciar |
| Clips del Clipper, con los mensajes del chat de ese momento | Carpeta de clips (Clipper → Preferencias), índice `clips.json` | Hasta que borres el clip | Clipper → Clips → Borrar |
| Lo que se dijo en un video que escuchaste para un video largo, pasado a texto | `guiones`, dentro de la carpeta de clips | Hasta que borres esa carpeta | A mano, desde la carpeta de clips |
| Resumen del directo (quiénes escribieron más, eventos) | Solo en memoria; en un archivo si tocás «Guardar…» | Hasta cerrar la app | — |
| Registro de la app (errores; puede incluir nombres de usuario) | `logs/streamer_hub.log` | Rota al pasar 1 MB (queda la sesión anterior en `.1`) | Borrando la carpeta `logs/` |
| Rankings de Votaciones y metas: nombre de cada espectador y sus cantidades (mensajes, subs regaladas, donaciones, aciertos) | `hub_settings.json` (`community.stats`) | El histórico, hasta que lo borres | Votaciones y metas → «Borrar histórico» |
| Tus cuentas y claves | OBS e IA en `hub_settings.json`; Kick en `kick_account.json`; YouTube en `youtube.json`; Streamlabs y StreamElements en `alert_sources.json`. Cifradas con tu usuario de Windows | Hasta que las desconectes o las borres | Desde cada herramienta |

La **copia de seguridad** (Ajustes → Copia de seguridad) lleva los ajustes, los usuarios de cada plataforma y los
archivos que cargaste (sonidos, imágenes, personajes, insignias e imágenes del lienzo). Como los rankings de
Votaciones y metas están en los ajustes, **si la compartís van esos nombres de espectadores**. No incluye tus claves
ni los puntos: `points.json` hay que copiarlo a mano, con la app cerrada, desde `%APPDATA%\Streamer Hub\rust`.

Desinstalar la app **no** borra `%APPDATA%\Streamer Hub`: borrá esa carpeta a mano si querés eliminar todo.

## El relay de Kick (solo si conectás la cuenta con el relay)

El relay (`relay-oficial.tizianob.workers.dev`, con su panel en `relay-oficial-panel.tizianob.workers.dev`) es un
servidor del autor de Streamer Hub en Cloudflare. Existe porque Kick entrega sus eventos oficiales solo a un servidor
público. Su código está en la carpeta `relay/` del repositorio. Si no conectás la cuenta por el relay, no lo usás: el
chat se lee directo de Kick.

| Qué guarda | Cuánto tiempo |
|---|---|
| Los permisos (tokens) de tu cuenta de Kick, tu usuario de Kick y las suscripciones a eventos | Hasta que desconectes la cuenta desde la app |
| Un resumen criptográfico (hash) de la sesión de la app o del panel, con tu número de usuario | 180 días desde el último uso |
| Los últimos eventos (chat incluido), para reenviarlos si se corta la conexión | Hasta 50 eventos; los de más de 2 minutos se descartan cuando llega uno nuevo |
| Los identificadores de los eventos ya entregados, para no repetirlos | 24 horas (se limpian cuando llega un evento nuevo) |
| **El texto del chat del directo en curso**, con el nombre de quien escribió (hasta 20.000 mensajes de 500 caracteres) | Se borra al cerrarse el directo, cuando termina (o se descarta) el resumen, con o sin IA |
| Historial de directos: fecha, duración, cantidades, los 5 que más escribieron y el resumen, si hubo | Los últimos 50 directos |
| Tu clave de Anthropic, **solo si la cargás en el panel**, cifrada | Hasta que la borres o desconectes la cuenta |
| Datos de un inicio de sesión a medio hacer | 10 minutos |

- **Resúmenes con IA:** solo si cargás tu propia clave de Anthropic en el panel. En ese caso, al terminar el directo
  una muestra del chat se manda a Anthropic con tu clave.
- **Tu dirección IP** se usa en el momento para limitar los intentos de inicio de sesión. Cloudflare, que aloja el
  relay, procesa los pedidos y lleva sus propios registros técnicos según sus políticas.
- El panel usa cookies solo para el inicio de sesión.
- **Cómo borrar todo:** Chat → Escribir y moderar → «Desconectar». Se dan de baja las suscripciones y se borra lo que
  el relay guarda de tu canal (si no hay red en ese momento, el pedido no llega: volvé a conectar y desconectá).
  También quedan sin efecto las sesiones abiertas en el panel. «Salir» en el panel solo cierra esa sesión del panel. También podés quitarle el permiso a la app desde tu cuenta de
  Kick.

## Lo que sale de tu PC a otros servicios (solo si usás esa herramienta)

| Herramienta | Qué se manda | A quién |
|---|---|---|
| **Personajes IA** | Los mensajes del chat que van para un personaje (con el nombre de quien escribe), los de las donaciones y lo que digas por micrófono (pasado a texto en tu PC) | Google (Gemini) u OpenAI, según elijas. Con una clave gratis de Gemini, Google puede usar ese contenido para mejorar sus productos |
| **Voces en línea** del Texto a voz | El texto de cada mensaje que se lee | Microsoft |
| **Clipper → Buscar historias** | El texto de lo que se dijo en ese video, su título y el nombre del canal. El video no | Google (Gemini) u OpenAI, según elijas, con la misma salvedad de la clave gratis |
| **Clipper → subir a YouTube** | El video del clip | Tu canal de YouTube |
| **Donaciones de Streamlabs y StreamElements** | Tu token, para conectarse y recibir las donaciones | Streamlabs o StreamElements |
| **Comandos y moderación** | Las respuestas de los comandos, los mensajes automáticos y los baneos | Kick, con la cuenta que conectes (por el relay, si la conectaste así) |
| **Chat, alertas, emotes, Clipper** | El nombre del canal que leés | La app *lee* de Kick, Twitch, TikTok (la conexión la firma Euler Stream), YouTube y 7TV |
| **Bajadas que pedís vos** (voces, whisper.cpp, ffmpeg, motor de Live2D) | El pedido de descarga | GitHub, Hugging Face o Live2D |
| **Aviso de versión nueva** (se apaga en Ajustes → Versión) | Una consulta al abrir la app, sin datos tuyos | GitHub |

Para un canal con público conviene avisarlo en el panel del canal, por ejemplo: *«Este canal usa
personajes con IA: lo que les escribas puede mandarse a Google/OpenAI para que contesten»*.

## Lo que la app no hace

- No manda estadísticas de uso ni informes de errores.
- No guarda datos de pago de nadie.
- El servidor local escucha solo en tu PC (`127.0.0.1`): nadie de afuera puede leer el chat.

## Consultas

Abrí un issue en <https://github.com/TizianoBertinetti/streamer-hub/issues>, sin pegar claves ni datos de tu chat.
