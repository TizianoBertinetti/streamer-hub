# 🦭 Streamer Hub (de Uplifto) - Project Status

**Ubicación:** `E:\Proyectos\Uplifto's stream utilities\streamer_hub`

## Arquitectura
Todo el código Python menos `streamer_hub.pyw` está en `app/` (los nombres de abajo son de esa carpeta).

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
  **RDR2** (15/10/2026): mismo motor con `GameProfile` (`GAMES` en `chaos.py`, se elige en la pestaña
  Chaos Mod). El mod es un fork GPL-3 de ChaosModRDR (clixff) en `../mods/ChaosModRDR` (ver su
  `PROTOCOL.md`): abre el servidor en `127.0.0.1:9149` y la app se conecta con `ChaosClient`; habla el
  mismo protocolo que el de GTA SA (`time`/`votes`/`effect`) más `hello`/`status`/`viewer_name`.
  185 efectos en `assets/chaos_effects_rdr2.json` (nombre, categoría, gravedad y frecuencia propios;
  se regenera con `mods/ChaosModRDR/tools`). El .asi compilado va en `assets/mods/rdr2` y
  `chaos_rdr2.py` lo instala en la carpeta del juego. Ajustes propios de RDR2 en `chaos.rdr2`.
- `subathon.py` + `subathon_ui.py` — Extensible: contador que arranca con un tiempo base y que alargan follows
  (una vez por persona en cada extensible), subs, subs regaladas, raids y canjes de Kick por título. Corre
  con el reloj de la PC; el estado y los follows que ya sumaron van en `subathon.json`. Overlay en
  `backend/public_subathon/` (cuenta hasta `ends_at`).
