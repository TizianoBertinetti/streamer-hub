# 🦭 Streamer Hub (MultiChat de Uplifto) - Project Status

**Ubicación:** `E:\Proyectos\Uplifto's stream utilities\streamer_hub`

## Arquitectura
- `streamer_hub.pyw` — app de escritorio (PySide6): la ventana principal. Crea los motores de cada
  herramienta, conecta sus señales y arma el índice, Inicio y la barra de estado. Las pestañas de cada
  herramienta están en su `*_ui.py` (`multichat_ui`, `videoshare_ui`, `tts_ui`, `alerts_ui`, `deck_ui`,
  `settings_ui`, `games_ui`, `emotes_ui`, `nowplaying_ui`, `community_ui`, `clipper_ui`, `casino_ui`).
- `hub_server.py` — base: rutas al backend, puertos (`tools.json`), cliente de Socket.IO y sus señales,
  y `ServerManager`, que lanza y vigila el servidor Node.
- `backend/server.js` — servidor Node: une los chats de Kick, TikTok, Twitch y YouTube y
  los emite por Socket.IO. Sirve las fuentes de navegador para OBS (`backend/public*/`). Escucha
  solo en `127.0.0.1` (nadie de la red puede usarlo). Los eventos de Kick que no son chat
  (subs, regalos, raids, follows, KICKs) los traduce `backend/kick_events.js`.
- `tts.py` + `tts_worker.ps1` — TTS con voces SAPI de Windows (64 y 32 bits).
- `videoshare.py` — cola de videos pedidos por chat (datos del video, límites por tipo, votos para saltar); se reproducen en `public_videoshare/`.
- `backend/tools.json` — herramientas con fuente de navegador; cada una tiene su puerto
  (editable en Ajustes → Puertos locales, guardado en `config.json` → `ports`).
  Checklist para sumar herramientas nuevas: `CLAUDE.md`.
- `hub_settings.py` — ajustes de la app en `hub_settings.json` (no versionado). `backup.py` los
  exporta e importa en un .zip junto con `config.json`, `emotes_cache.json` y los archivos propios de
  las alertas (Ajustes → Copia de seguridad).
- Repo privado: https://github.com/TizianoBertinetti/streamer-hub (rama `master`).
- `deck.py` + `deck_ui.py` — Control Deck estilo Stream Deck: hotkeys globales de Windows (ctypes + RegisterHotKey), cliente obs-websocket v5 (`obsws-python`), pánico/silenciar todo con memoria, automatizaciones por eventos de stream; las teclas se dibujan como las de un equipo.
- `chaos.py` — Chaos Mod de GTA SA: servidor WebSocket (QtWebSockets, `127.0.0.1:42069`) al que
  se conecta el mod `TrilogyChaosMod.SA.asi` (proyecto en `E:\Nuevos Proyectos\Grand Theft Auto San
  Andreas chaos mod kick integration`); reemplaza a su KickChaosGUI en C# con el mismo protocolo y
  cuenta votos de todas las plataformas. Efectos en `assets/chaos_effects.json`.
  Gravedad (duración) y frecuencia por efecto en `chaos_levels.py`, con cambios del streamer en
  `effect_overrides`; metaefectos de la app (se muestran en el juego con `effect__generic_empty`),
  sin repetidos por N rondas, modo proporcional y eventos del stream que encolan efectos.
- `community.py` + `community_ui.py` — Comunidad: encuestas y predicciones (el chat vota con el número;
  los mods las manejan con `!encuesta` / `!prediccion`), metas que avanzan con follows, subs, regalos,
  donaciones o bits, y rankings (chat, subs regalados, donaciones, bits, aciertos). Sin reloj propio:
  `tick()` cada segundo. Las metas y el ranking de siempre quedan en `hub_settings.json` → `community`.
  Overlay en `backend/public_community/` (una página por fuente).
