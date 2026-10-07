# Handoff — Streamer Hub

*Última actualización: 6 de octubre de 2026*

Para retomar el proyecto. Leer junto con:
- [CLAUDE.md](CLAUDE.md): convenciones y checklist para herramientas nuevas.
- [backend/project_status.md](backend/project_status.md): arquitectura y pendientes.

## Qué es

App de escritorio (PySide6, `streamer_hub.pyw`) para streamers. Hace dos cosas:
- **Lanza y vigila el servidor Node** (`backend/server.js`). El servidor junta el chat de Kick, TikTok, Twitch y YouTube y sirve las fuentes de navegador para OBS.
- **Maneja las herramientas:** MultiChat, VideoShare y TTS.

**Cómo arrancar:**
```
py streamer_hub.pyw
```
La app levanta Node sola. Las dependencias se instalan con `requirements.txt` y con `npm install` en `backend/`.

## Estado (git, rama local, sin remoto)

| Commit | Qué hizo |
|---|---|
| c9a0b60 | Estado inicial |
| 04e21d6 | Se quitó puppeteer (no se usaba) |
| ed3d97f | El servidor Node se maneja de forma robusta desde la app: arranque, logs y limpieza de servidores huérfanos |
| 5b724e9 | TTS con voces SAPI de Windows (`tts.py` + `tts_worker.ps1`, 64 y 32 bits) |
| 33cb2e5 | VideoShare como fuente de navegador para OBS |
| c491220 | Un puerto local por herramienta, configurable en Settings → Puertos Locales |

### ⚠️ Cambios sin commitear

Estos cambios no son de esta sesión: los hicieron los scripts `patch2.py` y `patch_darkmode.py`.
- **`hub_settings.py`:** suma `kick_profile` y `dark_mode` a `DEFAULTS`.
- **`streamer_hub.pyw`:** guarda y restaura el perfil de Kick y el modo oscuro, dos ítems de la lista de pendientes. Hay que probarlo y commitearlo.
- **`patch2.py` y `patch_darkmode.py`:** son scripts de un solo uso. Se pueden borrar después de commitear.
- **`backend/config.json`:** la app ya migró el `"port"` viejo a `"ports": {"multichat": 3000}`. El cambio es esperado.

## Arquitectura de puertos (lo último que se hizo)

- **`backend/tools.json`:** registro de herramientas con fuente de navegador. Lo leen tanto `server.js` como la app.
  - MultiChat usa el puerto 3000, con archivos en `backend/public/`.
  - VideoShare usa el 3001, con archivos en `backend/public_videoshare/`.
- **`config.json` → `ports`:** puerto elegido para cada herramienta. Si no hay ninguno, se usa el `defaultPort`.
- **`server.js`:** levanta un servidor express + Socket.IO por herramienta.
  - `io.emit` reenvía a todos los puertos.
  - Los handlers de socket están en `onSocketConnection`.
  - Si dos herramientas tienen el mismo puerto, o si un puerto está ocupado, corta con un mensaje claro.
- **App:**
  - Para las URLs se usan `tool_url(id, path)` y `obs_url(id)`, nunca `localhost:3000` fijo.
  - `sio.connect(lambda: tool_url("multichat"))` hace que la reconexión tome el puerto nuevo.
  - En Settings se valida que no haya puertos duplicados ni ocupados, se guarda y se reinicia el servidor.
- **Fuentes para OBS:** `http://localhost:3000/` (chat) y `http://localhost:3001/` (VideoShare).
- **Prueba:** se probó todo sin interfaz: eventos entre puertos, validaciones, y cambio de puertos con vuelta a los predeterminados.

## Gotchas
- **`streamer_hub.pyw` tiene finales de línea CRLF.** Para editarlo con un script: normalizar a `\n`, reemplazar y volver a escribir con `\r\n`.
- **Ajustes de la app en `hub_settings.json`**, nunca en `config.json`, porque Node reescribe config.json con lo que tiene en memoria.
- **La consola de Windows usa cp1252.** Para imprimir emojis desde Python: `PYTHONIOENCODING=utf-8`.
- **Para probar la app sin interfaz:** usar `QT_QPA_PLATFORM=offscreen`, cargar el `.pyw` con `SourceFileLoader` y agregar `sys.path.insert(0, ROOT)`. Hacer backup de `config.json` antes de probar.

## Pendientes conocidos (ver project_status.md)
- **XSS en el chat:** `public/script.js` inserta `username`, `title` y `color` con innerHTML sin escaparlos. Es la prioridad.
- **TikTok y YouTube** no reintentan la conexión si el streamer todavía no está en vivo.
- **Texto fijo en `public/script.js`:** la mención a "julkarr" y el ID del set de 7TV. Pasarlos a config.
- **Botones `-` y `X` de las ventanas retro:** no hacen nada.
- **`dashboard.html` y `terminal.html`:** decidir si se mantienen, porque duplican la app.
- **Interfaz de red:** el servidor escucha en todas las interfaces. Evaluar limitarlo a 127.0.0.1.

## TTS con voces custom (en discusión, nada implementado)

El usuario quiere voces custom estilo Botrix: un TTS común no le alcanza. Lo puso en pausa y después preguntó por Gemini.

- **Máquina:** Ryzen 5 5600G con gráfica integrada AMD y 28 GB de RAM, sin NVIDIA. Por eso los modelos locales (Chatterbox, XTTS) quedan descartados por ahora.
- **Opción preferida: Gemini TTS.** Modelos `gemini-3.8-flash-tts` y `gemini-3.8-flash-lite-tts`.
  - **Diseño de voz:** `POST /v1beta/voices` con `type: "prompted"` y una descripción. Devuelve un id `voice_…` y un audio de muestra.
  - **Clonación:** `type: "replicated"` con `reference_audio` en base64.
    - Con `store: true` devuelve un id `voice_…`: máximo 200 por proyecto, vencen al año.
    - Sin `store` devuelve una clave `voicekey_…` que dura 7 días.
  - **Síntesis:** `interactions.create` con `speech_config: [{voice: "voice_…"}]`. Admite un estilo (`speech_metadata.style`) y etiquetas como `<sigh>` o `<pause>`. Normalmente devuelve WAV; en streaming, PCM de 24 kHz y 16 bits.
  - **Costo:** USD 9 por millón de tokens de audio (unos 1,35 centavos por minuto) hasta fin de 2026; se duplica en 2027.
  - **Capa gratis:** existe, pero Google usa ese contenido para entrenar.
- **Alternativas:** Fish Audio en la nube (USD 15 por millón de bytes, voces de la comunidad) o ElevenLabs.
- **Diseño propuesto:**
  - Un panel "Voces Custom": crear una voz por descripción o por audio, escuchar la muestra y asignarle un `!comando`.
  - Guardar el `voice_id` en hub_settings, junto con la descripción o el audio original para poder recrear la voz cuando venza.
  - Reproducir el audio en una fuente de OBS en el puerto 3002, siguiendo el checklist de CLAUDE.md.
  - Generar el mensaje siguiente mientras suena el actual.
  - SAPI como respaldo si falla el proveedor.
  - Proveedor intercambiable: Gemini, Fish o local.
- **Siguiente paso sugerido:** que el usuario pruebe el diseño de voces en Google AI Studio para ver si la calidad en español le sirve. Esperar su confirmación antes de programar.

## Otras ideas propuestas (sin elegir)

Overlay de mensaje destacado, contador de espectadores combinado, sorteos, alertas unificadas, encuestas multiplataforma, metas del stream, control de OBS, puntos y niveles, bot que responde en el chat.
