# Qué datos guarda Streamer Hub y a dónde van

Streamer Hub corre en la PC del streamer. No tiene servidores propios ni cuentas: nada se manda a
Uplifto. Pero sí guarda datos de **tus espectadores** en tu PC y, si usás ciertas herramientas, manda
parte del chat a servicios de terceros. Esto es lo que conviene saber (y contarle a tu comunidad).

> Esto es una descripción de cómo funciona la app, no asesoramiento legal.

## Lo que queda en tu PC

Todo está en `%APPDATA%\Streamer Hub\rust` (Ajustes muestra la carpeta y la abre).

| Qué | Dónde | Cuánto tiempo | Cómo se borra |
|---|---|---|---|
| Últimos mensajes del chat (usuario, plataforma, texto) | Solo en memoria | Los de los últimos minutos que elijas en Chat → Panel, hasta cerrar la app | Cerrando la app |
| Puntos del canal de cada espectador (`plataforma:usuario` y su saldo) | `points.json` | Hasta que los pongas en cero | Puntos del chat → «Poner todo en cero», o borrando el archivo |
| Follows que sumaron al Extensible | `subathon.json` | Hasta que empieces un extensible nuevo | Extensible → Empezar o Reiniciar |
| Clips del Clipper, con los mensajes del chat de ese momento | Carpeta de clips (Clipper → Preferencias), índice `clips.json` | Hasta que borres el clip | Clipper → Clips → Borrar |
| Resumen del directo (quiénes escribieron más, eventos) | Solo en memoria; en un archivo si tocás «Guardar…» | Hasta cerrar la app | — |
| Registro de la app (errores; puede incluir nombres de usuario) | `logs/streamer_hub.log` | Rota al pasar 1 MB (queda la sesión anterior en `.1`) | Borrando la carpeta `logs/` |
| Tus cuentas y claves (Kick, YouTube, Streamlabs, OBS, IA) | `hub_settings.json` y `kick_account.json`, cifradas con tu usuario de Windows | Hasta que las desconectes | Desde cada herramienta |

La **copia de seguridad** (Ajustes → Copia de seguridad) incluye `points.json`: si la compartís, van
los puntos de tus espectadores. Nunca incluye tus claves.

## Lo que sale de tu PC (solo si usás esa herramienta)

| Herramienta | Qué se manda | A quién |
|---|---|---|
| **Personajes IA** | Los mensajes del chat que van para un personaje (con el nombre de quien escribe), los de las donaciones y lo que digas por micrófono (pasado a texto en tu PC) | Google (Gemini) u OpenAI, según elijas. Con una clave gratis de Gemini, Google puede usar ese contenido para mejorar sus productos |
| **Voces en línea** del Texto a voz | El texto de cada mensaje que se lee | Microsoft |
| **Clipper → subir a YouTube** | El video del clip | Tu canal de YouTube |
| **Comandos y moderación** | Las respuestas de los comandos, los mensajes automáticos y los baneos | Kick, con la cuenta que conectes |
| **Chat, alertas, emotes, Clipper** | Nada de tus espectadores: la app *lee* de Kick, Twitch, TikTok, YouTube y 7TV | — |

Para un canal con público conviene avisarlo en el panel del canal, por ejemplo: *«Este canal usa
personajes con IA: lo que les escribas puede mandarse a Google/OpenAI para que contesten»*.

## Lo que la app no hace

- No manda nada a Uplifto ni a ningún servidor propio.
- No guarda direcciones IP ni datos de pago de nadie.
- El servidor local escucha solo en tu PC (`127.0.0.1`): nadie de afuera puede leer el chat.