- Clipper (sin fuente de OBS, todo en la app):
  - `clipper.py` — momentos: detector de picos de chat (mensajes con peso por risas, «clip», mayúsculas,
    contra el ritmo normal del canal), `!clip`, alertas, Chaos; corre el momento hacia atrás por el retraso
    del stream y une los que se pisan. Sin reloj propio: `tick()` cada segundo.
  - `clipper_sources.py` — `KickChannelSource`: cualquier canal de Kick con la API pública
    (`kick.com/api/v2/channels/<canal>` → `playback_url`), baja el HLS en pedazos de 2 s con su hora
    (`EXT-X-PROGRAM-DATE-TIME`) a un buffer en `%TEMP%\streamer_hub_clipper` (Kick solo deja ~30 s hacia
    atrás) y lee el chat por Pusher (`websocket-client`). `ObsSource`: replay buffer de OBS (guarda y recorta).
  - `clip_library.py` — clips, miniaturas y `clips.json` en `Videos\Streamer Hub\Clips` (o la carpeta
    elegida); exportaciones en `exportados`.
  - `clip_render.py` — ffmpeg: corte sin recodificar, miniaturas, formatos verticales (cámara arriba,
    fondo desenfocado, recorte) y exportar con el codificador de la placa (prueba NVENC/AMF/QSV; si no, x264).
  - `clip_subs.py` — subtítulos con faster-whisper (opcional, se instala desde la app; el audio se
    decodifica con ffmpeg) y el `.ass` con la palabra resaltada.
  - `clipper_ui.py` + `clip_widgets.py` — pestañas, línea de tiempo, selector de zonas y video (QVideoSink).
- Personajes IA (al estilo de los de DougDoug):
  - `aichar.py` — motor: a quién va cada mensaje (comando del personaje, `!ia` al principal, nombrarlo,
    uno al azar, alertas, micrófono), cola de a uno con prioridad para lo del streamer, memoria por
    personaje, limpieza de la respuesta y expresión elegida por la IA (`[feliz] ...`). La voz se graba a
    `backend/public_aichar/speech/*.wav` con un worker SAPI propio (`tts_worker.ps1` con `file`) y la
    reproduce el overlay, que mueve la boca con el volumen y avisa `aichar_done`. Imágenes y modelos
    Live2D copiados a `backend/public_aichar/chars/<id>/` (no versionado; entra en la copia de seguridad).
  - `aichar_llm.py` — Gemini (`generateContent`) u OpenAI (`chat/completions`, o un servicio compatible)
    con urllib; la clave va en `hub_settings.json` → `aichar`.
  - `aichar_mic.py` — micrófono con QtMultimedia a 16 kHz y faster-whisper (el mismo modelo que el
    Clipper, `clip_subs.whisper_model`): pulsar para hablar o siempre escuchando (corta por silencio).
  - `aichar_ui.py` — pestañas Panel, Personajes, IA y chat, Vista previa e Información.
  - Overlay en `backend/public_aichar/`: PNG (boca cerrada/abierta y rebote) o Live2D Cubism 3/4 con
    pixi-live2d-display (lo baja de internet la primera vez). `?char=<id>` muestra uno solo.
- `kickplays.py` — Kick Plays: comandos del chat → teclas (SendInput con scancodes), solo si la
  ventana activa es la del juego. Overlay en `backend/public_kickplays/`.
- `games_ui.py` — pestañas de la sección Juegos.
- `casino.py` + `casino_ui.py` — Casino del chat (pestaña de Juegos): tragamonedas, ruleta y blackjack
  sin puntos, una partida a la vez con cola. Overlay chico de esquina en `backend/public_casino/`.
- `emotes.py` + `emotes_ui.py` — Emotes: biblioteca de 7TV cargada desde links (set, usuario o emote) en
  `emotes_cache.json` (no versionado), servida en `/api/emotes` para el MultiChat; combos y lluvia de
  emotes detectados en la app y dibujados en `backend/public_emotes/`.
- `media.py` + `media_worker.ps1` + `nowplaying_ui.py` — Ahora suena: lee lo que se reproduce en Windows
  (sesiones multimedia: Spotify, navegador, etc.) con PowerShell, sin cuentas ni API. Overlay en
  `backend/public_nowplaying/`.
- `ui_theme.py` + `ui_kit.py` — sistema de diseño de la interfaz (estilo japonés de los 90):
  paletas clara/oscura, fuentes, hoja de estilos y componentes. Reglas en `CLAUDE.md`.