- `community.py` + `community_ui.py` — Votaciones y metas: encuestas y predicciones (el chat vota con el número;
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
  - `clip_vod.py` — VODs de Kick: mide el chat de todo el stream por muestras (el historial
    `api/v2/channels/<id>/messages?start_time=` da 5 s o 25 mensajes por pedido; 8 pedidos a la vez),
    elige los picos contra la mediana de ±10 min, lee entero el chat de cada pico y baja solo los
    pedazos de video (10 s, con su hora) de esos momentos. A la vez escucha todo el audio (versión de
    160p) y junta los picos de chat y de voz: "Todos los momentos fuertes" corta cada uno con puntaje ≥ 4
    (el chat a 4 veces lo normal, un grito de +12 dB o los dos juntos), sin número fijo.
  - `clip_audio.py` — picos en la voz: volumen de la banda de la voz (250–3500 Hz) cada 0,5 s con
    ffmpeg (astats). Un pico es +12 dB sobre la mediana de todo el stream (no la de los minutos de
    alrededor: en 12 h de Spreen eso casi no anticipaba reacciones del chat; lo más fuerte del stream
    entero sí, 3 veces más que al azar). En vivo, `VoiceDetector` con un histograma de todo lo escuchado.
  - `clip_export.py` — exportar en cola (en un hilo): lo editado o lo de por defecto, transcribe si
    falta y sube a YouTube. El editor y la pestaña Clips usan la misma cola.
  - `youtube_upload.py` — YouTube Data API v3 sin librerías: OAuth de app de escritorio (PKCE y
    servidor local de un solo uso), subida reanudable en pedazos. La cuenta va en
    `%APPDATA%\Streamer Hub\youtube.json`, fuera de los ajustes y de las copias.
  - `clipper_ui.py` + `clip_widgets.py` — pestañas, línea de tiempo, selector de zonas y video (QVideoSink).
- `kickplays.py` — Kick Plays: comandos del chat → teclas (SendInput con scancodes), solo si la
  ventana activa es la del juego. Overlay en `backend/public_kickplays/`.
- `games_ui.py` — pestañas de Chaos Mod y la página de Kick Plays.
- `casino.py` + `casino_ui.py` — Casino del chat (pestaña de Puntos del chat): tragamonedas, ruleta y blackjack
  sin puntos, una partida a la vez con cola. Overlay chico de esquina en `backend/public_casino/`.
- `emotes.py` + `emotes_ui.py` — Emotes: biblioteca de 7TV cargada desde links (set, usuario o emote) en
  `emotes_cache.json` (no versionado), servida en `/api/emotes` para el MultiChat; combos y lluvia de
  emotes detectados en la app y dibujados en `backend/public_emotes/`.
- `media.py` + `media_worker.ps1` + `nowplaying_ui.py` — Ahora suena: lee lo que se reproduce en Windows
  (sesiones multimedia: Spotify, navegador, etc.) con PowerShell, sin cuentas ni API. Overlay en
  `backend/public_nowplaying/`.
- `ui_theme.py` + `ui_kit.py` — envoltorios del paquete `uplifto-ui` (sistema de diseño común a las
  apps de Uplifto: paletas clara/oscura, fuentes, hoja de estilos y componentes) con lo propio de
  Streamer Hub (sello y estilos extra). Reglas en `CLAUDE.md`.

- Personajes IA (al estilo de los de DougDoug), en *En vivo*:
  - `aichar.py` — motor: a quién va cada mensaje (comando del personaje, `!ia` al principal, nombrarlo,
    uno al azar, la escucha del chat cada N segundos, alertas, micrófono), cola de a uno con prioridad
    para lo del streamer, memoria por personaje, limpieza de la respuesta y expresión elegida por la IA
    (`[feliz] ...`). La voz se graba a `backend/public_aichar/speech/` (.wav con un worker SAPI propio,
    `tts_worker.ps1` con `file`; las neuronales y en línea con `tts_neural`/`tts_online`, .mp3 estas) y la
    reproduce el overlay, que mueve la boca con el volumen y avisa `aichar_done`; con una salida de audio
    elegida suena desde la app (`VoicePlayer`) y el overlay va mudo. Con `only_talking` el personaje
    aparece solo mientras habla. Imágenes y modelos
    Live2D copiados a `backend/public_aichar/chars/<id>/` (no versionado; entra en la copia de seguridad).
  - `aichar_llm.py` — Gemini 3 (`generateContent`; 3.8 Flash, 3.5 Flash-Lite o 3.1 Pro, con `thinkingLevel: low`;
    un modelo 2.x viejo de los ajustes pasa solo a 3.8 Flash) u OpenAI (`chat/completions`, o un servicio compatible)
    con urllib. Las claves van en `hub_settings.json` → `aichar`, cifradas con DPAPI (`SECRET_KEYS`), y
    no entran en la copia de seguridad.
  - `aichar_mic.py` — micrófono con QtMultimedia a 16 kHz y faster-whisper (el mismo modelo que el
    Clipper, `clip_subs.whisper_model`): pulsar para hablar o siempre escuchando (corta por silencio).
  - `aichar_ui.py` — pestañas Panel, Personajes e IA y chat; ayuda y vista previa en el encabezado.
  - Overlay en `backend/public_aichar/`: PNG (boca cerrada/abierta y rebote) o Live2D Cubism 3/4 con
    pixi-live2d-display (lo baja de internet la primera vez). `?char=<id>` muestra uno solo.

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
- `http://127.0.0.1:3008/` — Votaciones y metas: encuesta y predicción; `/goals.html` metas; `/leaderboard.html` ranking; `/all.html` todo junto (pantalla completa; el lugar de cada cosa se elige en Votaciones y metas → Pantalla).
- `http://127.0.0.1:3009/` — Extensible (contador del subathon con el último tiempo sumado; pantalla completa, el lugar se elige en Extensible → Pantalla).
- `http://127.0.0.1:3010/` — Personajes IA (pantalla completa, con «Controlar el audio desde OBS»: la voz sale por acá); `?char=<id>` muestra un solo personaje.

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

- Clipper, VODs y YouTube (9/10/2026): pestaña VODs (un VOD de Spreen de 1,6 h dio 5 clips en 2 min;
  uno de 10 h tarda unos 6 min en medirse), exportar varios clips de una vez (transcribe solo) y subir a
  YouTube Shorts (100 subidas por día; probado contra un servidor falso: falta una cuenta real).
- Clipper, picos en la voz (9/10/2026): en vivo (canales de Kick) y en VODs, junto con el chat. Los VODs
  sacan todos los momentos fuertes en vez de un número fijo (12 h de Spreen: 126 clips en 20 min).

- Diagnóstico y reparto (12/10/2026): Kick reintenta solo; el motivo por el que no conecta cada
  plataforma va en `platform_status.errors` y se ve en Inicio y MultiChat; Inicio → Requisitos
  (`requirements_check.py`); registro en `logs/streamer_hub.log` (`hub_log.py`); ventana de primeros
  pasos (`welcome_ui.py`); aviso de versión (`update_check.py` + archivo `VERSION`, apagado hasta
  cargar `UPDATE_URL` con una dirección pública); `tools/empaquetar.py` arma el zip para repartir, con
  un instalador que trae Python, Node.js y ffmpeg con winget si faltan.
- Editor del Clipper (12/10/2026): el recorte vertical tiene su zona y acerca a lo marcado; las zonas
  se mueven y se estiran; el reproductor arma en vivo el video como va a salir (`layout_parts`);
  tamaño y altura de subtítulos y título; atajos de teclado; quitar tramos del medio (`cuts`);
  volumen parejo y entrada/salida suave del sonido; la exportación lleva el nombre del clip.
- Escribir y moderar en Kick (12/10/2026): `kick_api.py` (API oficial, OAuth con PKCE; la cuenta va en
  `%APPDATA%\Streamer Hub\kick.json`) y `chat_mod_ui.py` (MultiChat → Escribir y moderar): mandar
  mensajes, suspender, banear y quitar el ban. Probado contra un Kick falso: falta una app real de Kick.
- Resumen del stream (12/10/2026): `stream_summary.py` + `summary_ui.py` (Comunidad → Resumen):
  mensajes, personas, pico del chat, eventos, los que más escribieron y clips, para copiar o guardar.

- Alertas importadas (12/10/2026): `alert_sources.py` + `alert_sources_ui.py` (Alertas → Importar).
  Donaciones de Streamlabs (Socket API, Engine.IO 3 a mano) y propinas de StreamElements (Astro,
  tema `channel.tips`) entran por `external_stream_event` como alertas de tipo donación. Los tokens
  van en `%APPDATA%\Streamer Hub\alert_sources.json`. Probado con conexiones simuladas: falta una
  cuenta real de cada una.

- Pedidos de canciones (13/10/2026): VideoShare → Canciones (`songs_ui.py`). Es otro `VideoShareManager`
  con `channel="music"` y la sección `songs` de los ajustes: `!sr <nombre o link>` (el nombre se busca en
  YouTube sin API key), cola aparte y `!next`. La página de VideoShare lo reproduce fuera de la pantalla
  con un rótulo, y lo pausa mientras hay un video. Los eventos `videoshare_*` llevan `channel`.
  La página se pasa sola de `127.0.0.1` a `localhost`: YouTube rechaza (error 150) la música con
  derechos en páginas abiertas por IP. server.js ahora reenvía `vertical` y `aspect` (antes los
  descartaba y los TikTok salían a pantalla entera).
- Voces en línea del TTS (13/10/2026): `tts_online.py` + `tts_online_ui.py`. Las de Streamlabs (Polly, sin
  instalar nada) y las «Neural» de Microsoft Edge (paquete opcional `edge-tts`, con un botón). Sin
  cuenta; el texto viaja al servicio, así que se agregan a mano (`tts.online_voices`). `OnlineWorker`
  hereda de `NeuralWorker` y solo cambia cómo arma el audio.
- Voces neuronales del TTS (12/10/2026): `tts_neural.py` + `tts_neural_ui.py`. Piper (opcional, se
  instala desde la app) como un worker más del motor: las voces bajadas (a `%APPDATA%/Streamer Hub/voces`)
  aparecen en la lista con las de Windows. Probado con la voz argentina.
- Puntos y sorteos (12/10/2026): `points.py` (saldos en `points.json`, que entra en la copia; se ganan
  por chatear, seguir, suscribirse, regalar, raids y predicciones; `!puntos` y `!dar`; el casino puede
  cobrar y pagar en puntos) y `giveaway.py` (palabra clave, solo subs, más chances para subs, entrada en
  puntos). Pantallas en `rewards_ui.py` (Comunidad → Sorteos y Puntos). Las respuestas en el chat salen
  por `say_in_chat`, que usa la cuenta de Kick de «Escribir y moderar».

- Ajustes, MultiChat, VideoShare y Deck (12/10/2026):
  - Ajustes → Inicio y bandeja: abrir con Windows (`startup.py`, clave Run del usuario, con
    `--minimized`), arrancar minimizada y, al minimizar, ir a la bandeja.
  - MultiChat → «Qué se ve en el chat»: ocultar comandos, usuarios y palabras (solo en pantalla; va en
    `config.json` → `chatFilters` por `/api/chat-filters`, sin reconectar) y mensajes anteriores al
    abrir el chat fuera de OBS (`backend/chat_history.json`, evento `chat_history`).
  - VideoShare: con TikTok y Shorts el reproductor toma la forma 9:16 (centro, izquierda o derecha;
    `vertical_fit`), en vez de ocupar toda la pantalla con franjas.
  - Control Deck: 3 páginas de 12 teclas, hasta 3 pasos encadenados por tecla con espera (`then`,
    `ACTION_PARAMS`) y la acción «Chat: Escribir un mensaje (Kick)».

- Comunidad, lugares (12/10/2026): Comunidad → Pantalla → «Dónde aparece cada cosa». Encuesta, predicción,
  metas y ranking tienen cada uno su zona (9 lugares), márgenes y tamaño (`community.layout`, viaja en
  `community_state.layout`). Fuente nueva `/all.html` con todo junto. `?pos=` en el link sigue mandando.

- Índice reorganizado (20/10/2026): la app se llama Streamer Hub. El índice lateral va por secciones según
  cuándo se usa cada herramienta: *En vivo* (Chat, TTS, Control Deck), *En pantalla* (Alertas, VideoShare,
  Emotes, Ahora suena, Votaciones y metas), *El chat juega* (Chaos Mod, Kick Plays, Puntos del chat) y
  *Después del directo* (Clipper, Resumen); Ajustes queda fijo abajo y el resto scrollea si la ventana es
  baja. Juegos se partió en Chaos Mod y Kick Plays; Comunidad en Votaciones y metas, Puntos del chat
  (Puntos, Casino y Sorteos) y Resumen. Las pestañas «Información» pasaron a un botón «Ayuda» y las
  «Vista previa» de Alertas, Emotes y Ahora suena a un panel lateral (`ToolPage(help=, side=)`; si no
  entra, la ventana se ensancha). La pestaña Ajustes del Clipper se llama Preferencias. Inicio agrupa las
  tarjetas por sección y los links para OBS pasaron a Ajustes → Puertos y fuentes para OBS.

- Extensible (20/10/2026): herramienta nueva en *En pantalla* (puerto 3009). Tiempo base, segundos por follow,
  sub/resub, sub regalada, raid (+ por espectador) y por canje de puntos de Kick, tope opcional, pausa y
  ajuste a mano. Los follows repetidos (dejar de seguir y volver) no suman. Teclas del Deck: pausar/reanudar
  y +5 min. En TikTok los regalos no cuentan como subs regaladas.

- Seguridad para publicar (20/10/2026, auditoría C-03/04/05/08/09/15): las claves (contraseña de OBS en
  hub_settings.json; kick.json, youtube.json y alert_sources.json en %APPDATA%) se guardan cifradas con DPAPI
  (`app/secret_store.py`; los archivos viejos en claro se leen y se cifran al guardar). La copia de seguridad
  ya no lleva la contraseña de OBS y al importar se conserva la de la PC. `tools/empaquetar.py` arma el zip
  por lista blanca. `POST /api/config` solo acepta los datos de conexión como textos cortos
  (`backend/config_schema.js`). Kick Plays compara también el ejecutable de la ventana y nunca manda teclas
  a un navegador. Los registros llevan marcas ○ △ × ＋ ※ en vez de emojis (test que lo controla).
- Instalador de Windows (20/10/2026, auditoría 2.6): `tools/armar_instalador.py` + `installer/streamer_hub.iss`
  (Inno Setup) arman `Streamer Hub <versión> - Instalar.exe` (unos pocos MB). No trae Python ni Node: el usuario
  los instala (pantalla «Antes de instalar», `installer/antes_de_instalar.txt`, que queda como LEEME.txt). Si falta
  Python 3.10+ avisa y no sigue; si falta Node, avisa. Al instalar crea `.venv` con el Python de la PC e instala
  `requirements-lock.txt` (versiones exactas); los paquetes de Node van adentro (`npm ci`). Por usuario, sin
  administrador, en %LocalAppData%\Programs\Streamer Hub, con desinstalador; al actualizar no pisa
  `backend/config.json`. ffmpeg es opcional (winget desde el instalador). El CI (`.github/workflows/instalador.yml`)
  lo arma, lo instala en silencio, prueba el .venv y los paquetes de Node, y lo sube como artefacto. Falta: firma
  de código (certificado) y cargar `UPDATE_URL`. El .zip de `tools/empaquetar.py` queda como alternativa.

- Personajes IA (21/10/2026): herramienta nueva en *En vivo* (puerto 3010), portada de la rama
  `personajes-ia` (PR #2) a la estructura `app/`. Personajes con personalidad, voz SAPI y apariencia propia
  (PNG con boca abierta y expresiones, o Live2D) que contestan al chat, al micrófono (faster-whisper) y a
  las alertas con Gemini u OpenAI, en un overlay de OBS con globo y boca sincronizada con la voz. Acciones
  del Deck: on/off, pulsar para hablar y callar. Claves de la IA cifradas con DPAPI y fuera de la copia.

- Auditoría v2 (22-23/10/2026): bus de Socket.IO con Host, Origin y token de sesión (`HUB_TOKEN`); config
  escrita en forma atómica; Personajes IA en modo seguro (prompts como datos, palabras prohibidas propias,
  moderación, tope por hora, sin dominios ni emojis en el globo, Live2D vendorizado y solo los archivos que
  usa el modelo, micrófono abierto solo al grabar, errores de la IA en palabras); acciones de OBS fuera del
  hilo de la interfaz; esquema de ajustes con reparación de tipos; copia de seguridad con lista blanca de
  extensiones; política de datos (`POLITICA_DE_DATOS.md`); aviso de derechos en el Clipper; voces de
  Streamlabs apagadas de entrada; asistente de primeros pasos; escala de texto, foco con teclado y nombres
  accesibles; pantallas que se acomodan a 1080×680; archivos y funciones largas partidos; lock con hashes
  (`--require-hashes`); CI también en Windows con Python 3.14 y pyright. Relay propio para la API oficial
  de Kick (`relay/`, Cloudflare Workers) listo para desplegar.

## 🐛 Pendiente / ideas
- Desplegar el relay de Kick (`relay/LEEME.md`) y cargar su dirección en `RELAY_URL` (`app/kick_relay_client.py`).
- Publicar el fork de ChaosModRDR (GPL-3) y enlazarlo desde el README; firmar el instalador (certificado).
- Proteger `master` en GitHub: PR obligatorio con los checks de CI.
- Personajes IA: probar en Windows la voz a .wav con SAPI y un modelo Live2D real (solo se probó el
  overlay PNG en Chromium). Ideas: que dos personajes charlen entre ellos, voces de ElevenLabs o similares,
  y leerle al personaje el contexto del juego.
- Escribir y moderar en Twitch y YouTube; importar o exportar una página del Deck.
- Puntos: un ranking de puntos en el overlay de Votaciones y metas y apuestas con puntos en las predicciones.
- Escribir y moderar: probar con una app real de Kick; sumar Twitch y YouTube (cada una pide su permiso).
- Aviso de versión (apagado por decisión): publicar el JSON de la última versión y cargar `UPDATE_URL`.
- Clipper: probar la subida a YouTube con una cuenta real (hace falta el proyecto de Google Cloud),
  TikTok (exige auditoría para publicar en público), el volumen del audio como señal extra. La fuente
  "Mi stream" se probó con un OBS simulado: falta probarla con OBS real y el replay buffer encendido.
- Kick y YouTube (eventos):
  - YouTube emite Super Chat/Stickers y Membresías mediante `youtube-chat`; follows/subscriptores comunes y raids no son expuestos por el live chat.
  - Kick (8/10/2026): subs, resubs, subs regaladas, raids/hosts, follows y KICKs se leen del Pusher público (`chatrooms.<id>.v2`, `channel.<id>`, `channel_<id>`) en `backend/kick_events.js`. Kick no los documenta: nombres y campos salen de librerías de la comunidad y falta confirmarlos en un stream real. Los eventos que no se reconocen se anotan en el registro del servidor como «[Kick] Evento sin manejar»; `tools/backend/kick-spy.js` muestra todo lo que llega.