## Fuentes para OBS (puertos por defecto)
Los links viejos con `localhost` siguen andando en OBS; la app usa `127.0.0.1` porque en Windows
`localhost` prueba primero IPv6 y tarda unos 2 s en caer a IPv4.
- `http://127.0.0.1:3000/` — MultiChat (chat unificado).
- `http://127.0.0.1:3001/` — reproductor de VideoShare.
- `http://127.0.0.1:3002/` — overlay de Alertas (cola de eventos en pantalla).
- `http://127.0.0.1:3003/` — Kick Plays (comandos ejecutados y votación de la democracia).
- `http://127.0.0.1:3004/` — Emotes (combos y lluvia de emotes; pantalla completa).
- `http://127.0.0.1:3005/` — Ahora suena (tema que se reproduce; pantalla completa).
- `http://127.0.0.1:3006/` — Casino (mesa chica en una esquina; pantalla completa).
- `http://127.0.0.1:3007/` — Chaos Mod (barra centrada arriba o abajo con las tres opciones, como el mod original, y los efectos lanzados; pantalla completa).
- `http://127.0.0.1:3008/` — Comunidad: encuesta y predicción; `/goals.html` metas; `/leaderboard.html` ranking (pantalla completa; la esquina con `?pos=top-left`, `bottom-right`, etc.).
- `http://127.0.0.1:3009/` — Personajes IA (pantalla completa, con «Controlar el audio desde OBS»: la voz sale por acá); `?char=<id>` muestra un solo personaje.

## ✅ Hecho
- Chat unificado de 4 plataformas con badges, emotes de Kick y 7TV, alertas.
- El servidor arranca con la app, logs visibles en MultiChat → Panel (consola del servidor), limpieza de servidores huérfanos.
- TTS: comandos por voz, canjes de Kick, roles (todos / subs+vips+mods / mods), lista negra de usuarios, voz personal por usuario (!voz), comandos de moderación por chat (!ttsskip, !ttsclear, !ttspause, !ttsresume), lectura de alertas (stream_event), diccionario de pronunciación (replacements), límite por usuario en cola, cooldown, filtros, cola con omitir/pausa.
- VideoShare: YouTube/Shorts/TikTok (incluye links cortos), anti-spam, auto-avance en OBS.
- Un puerto local por herramienta, configurable desde Settings.
- Reintentos automáticos con backoff exponencial para TikTok y YouTube cuando el streamer está offline.
- Sanitización de HTML/XSS en mensajes y alertas de MultiChat (`public/script.js`).
- Herramienta Alertas (`public_alerts/`): overlay moderno con animaciones CSS, cola FIFO sin solapamiento, filtros por tipo (follow, sub, resub, gift, bits, raid) y plataforma, montos mínimos, sonido opcional, botón de prueba y sincronización en tiempo real vía Socket.IO y `/api/alerts-config`.
- Control Deck: panel estilo Stream Deck (grilla 4x3) con hotkeys globales de Windows (F1–F24 y combinaciones con Ctrl/Alt/Shift vía `RegisterHotKey`), detección de conflictos del sistema y duplicados internos, hotkey por defecto F10 = "Silenciar todo / restaurar" (panic que apaga TTS, Alertas y VideoShare recordando y restaurando el estado previo), toggles bidireccionalmente sincronizados entre el deck y las pantallas de cada herramienta, cliente obs-websocket v5 (`obsws-python`) con conexión asíncrona, reconexión con backoff e inspección de escenas/fuentes/audio, y editor de reglas de automatización por stream_event (tipo, plataforma, monto mínimo, acción y reversión tras X segundos).

- Rediseño de la interfaz (7/10/2026): estilo japonés de los 90 sobrio (papel washi, tinta sumi, sello bermellón; tema oscuro de laca negra), índice lateral numerado, encabezado por herramienta con pestañas, página de Inicio con estado general y fuentes para OBS, barra de estado con el estado del servidor, las plataformas y OBS. Se corrigieron de paso: la botonera del Deck no mostraba los nombres de los toggles, la luz ON/OFF se borraba al soltar el clic, el registro del Deck fallaba (faltaba `import time`) y podía tocarse desde otro hilo.
- Overlays de OBS con el mismo estilo (estilo compartido en `public_shared/overlay.css`, en `/shared/` de cada puerto): chat en tiras de laca con el filo del color de cada plataforma; VideoShare con rótulo "pedido por" sellado; alertas como tarjetas con sello propio por tipo (縁 follow, 祝 sub, 継 resub, 贈 regalo, 銭 bits, 援 raid, 報 otros), cifra destacada y animación de sellado. Se personalizan desde Alertas → Personalización (papel o laca, posición, firma del canal, sello y mensaje por tipo; se guarda en `hub_settings.json` → `alerts`).
- Sección Juegos (8/10/2026): Chaos Mod de GTA SA integrado (rondas de votación, votos de las 4 plataformas o del mod, fuego rápido por canje, lista de efectos con búsqueda y lanzamiento manual, revisión del .toml del mod) y Kick Plays (anarquía/democracia, presets GTA SA / mGBA / WASD, protección por ventana activa, overlay). Acciones nuevas en el Control Deck: Kick Plays on/off, Chaos iniciar/detener y fuego rápido.
- Chaos Mod, reglas (8/10/2026): duración según la gravedad del efecto (suave 60 s, normal 45, fuerte 30, extremo 20), frecuencia común/raro/muy raro, efectos que no se repiten por 4 rondas, ganador por mayoría o proporcional, metaefectos (votos ocultos, gana el menos votado, doble caos, votación relámpago, triple caos) y subs/donaciones/raids que lanzan efectos o el fuego rápido. Pestaña nueva *Reglas*; *Efectos* pasa a tabla con gravedad, duración y frecuencia editables.
- Chaos Mod, pantalla (8/10/2026): overlay de OBS propio (puerto 3007, barra centrada como el mod original: opciones numeradas con sello de gravedad 軽中重極 / 変 para metaefectos, votos, tiempo, reglas de la ronda y aviso de cada efecto lanzado); interruptor para dibujar o no la votación en el juego (sin descripción el mod no la dibuja; con votos ocultos manda -1 y el mod muestra «?%»); opciones numeradas «1. Efecto» en el juego y gravedad en el subtexto. Pestaña *Pantalla* con el archivo del mod: ChatroomId (con el del canal que encontró el MultiChat, `platform_status.kickChatroomId`) y opciones de dibujo del .toml (barra de arriba, votación arriba, arcoíris).
- Limpieza (8/10/2026): se quitaron el panel y la terminal del navegador (`dashboard.html`, `terminal.html`, que repetían la app), los .bat viejos del MultiChat suelto, scripts de prueba de Kick, HANDOFF.md y lo que quedó de empaquetar con pkg (a `_archive/limpieza_20261008/`). OBS ahora se reconecta solo (el reintento se agenda en el hilo de la interfaz) y nota si OBS se cierra en medio del stream; el servidor escucha solo en 127.0.0.1.

- VideoShare (8/10/2026): antes de encolar busca título y duración (YouTube desde la página del video, sin API key; TikTok por oEmbed) y clasifica en cortos / música / videos; cada tipo se reproduce entero o recortado (el corte lo hace el reproductor, con bajada de volumen). Duración máxima, rechazo de directos y de videos no embebibles, `?t=` respetado, quién puede pedir, cooldown, pausa entre videos, `!skip` por votos (mods al instante, el que pidió el suyo), usuarios y palabras bloqueadas, rótulo con título (siempre / al empezar / nunca), volumen, pausa, ordenar y vaciar la cola, agregar a mano. Pestaña nueva VideoShare → Configuración; acción del Deck "Pausar / Reanudar".

- Emotes y Ahora suena (8/10/2026): sección Emotes con carga de links de 7TV (los emotes se usan
  en el MultiChat, que deja de tener el set fijo), emotes propios de Twitch y YouTube en cada mensaje
  (`nativeEmotes`), combos (×N por usuarios distintos) y lluvia de emotes; sección Ahora suena (fijo,
  al cambiar de tema o con `!cancion`, portada, progreso, VideoShare). Acciones del Deck nuevas.

- Casino (8/10/2026): `!slots`, `!ruleta <apuesta>` (ronda abierta unos segundos, gira una vez
  para todos), `!bj` + `!pedir`/`!plantarse` contra la banca. Sin puntos: solo se muestra quién gana
  (ranking de la sesión en la app). Símbolos del tragamonedas en kanji o con los emotes del canal.

- Alertas personalizables (9/10/2026): pestaña Personalización (`alerts_ui.py`) con tarjeta
  (papel/laca, animación, posición, tamaño, firma, pie) y editor por tipo (mostrar, sello, color,
  mensaje con {user} {amount} {platform} {message}, sonido e imagen/GIF propios copiados a
  `public_alerts/custom/`, duración, mínimo) con vista previa en vivo. Tipo nuevo "donation"
  (Super Chat/Sticker con su moneda). El servidor arma todas las alertas en `emitAlert` (overlay +
  aviso en el chat con su tipo), suma el mensaje del usuario (resub, cheer, Super Chat) y junta
  los regalos masivos de Twitch en una sola alerta.
- Sin nombres de canal fijos en el código: menciones del MultiChat y de la terminal desde
  "Resaltar menciones de" (vacío = nombres de las cuentas); emotes de la terminal desde /api/emotes.

- Comunidad (9/10/2026): herramienta nueva con encuestas, predicciones (sin puntos: quien acierta suma
  en el ranking de videntes), metas y rankings; puerto 3008 con tres fuentes de OBS. Con el Chaos
  votando, los números del chat son del Chaos y la encuesta acepta `!1`, `!2`… o el texto de la opción.
- Chaos Mod, efectos argentinos (9/10/2026): Inflación, Dólar Blue, Corte de Luz, Piquete, ¡Llegó el
  Colectivo! y Un Matecito, en `src/gtasa/effects/custom/argentina/` del mod (hay que copiar el
  `.asi` nuevo a la carpeta del juego) y en `assets/chaos_effects.json`.

- Clipper (9/10/2026): herramienta nueva. Vigila canales de Kick (o tu stream con el replay buffer de
  OBS), corta solo con los picos de chat, `!clip`, regalos/raids o a mano (también desde el Deck), y
  edita: recorte, vertical 9:16, título y subtítulos automáticos. Probado en vivo con xQc y Spreen.
  El índice lateral bajó a 34 px por entrada para que entren 12 herramientas a 680 px de alto.

- Código ordenado (9/10/2026): `streamer_hub.pyw` bajó de 2.564 a ~760 líneas. Las pestañas de
  MultiChat, VideoShare, TTS, Alertas, Control Deck y Ajustes pasaron a su `*_ui.py` y la base a
  `hub_server.py`, sin cambios de comportamiento (capturas de las 43 pestañas idénticas antes y después).

- Personajes IA (20/10/2026): herramienta nueva. Personajes con personalidad, voz SAPI y apariencia
  propia (PNG con boca abierta y expresiones, o Live2D) que contestan al chat, al micrófono (faster-whisper)
  y a las alertas con Gemini u OpenAI, en un overlay de OBS con globo y boca sincronizada con la voz.
  Acciones del Deck: on/off, pulsar para hablar y callar.

## 🐛 Pendiente / ideas
- Personajes IA: probar en Windows la voz a .wav con SAPI y un modelo Live2D real (acá solo se probó el
  overlay PNG en Chromium y la carga fallida de Live2D sin internet). Ideas: que dos personajes charlen
  entre ellos, voces de ElevenLabs o similares, y leerle al personaje el contexto del juego.
- Clipper: subir los clips solos (YouTube Data API: ~100 subidas por día; TikTok exige auditoría para
  publicar en público), resumen al final del stream desde la grabación completa, ranking de clips por
  puntaje y el volumen del audio como señal extra. La fuente "Mi stream" se probó con un OBS simulado:
  falta probarla con OBS real y el replay buffer encendido.
- Kick y YouTube (eventos):
  - YouTube emite Super Chat/Stickers y Membresías mediante `youtube-chat`; follows/subscriptores comunes y raids no son expuestos por el live chat.
  - Kick (8/10/2026): subs, resubs, subs regaladas, raids/hosts, follows y KICKs se leen del Pusher público (`chatrooms.<id>.v2`, `channel.<id>`, `channel_<id>`) en `backend/kick_events.js`. Kick no los documenta: nombres y campos salen de librerías de la comunidad y falta confirmarlos en un stream real. Los eventos que no se reconocen se anotan en el registro del servidor como «[Kick] Evento sin manejar»; `backend/tools/kick-spy.js` muestra todo lo que llega.
