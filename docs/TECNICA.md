# Streamer Hub: documentación técnica

Versión 0.1.0 (beta). Las rutas son relativas a la raíz del repositorio.
Lo que no se pudo comprobar figura como **no verificado**.

## 1. Qué resuelve

Un streamer suele tener abiertos varios programas a la vez: chat de cada plataforma, alertas, texto a voz, clips,
botonera. Streamer Hub los junta en una app de escritorio para Windows que lee Kick, Twitch, YouTube y TikTok, y le
sirve a OBS los overlays como fuentes de navegador locales.

Son cuatro piezas en un repositorio:

| Pieza | Carpeta | Tecnología | Dónde corre |
|---|---|---|---|
| App y núcleo | `crates/app`, `crates/hub` | Rust, Tokio, Tauri 2, axum, Socket.IO | PC del streamer |
| Ventana | `ui/` | Svelte 5 y Vite; se compila y viaja dentro del `.exe` | PC del streamer, en WebView2 |
| Overlays (12 herramientas con puerto) | `backend/` | HTML, CSS y JS sin compilación | OBS, servidos por la app |
| Relay de Kick y su panel | `relay/` | TypeScript, Cloudflare Workers, Durable Objects, Next.js | Cloudflare |

La app funciona sin el relay. El relay existe porque Kick entrega sus eventos oficiales solo por webhook a una URL
pública y pide una clave secreta para el login: ninguna de las dos cosas puede ir dentro de un `.exe`.

El chat, el Clipper, Kick Plays y Chaos Mod (los dos juegos) ya se usaron de verdad. El resto pasa sus tests, pero la app lo marca como
«Experimental» (`probada` en `ui/src/herramientas.js`).

## 2. Mapa de componentes

```mermaid
flowchart LR
    TW["Twitch, YouTube, TikTok"]
    KP["Kick: chat público (Pusher)"]
    KA["Kick: API oficial"]

    subgraph CF["Cloudflare (relay/)"]
        W["Worker"]
        DO["Durable Object por canal"]
        KV["KV: sesiones y logins"]
        PAN["Panel Next.js"]
        W --> DO
        W --- KV
        PAN --> W
    end

    subgraph EXE["streamer_hub.exe"]
        CON["Conectores (crates/hub)"]
        BUS["Bus"]
        SRV["axum + Socket.IO, un puerto por herramienta"]
        TTS["Servicio de texto a voz"]
        HER["Hilo de las herramientas (crates/app)"]
        UI["Ventana (ui/, en WebView2)"]
        CON --> BUS
        BUS --> SRV
        BUS --> TTS
        BUS -->|"lotes cada 100 ms"| HER
        HER -->|"NetCommand"| BUS
        HER -->|"lo que cambió"| UI
        UI -->|"pedir"| HER
    end

    TW --> CON
    KP --> CON
    KA -->|"webhook firmado"| W
    DO -->|"WebSocket"| CON
    SRV --> OBS["Fuentes de navegador en OBS"]
    CON <-->|"obs-websocket"| OBSW["OBS Studio"]
    CON <-->|"WebSocket local"| MOD["Mods de GTA SA y RDR2"]
```

Las piezas centrales:

- **El bus** (`crates/hub/src/bus.rs`). Todo pasa por acá. Tiene dos salidas: `emit_overlays` hacia los servidores
  Socket.IO, y un canal `broadcast` de `HubEvent` para la ventana y el texto a voz. También recuerda el último estado
  de cada herramienta, para mandárselo a un overlay que se conecta tarde.
- **El hilo de red** (`crates/app/src/network.rs`). Arranca el servidor y los conectores, recibe órdenes de las
  herramientas (`NetCommand`, en `crates/app/src/orders.rs`) y les devuelve los eventos en lotes.
- **El hilo de las herramientas** (`crates/app/src/hilo.rs`). Tiene los motores y su estado, contesta lo que pide la
  ventana y le avisa solo las partes que cambiaron. Sigue igual aunque la ventana esté cerrada.

`crates/hub` no depende de la interfaz: el ejemplo `crates/hub/examples/serve.rs` levanta el servidor y los conectores
sin ventana.

### El patrón de las herramientas

La mayoría tiene tres partes: un **motor** en `crates/hub`, su **conexión con la ventana** en
`crates/app/src/pantallas/*.rs` y su **pantalla** en `ui/src/pantallas/*.svelte`. El motor recibe mensajes, alertas y la
hora; no toca red ni procesos. Lo que hay que ejecutar lo deja en una cola que retira la parte del medio
(`take_orders` en `clipper.rs` y `deck.rs`, `take_jobs` en `aichar.rs`, `take_outgoing` en `chaos.rs`). Por eso las
reglas se prueban sin conectarse a nada.

La parte del medio tiene dos funciones: `view` arma el JSON que dibuja la pantalla y `act` atiende lo que se toca. La
pantalla no guarda reglas: pide con `pedir("acción", datos)` y se redibuja con lo que vuelve.

El reparto a los motores está en `apply`, `apply_chat` y `apply_alert`, en `crates/app/src/app.rs`. Todos viven en el
mismo hilo, así que ahí no puede haber nada lento. El texto a voz es la excepción: escucha el bus en su propia
tarea (`crates/hub/src/tts_service.rs`).

## 3. Recorridos de punta a punta

### 3.1 Un mensaje del chat llega a OBS, a la ventana y a la voz

1. `network()` llama a `connect()` por cada plataforma. Para Kick, `kick::spawn` (`crates/hub/src/kick.rs`) pide el
   canal a `kick.com/api/v1/channels/<usuario>`, consigue la clave vigente de Pusher y se suscribe a los canales del
   chat y del canal.
2. `chat_from_event` (privada, en `kick.rs`) convierte el evento en `ChatMessage`, el tipo común a las cuatro
   plataformas, definido en `crates/hub/src/events.rs`. Subs, regalos, raids y follows pasan por `crates/hub/src/kick_events.rs` y salen como `AlertInput`.
3. `Bus::chat` encola `chat_message` para los overlays, lo suma al historial (200 mensajes, en memoria) y emite
   `HubEvent::Chat`.
4. Una sola tarea (`start_forwarder`) vacía la cola y emite a los servidores Socket.IO de todos los puertos, en orden.
5. En OBS, `backend/public_shared/chat.js` aplica filtros y apariencia, y dibuja los mensajes juntos una vez por cuadro.
6. En paralelo, `tts_service` le pasa el mensaje a `TtsEngine` (`crates/hub/src/tts.rs`), que decide si se lee según
   comando, permisos, espera, filtros y cola. Las voces de Windows van al hilo de SAPI (`tts_sapi.rs`); las neuronales
   y las en línea se generan a un `.wav` (`tts_external.rs`) que después reproduce ese mismo hilo.
7. El hilo de red junta los eventos y cada 100 ms manda el lote al de las herramientas. `App::apply` alimenta los
   motores y, una sola vez por lote, `Sent::refresh` (`hilo.rs`) compara con lo último enviado y manda a la ventana las
   partes distintas. Si la ventana no se ve, no manda nada.

Si se está leyendo el Kick de otra persona con una cuenta propia conectada, `watching_foreign_kick` saltea moderación,
comandos y puntos: ese chat no puede actuar sobre la cuenta propia.

### 3.2 Conectar la cuenta de Kick y recibir un evento oficial

```mermaid
sequenceDiagram
    participant A as App
    participant N as Navegador
    participant R as Relay (Worker)
    participant K as Kick
    participant D as Durable Object

    A->>A: genera pair X y escucha en 127.0.0.1:N
    A->>N: abre /login?pair=X&puerto=N
    N->>R: GET /login
    R->>K: OAuth con PKCE
    K->>R: /callback con el código
    R->>D: guarda tokens y suscripciones
    R->>N: 302 a 127.0.0.1:N con state=X y código C
    N->>A: entrega C
    A->>R: GET /pair/X?code=C
    R->>A: sesión, una sola vez
    A->>D: WebSocket /ws
    K->>R: POST /webhook firmado
    R->>D: evento verificado
    D->>A: {type, data, at}
```

1. **Login en la app:** `relay_login` (`crates/hub/src/kick_account.rs`) abre un puerto libre y el navegador. La sesión
   se retira con `X` y `C`; `C` llega solo al navegador que autorizó. Conocer `X` no alcanza para robarla.
2. **Login en el relay:** `login`, `callback` y `resultadoPair`, en `relay/apps/relay/src/index.ts`.
3. **Webhook:** se rechaza si la fecha difiere más de 10 minutos o si no valida la firma RSA de Kick
   (`relay/apps/relay/src/kick.ts`). El canal sale de `broadcaster.user_id`.
4. **Durable Object:** `Canal.evento` (`relay/apps/relay/src/canal.ts`) ignora canales sin login e ids repetidos, guarda
   el evento en un buffer corto, actualiza el historial y lo reenvía por los WebSockets abiertos.
5. **App:** `spawn_relay_chat` traduce el evento con `Official::translate` y lo publica en el bus. Desde ahí sigue el
   recorrido 3.1.
6. **Reconexión:** la app manda como `since` el mayor `at` que vio y recibe lo que quedó en el buffer: hasta 50 eventos
   de los últimos 2 minutos. Un corte más largo pierde eventos. Si el relay falla 3 veces seguidas y hay un canal
   configurado, `spawn_relay_chat` abre el chat público por Pusher como respaldo mientras sigue reintentando con el
   relay, y lo corta al reconectar (ajustando `since` para no repetir mensajes).

Escribir, banear y borrar mensajes hacen el camino inverso: `POST /kick` acepta una lista cerrada de operaciones (`pedidoPermitido` en
`relay/packages/shared/src/contrato.ts`: `POST /public/v1/chat`, `POST`/`DELETE /public/v1/moderation/bans` y `DELETE /public/v1/chat/<id>`) y reemplaza el canal por el de la sesión. Sin relay, la app puede usar una app
propia de Kick, con OAuth y PKCE por el puerto 38475 (`crates/hub/src/kick_account.rs`).

### 3.3 Mover un elemento en el Lienzo

1. La pantalla Lienzo muestra `http://127.0.0.1:3011/?edit=1` en un marco (`ui/src/pantallas/Lienzo.svelte`).
2. `backend/public_canvas/editor.js` le manda la escena con `postMessage`, como mucho cada 150 ms.
3. La pantalla comprueba que el mensaje venga de ese marco y de esa dirección; si no, lo descarta. Lo demás llega al
   hilo de las herramientas (`crates/app/src/pantallas/lienzo.rs`).
4. `canvas::normalize` (`crates/hub/src/canvas.rs`) recorta o descarta lo que no entra en los límites: una de cada
   herramienta, 20 textos y 20 imágenes sobre 1920×1080.
5. `Config::save_canvas` la guarda y `NetCommand::OverlayState` la reparte con el evento `canvas`. La fuente de OBS la
   redibuja sin recargarse (`backend/public_canvas/canvas.js`).

No hay un endpoint HTTP para guardar porque cualquier página abierta en la PC podría intentar usarlo.

El chat y las alertas se montan dentro de la página del lienzo. Las demás herramientas son su página de siempre en un
marco transparente, en su propio puerto: la app manda los puertos que abrió (evento `canvas_tools`) y la política de
contenido de la página solo permite enmarcar esos. Cada marco se dibuja en el tamaño para el que está hecho y se escala
parejo a la caja (`TOOLS` en `canvas.js`). Lo oculto no carga; en el editor VideoShare es solo un marcador.

`npm run prueba:lienzo` (después de `cargo build -p hub --example serve`) mueve, agranda y ordena cada elemento en Edge
sin ventana, y abre la fuente de OBS con todo puesto.

## 4. Datos y dónde se guardan

### En la PC

La carpeta es `%APPDATA%\Streamer Hub\rust`; `HUB_DATA_DIR` la cambia (`crates/hub/src/store.rs`).

| Archivo o carpeta | Contenido | Quién lo escribe |
|---|---|---|
| `hub_settings.json` | Ajustes por sección (`tts`, `alerts`, `canvas`, `chat_look`…) | `store.rs` |
| `config.json` | Canales, puertos, filtros, insignias | `store.rs`, a través de `config.rs` |
| `points.json` | Saldo por `plataforma:usuario` | `points.rs` |
| `subathon.json` | Estado del extensible | `subathon.rs` |
| `emotes_cache.json` | Emotes de 7TV | `emotes.rs` |
| `kick_account.json`, `youtube.json`, `alert_sources.json` | Cuentas y tokens, cifrados enteros | `kick_account.rs`, `youtube_upload.rs`, `alert_sources.rs` |
| `canvas/` | Imágenes del Lienzo (al arrancar, las que ya no usa la escena se apartan en `_archive/lienzo`) | `crates/hub/src/canvas.rs` |
| `backend/` | Overlays extraídos del `.exe`, más sonidos, imágenes y personajes propios | `crates/app/src/overlays.rs` y cada herramienta |
| `logs/streamer_hub.log` | Registro; rota al pasar 1 MB | `app_log.rs` |

En el Clipper, cada clip guarda en `clips.json` su edición (`edit`) y su bandeja (`review`: sin revisar, `keep`,
`published` o `discarded`). Al lado queda `taste`: cuántos clips de cada motivo se guardaron y se descartaron por canal.
Con eso `clip_learn.rs` mueve el umbral de cada detector hasta un 25 % para cada lado, y nada hasta juntar unos cuantos
clips revisados. El primer armado (`clip_auto.rs`) corre una sola vez por clip (`armed`), nunca sobre uno ya editado, y es un
paso más para Deshacer. En `talk` queda lo que se entendió de lo que se dice (`clip_talk.rs`): cuánto mueve el puntaje, la frase
y el nombre propuesto. El recorte que evita partir una frase se guarda con `range: "auto"` y no cuenta como edición. Los tiempos de todo lo que se agrega son los del video original: `clip_timeline.rs` los pasa a los del
resultado, después de los cortes y las velocidades.

**Qué es un momento.** `ChatDetector` compara el ritmo del chat con el normal del canal, y cuánta gente tiene que reaccionar
sale de la que escribió en los últimos tres minutos (`people_needed`): dos en un canal de cuatro, cinco en uno grande. El
audio se mide contra lo más fuerte de cada canal (`clip_audio.rs`); el del stream propio sale de los medidores de OBS, por
una conexión aparte que solo existe mientras hace falta (`listen` en `obs.rs`). En un VOD con el reconocimiento instalado se
corta un 50 % de más, se escucha cada clip y quedan los mejores (`keep_the_best` en `clip_vod.rs`).

**Video largo.** `clip_story.rs` arma un guion con lo que pasó en un stream. De un VOD de Kick se leen los
subtítulos automáticos que ya trae su lista HLS (`clip_captions.rs`), en el idioma del canal; si no hay, o es un archivo, se
transcribe entero de a diez minutos con whisper. A eso se le suman los picos de chat, los gritos y los clips de la gente (`hear`); eso queda en `guiones/`, al lado de los clips. La IA
recibe los renglones numerados y contesta con números de renglón, no con horas: así un corte no cae a mitad de una frase ni en
un momento que no existe. `arrange` ordena las partes, saca lo repetido y pone los carteles de tiempo. Del VOD se baja solo
el video de esas partes (`fetch_spans`), y si whisper está instalado se vuelve a escuchar cada una para que los bordes no caigan en
medio de una frase (`snap`).

**De dónde sale el video de un VOD.** La lista de Kick ya no trae la dirección del video: `master` la saca de la página
pública del VOD (`page_source`) y solo acepta direcciones de `kick.com`. Con un link, el VOD se busca en la lista de su canal.

**Videos de YouTube y Twitch.** Se pegan donde antes iba el link de Kick. `clip_web.rs` reconoce el link, pide los datos a
yt-dlp, baja solo el audio (y en YouTube la repetición del chat), busca los momentos con el mismo detector que Kick y
recién entonces baja los tramos de video elegidos; un video de hasta 3 minutos se baja entero. Twitch no entrega su chat
por yt-dlp, así que ahí se detecta por el audio. `clip_ytdlp.rs` baja yt-dlp de su release oficial, verificado con el
`SHA2-256SUMS` de esa release y actualizable desde la app, más Deno (versión fija) que YouTube necesita; no van en el
instalador. Se corre sin configuración, plugins ni cookies, y dentro de un Job de Windows para que no quede nada vivo.
Nada privado, de suscriptores ni con DRM. Antes del primer uso se pide una confirmación (`web_ok`).

**Qué no cuenta como reacción.** Bots conocidos, comandos `!`, votos con números y avisos de raid se ignoran; cada persona
pesa menos si repite, y un texto largo copiado no suma. `clip_bench.rs` mide la detección contra chats sintéticos y dos
reales anonimizados (`testdata/chat/`): `cargo test -p hub banco_de_deteccion -- --nocapture`.

**Unir partes.** `clip_long.rs` y `encode_long`, que usan el video largo y la recopilación, exportan cada parte con el mismo tamaño, cuadros por segundo y
codificador, y después los pegan sin volver a comprimir. Los capítulos salen de lo que dura cada pedazo ya hecho.

Las voces, whisper.cpp y ffmpeg (si no estaba en Windows) van al lado, en `%APPDATA%\Streamer Hub`. Los clips y su índice `clips.json` van a la carpeta
elegida en el Clipper.

- No hay base de datos. Los JSON se escriben en un temporal y después reemplazan al original.
- `hub_settings.json`, `config.json`, `points.json` y `subathon.json` dejan además una copia `.bak`. Si uno se daña, se
  guarda como `.danado` y se usa la copia.
- Si una escritura de `Store` falla, la memoria queda como estaba.
- La copia de seguridad (`crates/hub/src/backup.rs`) es un `.zip` con lista blanca de carpetas y extensiones. No lleva
  claves ni puntos. Al importar valida todo antes de tocar algo y deshace lo hecho si falla a mitad.

### En el relay

| Dónde | Qué | Cuánto dura |
|---|---|---|
| KV `session:<hash>` | Canal y generación de la sesión | 180 días; se renueva al abrir el WebSocket |
| KV `state:` y `pair:` | Login a medio hacer | 10 minutos |
| KV `ticket:<hash>` | Ticket del WebSocket del panel | 60 segundos, un solo uso |
| Durable Object, claves | Tokens de Kick y clave de Anthropic cifrados, usuario y suscripciones | Hasta desconectar |
| Durable Object, SQLite | `vistos`, `buffer`, `tickets`, `streams`, `por_minuto`, `chatters`, `mensajes_temp` | Ver abajo |

`vistos` guarda 24 horas de ids. `streams` conserva los últimos 50 directos. `mensajes_temp` tiene el texto del chat del
directo en curso (hasta 20.000 mensajes de 500 caracteres) y se borra al terminar o descartar el resumen
(`relay/apps/relay/src/historial.ts`). Desconectar borra todo salvo un contador, `generacion`, que invalida las sesiones
anteriores. El detalle para el usuario está en `backend/POLITICA_DE_DATOS.md`.

## 5. Protocolos, puertos y contratos

### Puertos locales

| Puerto | Uso |
|---|---|
| 3000 a 3011 | Un servidor por herramienta: MultiChat, VideoShare, Alertas, Kick Plays, Emotes, Ahora suena, Casino, Chaos Mod, Votaciones y metas, Extensible, Personajes IA y Lienzo, en ese orden |
| 38475 | Vuelta del login con una app propia de Kick, solo mientras dura |
| Libre, al azar | Vuelta del login del relay y de YouTube |
| 42069 | GTA San Andreas: la app abre el puerto y el mod se conecta |
| 9149 | Red Dead Redemption 2: el mod abre el puerto y la app se conecta |
| 4455 | Puerto por defecto con el que la app se conecta a OBS |

Los de 3000 a 3011 salen de `backend/tools.json` y se cambian en Ajustes; se aplican al reiniciar la app. Un puerto
ocupado no frena a los demás.

### Servidor local (`crates/hub/src/server.rs`)

- `GET /api/config`, `/api/status`, `/api/emotes`, `/api/alerts-config`. La primera devuelve solo seis claves.
- `GET /__hub/theme`: eventos SSE con el CSS del tema. El servidor inyecta el tema en cada HTML, sin tocar los archivos.
- `/shared/*`: piezas comunes de `backend/public_shared/`.
- Socket.IO en `/socket.io`. El cliente JS viene dentro del `.exe`.

Eventos hacia los overlays (sus nombres son contrato entre `crates/hub` y `backend/`):

| Grupo | Eventos |
|---|---|
| Al conectar | `platform_status`, `chat_history`, `alerts_config` y el último estado de cada herramienta |
| Chat y alertas | `chat_message`, `chat_alert`, `stream_event`, `chat_look`, `config_changed`, `emotes_updated` |
| Herramientas | `canvas`, `casino_state`, `chaos_state`, `chaos_effect`, `community_state`, `nowplaying_state`, `subathon_state`, `emote_combo`, `emote_rain`, `videoshare_*`, `aichar_*` |

De vuelta, los overlays solo pueden mandar `videoshare_ended`, `aichar_done` y `aichar_claim`.

### Plataformas

| Plataforma | Cómo se lee | Archivo |
|---|---|---|
| Kick | Relay oficial, o Pusher sin cuenta | `kick_account.rs`, `kick.rs` |
| Twitch | IRC anónimo por WebSocket | `twitch.rs` |
| YouTube | Sondeo del chat web cada 1,5 s, sin API key | `youtube.rs` |
| TikTok | WebSocket firmado por Euler Stream, en protobuf | `tiktok.rs`, `tiktok_proto.rs` |
| Streamlabs y StreamElements | WebSocket con el token del usuario; solo donaciones | `alert_sources.rs` |

Todos están en `crates/hub/src/`. Pusher, YouTube y TikTok no son APIs oficiales y pueden cambiar sin aviso.

### Relay

| Ruta | Para quién |
|---|---|
| `GET /login`, `GET /callback`, `GET /pair/<X>` | Login de la app y del panel |
| `POST /webhook` | Kick |
| `GET /ws` | App (`session`) y panel (`ticket`) |
| `POST /kick`, `POST /logout` | App |
| `/api/*` | Panel |
| `GET /health` | Comprobación |

El primer mensaje del WebSocket es `relay.hello`. La app manda `ping` cada 25 s. Los cierres `4001` y `1008` (o un HTTP `401` al conectar) significan sesión
cerrada: la app no reintenta con el relay y, si hay un canal configurado, pasa a leer el chat público por Pusher (`crates/hub/src/kick_account.rs`). Los tipos están en `relay/packages/shared/src/contrato.ts`. **Las rutas de la app no se cambian sin cambiar la app.**

## 6. Concurrencia y errores

**Hilos.** La ventana corre en el hilo principal (`crates/app/src/main.rs`) y las herramientas en el suyo (`crates/app/src/hilo.rs`), que recibe todo por un canal: nada de
afuera toca su estado. La red usa un runtime de Tokio multihilo (`crates/app/src/network.rs`). Tienen hilo propio SAPI (`crates/hub/src/tts_sapi.rs`, COM queda atado al hilo que lo inició), Piper (`crates/hub/src/tts_piper.rs`), los
atajos globales (`crates/hub/src/hotkeys.rs`), Kick Plays (`crates/hub/src/kickplays.rs`), «Ahora suena» (`crates/hub/src/nowplaying.rs`), el micrófono (`crates/hub/src/mic.rs`), el reproductor de clips (`crates/hub/src/clip_player.rs`), y la bandeja (`crates/app/src/win.rs`). Los trabajos
pesados dentro de Tokio usan `spawn_blocking`.

**Colas con tope.** La cola a los overlays y el canal a la ventana admiten 4.096 elementos. Si se llenan, se pierden
eventos en vez de frenar la red o crecer sin límite: los overlays descartan el nuevo y la ventana pierde los más
viejos. Las dos situaciones quedan en el registro. Las órdenes de la ventana van por canales sin tope.

**Ventana fuera de la vista.** `win.rs` la mira cada 200 ms. Minimizada, se le pide a WebView2 que suelte la memoria que
no usa y se deja de mandarle datos. En la bandeja, al minuto se destruye y queda solo el motor: conectores, overlays,
voz y herramientas siguen. Al abrirla se crea de nuevo en el mismo lugar y en la misma pantalla.

**Modo de poca memoria.** `additionalBrowserArgs` en `crates/app/tauri.conf.json` le pasa a WebView2
`--enable-low-end-device-mode`: 13 MB menos de memoria privada y 8 de placa en la pantalla inicial, que se ve igual
(02/01/2027). No tiene soporte oficial. Ese campo reemplaza las opciones que Tauri pone solo, por eso se repiten ahí.

**Reconexión.** Kick y Twitch esperan 5 s y duplican hasta 1 minuto; YouTube y TikTok, de 30 s a 5 minutos; el relay, de
2 s a 1 minuto. Un canal de Kick inexistente no se reintenta. OBS tiene su propia espera, de 3 a 15 s.

**Fallas parciales.**

- `LockExt::locked` (`crates/hub/src/sync.rs`) recupera un `Mutex` envenenado: el pánico de un hilo no arrastra a los
  demás.
- Un vigía cada 2 s destraba el texto a voz (`TtsEngine::check_stuck`).
- Los pánicos quedan en el registro (`crates/hub/src/app_log.rs`).
- Al cerrar la app se sueltan las teclas de Kick Plays, se devuelven los puntos de apuestas y sorteos sin terminar, y
  se guardan los puntos, las metas y los clips (`App::close`). Importar una copia corre después de eso
  (`win::close_and` y `win::run_last_step`), para que lo de la sesión no pise a lo importado.
- Una sola copia de la app por carpeta de datos (`win::claim_instance` en `crates/app/src/win.rs`): un mutex de
  Windows evita abrir dos instancias sobre los mismos archivos y trae al frente la ventana ya abierta.
- En el relay, los resúmenes que fallan por causas pasajeras se reintentan a 1, 5 y 15 minutos con una alarma del
  Durable Object.

## 7. Seguridad y privacidad

**Servidor local.** Escucha solo en `127.0.0.1`, pero cualquier página abierta en el navegador podría intentar
conectarse. `guard` exige un `Host` local con un puerto efectivamente abierto por la app, contra DNS rebinding, y un
`Origin` propio para Socket.IO y para todo lo que no sea lectura (`crates/hub/src/origin.rs`, `start` en `server.rs`). No hay escrituras por HTTP. Cada página sale
con Content-Security-Policy; solo Personajes IA habilita `unsafe-eval`, porque lo necesita el motor de Live2D.

**Texto ajeno.** Los overlays insertan lo que viene del chat con `textContent` o escapado. Las imágenes de alertas
remotas tienen que ser `https`.

**Secretos en la PC.** Se cifran con DPAPI, atados al usuario de Windows (`crates/hub/src/secret.rs`). Si no se puede
cifrar, no se guarda en texto plano. Un programa que corra con ese mismo usuario puede descifrarlos: DPAPI no protege de
eso.

**Kick Plays.** Solo manda teclas si la ventana activa es la del juego configurado, y nunca a un navegador
(`window_ok` en `crates/hub/src/kickplays.rs`).

**Descargas.** El motor y los modelos de whisper, y ffmpeg (`ffmpeg.rs`), son versiones fijas y se verifican por SHA-256. Las voces neuronales de Piper también se
bajan desde un commit fijo y se verifica el SHA-256 de cada modelo y su `.onnx.json` (`NEURAL_SHA256` y
`download_checked` en `crates/hub/src/tts_external.rs`).

**Relay.**

- Firma RSA y ventana de 10 minutos en cada webhook; ids repetidos ignorados.
- `/login` limitado a 10 intentos por minuto por IP.
- Las claves de Anthropic y los tokens de Kick se cifran con AES-256-GCM y una clave derivada por canal
  (`relay/apps/relay/src/cifrado.ts`, `Canal.cifrarTokens` y `Canal.guardarClave` en `canal.ts`); las claves de
  Anthropic nunca vuelven al navegador y los tokens de logins anteriores sin cifrar se cifran al renovarse.
- La sesión de la app viaja en la URL del WebSocket. Los registros de Cloudflare ocultan los parámetros
  (`redact_query_string` en `relay/apps/relay/wrangler.jsonc`).
- El panel guarda la sesión en una cookie `HttpOnly`, `Secure` y `SameSite=Lax`, y abre el WebSocket con un ticket.

**Privacidad.** No hay estadísticas de uso ni informes de errores. Según la herramienta, parte del chat sale a terceros:
Gemini u OpenAI (Personajes IA y el guion del video largo), Microsoft (voces en línea) y Anthropic (resúmenes del relay, con la clave del
streamer). La consulta de versión nueva va a GitHub y se puede apagar.

## 8. Decisiones técnicas

| Decisión | Alternativa descartada | Qué costó |
|---|---|---|
| Un ejecutable nativo en Rust | Seguir con PySide6 y Node, cerca de 1 GB instalado | Reescribir las herramientas y portar sus tests. |
| Ventana en Tauri y Svelte | Seguir con CreamUI, una biblioteca de Rust poco usada | WebView2 ocupa más memoria con la ventana abierta y compilar pide Node. A cambio, herramientas conocidas y documentadas. En la bandeja la ventana se destruye |
| Motores en Rust y pantallas sin reglas | Llevar parte de la lógica a JavaScript | Cada acción cruza de la página al motor |
| Lotes de 100 ms hacia la ventana | Un aviso por evento | Hasta 100 ms de demora en pantalla, a cambio de mucha menos CPU (sección 9) |
| Un puerto por herramienta | No documentada | Doce puertos que pueden chocar con otros programas. Mantiene el esquema de la versión anterior |
| Overlays en HTML sin compilación | No documentada | JS sin tipos y sin tests automáticos en el repositorio |
| Guardar el Lienzo por mensajes a la ventana | Un endpoint HTTP local | El editor solo guarda dentro de la app |
| Moveable solo para agrandar en el Lienzo; mover es código propio | Mover también con Moveable | Su arrastre no empezaba sobre algo recién elegido o tapado; las guías de mover hubo que escribirlas |
| Cada herramienta del Lienzo en un marco | Reescribir once overlays como piezas montables | Un documento y una conexión por herramienta puesta |
| `edge-tts` como paquete aparte | Portar el protocolo | Exige Python. A cambio, el paquete sigue los cambios de firma de Microsoft |
| Relay único en Cloudflare | Que cada streamer publique el suyo o tenga un servidor propio | Todos dependen de una cuenta y una app de Kick del autor |
| Durable Object con SQLite por canal | Una lista de ids que se reescribía en cada evento | Queda atado a Cloudflare |
| Login con código `C` por loopback | Copiar un código a mano | La app tiene que abrir un puerto durante el login |
| Clave de Anthropic de cada streamer | Pagarla de forma centralizada | Un paso más para quien quiera resúmenes |

## 9. Rendimiento

Las de noviembre y las del 4 y 22 de diciembre son anteriores a la ventana en Tauri; no se repitieron.

| Qué | Resultado | Fecha |
|---|---|---|
| Ventana con 200 mensajes/s, sin lotes y con lotes | 91 % y 14 % de un núcleo | Noviembre de 2026, prueba de CreamUI |
| App con el chat de un canal grande y 11 servidores | ~46 MB de RAM, ~3 % de un núcleo | Noviembre de 2026 |
| App con las cuatro plataformas a la vez | ~53 MB de RAM, ~13 % de un núcleo | Noviembre de 2026 |
| App con una voz neuronal cargada | ~255 MB de RAM | Noviembre de 2026 |
| Overlay del chat a 30 mensajes/s, anterior y nuevo | 49–51 % y 24 % de CPU | 04/12/2026 |
| Chat y alertas por separado contra el Lienzo, a 30 mensajes/s | ~73 % y 67–73 % de CPU; ~186 y ~168 MB | 04/12/2026 |
| 13 herramientas como fuentes separadas contra el Lienzo con las 13, 10 mensajes/s | 25–28 % y 17–18 % de CPU; ~430 y ~165 MB | 01/01/2027 |
| Tamaño de `streamer_hub.exe` | ~33 MB | 22/12/2026 |
| Ventana abierta, CreamUI y Tauri | ~35 y ~99 MB de RAM | 30/12/2026 |
| Ventana minimizada, CreamUI y Tauri | ~35 y ~27 MB de RAM | 30/12/2026 |
| App en la bandeja, CreamUI y Tauri | ~35 y ~23 MB de RAM | 30/12/2026 |

La memoria de la ventana es la privada de todos sus procesos (WebView2 incluido), sin canales conectados.
Los overlays se midieron en Edge sin ventana, en la misma PC. La segunda comparación se hizo con otros programas
abiertos: vale la diferencia, no el valor absoluto. Los números de noviembre son de una versión con menos herramientas.
Para repetir la carga, `HUB_TEST_CHAT=<mensajes por segundo>` en el ejemplo `serve`.

### Operaciones pesadas

- **Reparto de chat a overlays y ventana** (`crates/hub/src/bus.rs` · `start_forwarder`, `crates/app/src/network.rs` · `network`): limitado por CPU de serialización, WebView2 y DOM de los overlays. Medición: `$env:HUB_TEST_CHAT=30; cargo run -p hub --example serve -- backend` (números con fecha arriba).
- **Síntesis de voz neuronal** (`crates/hub/src/tts_piper.rs` · `load_voice`, `run_model`): corre en el hilo `tts-piper`; limitado por inferencia ONNX en CPU y ~255 MB de RAM con un modelo cargado (noviembre de 2026). Tiempo por frase: **sin medir**.
- **Transcripción con Whisper** (`crates/hub/src/whisper.rs` · `transcribe_cpp`): lanza `whisper-cli.exe` con 2 a 8 hilos en CPU (con prioridad `IDLE_PRIORITY` en modo `gentle`); limitado por CPU y tamaño del modelo (`small`, `medium`, `large-v3-turbo`). **Sin medir**.
- **Exportación, unión y volumen de video** (`crates/hub/src/clip_sources.rs` · `encode`, `encode_long`; `crates/hub/src/clip_audio.rs` · `loudness`, `loudness_with`): corre en `spawn_blocking` vía `ffmpeg.exe`; limitado por CPU/disco y codificación de `ffmpeg`. **Sin medir**.
- **Análisis de VODs y detección de momentos** (`crates/hub/src/clip_vod.rs` · `run`; `crates/hub/src/clip_web.rs`): muestreo del chat (`WORKERS = 8`), bajada con `yt-dlp` y cortes (`CUT_WORKERS = 3`); limitado por red y `ffmpeg`. Para medir precisión del detector sin red: `cargo test -p hub banco_de_deteccion -- --nocapture` (`crates/hub/src/clip_bench.rs`). Tiempos de red: **sin medir**.

## 10. Pruebas

| Dónde | Qué cubre |
|---|---|
| `crates/hub/src/*.rs` | Traducción de eventos, reglas de cada herramienta, límites de ajustes, almacenamiento, copia de seguridad, `Host` y `Origin` |
| `crates/app/src/*.rs` | Pocos casos: extracción de overlays, reparto de eventos, qué partes se mandan a la ventana, arranque con Windows, instancia única y requisitos |
| `crates/hub/tests/live.rs` | Pruebas contra servicios reales, con `#[ignore]`: se corren a mano |
| `relay/apps/relay/test/` | Login, firma, repetidos, buffer, tickets, historial y resúmenes, en el runtime de Workers |
| `relay/apps/panel/test/`, `relay/packages/shared/test/` | Cookies, CSP, formato de eventos e historial; contrato |

No hay pruebas automáticas de la interfaz ni del JavaScript de los overlays. Tampoco de OBS real, los juegos, la firma
del instalador ni una Windows recién instalada (la prueba manual del instalador en un Windows 11 limpio no está documentada en `README.md`).

El CI (`.github/workflows/ci.yml`) corre tests y Clippy en Windows, donde un aviso hace fallar el trabajo. Para el
relay corre lint, build del panel, tipos y tests en Ubuntu.

## 11. Compilar, empaquetar y publicar

### App

Necesita Windows, Rust estable, Node 22 o más nuevo, CMake y Visual Studio Build Tools. `.cargo/config.toml` fija el generador
«Visual Studio 17 2022» y enlaza el runtime de C++ dentro del `.exe`.

```powershell
npm ci
npm run build                    # la ventana: sin ui/dist, la app no compila
cargo run --release -p app --features tauri/custom-protocol
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Sin `--features tauri/custom-protocol` la app busca la ventana en el servidor de desarrollo: `npm run dev` y, en otra
terminal, `cargo run -p app`. Así los cambios en `ui/` se ven sin recompilar.

Para no tocar los datos reales al probar:

```powershell
$env:HUB_DATA_DIR = "C:\ruta\vacia"
$env:HUB_PORT_OFFSET = "100"     # 3100 a 3111
$env:HUB_KICK = "canal"          # también HUB_TWITCH, HUB_YOUTUBE y HUB_TIKTOK
```

`HUB_BACKEND` sirve los overlays desde otra carpeta: permite editar `backend/` sin recompilar. Sin esa variable se usan
los extraídos del `.exe`, que se renuevan cuando cambia algún archivo incluido (`crates/app/build.rs`).

### Paquete

`./tools/release.ps1 -OrtDir <ONNX Runtime>` arma la ventana, corre tests y Clippy, compila, revisa el `.exe` y deja en `dist/` el
instalador, el zip portable, las fuentes de `espeak-ng` y `SHA256SUMS.txt`. Requiere además Node, Python e Inno Setup 6. Sin
`-OrtDir` el paquete sale sin voces neuronales.

La versión sale de `Cargo.toml` y tiene que figurar en `CHANGELOG.md`. Un tag `vX.Y.Z` dispara
`.github/workflows/release.yml`, que arma las notas a partir de la sección de esa versión en `CHANGELOG.md` y deja la
release en **borrador**: la publica una persona. La firma es opcional y hoy no hay certificado.

### Relay

Desde `relay/`, con Node 20 o más nuevo:

```
npm install
npm run check
npm run dev -w @relay-oficial/relay
npm run deploy
```

`npm run deploy` publica primero el relay y después el panel, que le habla por service binding. El alta inicial (KV,
secretos y app de Kick) está en `relay/README.md`. Si se toca un `wrangler.jsonc`, hay que regenerar los tipos con
`npm run typegen -w @relay-oficial/relay` y `npm run typegen -w @relay-oficial/panel`, porque el CI (`.github/workflows/ci.yml`) los compara.

### Licencias

El código es MIT. El mod de RDR2 es GPL-3.0 (su código fuente está en el repositorio `chaos-rdr2`, según
`backend/assets/mods/rdr2/LEEME.md`), y el `.exe` se distribuye bajo GPL-3.0 porque enlaza `espeak-ng`.

## 12. Limitaciones y deuda conocida

- **Solo Windows.** SAPI, DPAPI, WebView2 y los atajos globales usan APIs del sistema.
- **Voces SAPI de 32 bits.** Al ser un ejecutable de 64 bits, las voces SAPI de 32 bits (como Loquendo) no cargan (`README.md`).
- **Respaldo parcial del relay.** Si el relay falla tres veces seguidas con la sesión iniciada, `spawn_relay_chat` lee el
  chat público por Pusher mientras sigue reintentando y vuelve solo al relay; mientras tanto no llegan follows, subs ni
  canjes oficiales.
- **Historial del chat acotado.** Se pueden elegir hasta 720 minutos, pero nunca se guardan más de 200 mensajes.
- **Sin firma de código.** SmartScreen puede advertir al instalar.
- **Historial y resúmenes del relay** sin probar con un directo real, según `relay/README.md`.
- **El Lienzo en OBS real** no está verificado.
- **Nombres heredados.** Muchos comentarios citan archivos de la versión en Python y Node (`server.js`, `app/*.py`) que
  no están en este repositorio.

## Trampas

- `Cargo.toml` · `[profile.dev.build-override]`: `debug-assertions = false` es obligatorio en desarrollo; si `build.rs` de `espeak-rs-sys` se compila con aserciones, enlaza el runtime de C++ de depuración, que al mezclarse con WebView2 corta la app y las pruebas.
- `crates/hub/src/server.rs` · `tool_router`: `bus.add_socket_server(io)` debe ir **después** de registrar `io.ns("/", ...)`; emitir antes de crear el espacio `/` dispara un pánico en `start_forwarder` y deja a todos los overlays mudos.
- `crates/hub/src/server.rs` · `tool_router`, `open_ports`: `guard` tiene que ir por fuera de `sio_layer` para validar `Host` y `Origin` también en el polling de Socket.IO, y los puertos ocupados por otros programas se excluyen de `ports` para que sus páginas no pasen por `Origin` propio.
- `crates/hub/src/tts_sapi.rs` · `is_done`: `ISpVoice::WaitUntilDone` devuelve `S_FALSE` mientras sigue hablando; el envoltorio del crate `windows` lo trata como `Ok(())`, por eso se invoca por vtable comparando explícitamente `== S_OK`.
- `crates/hub/src/tts_sapi.rs` · `start`: `voice.Speak` lleva `SPF_IS_NOT_XML`; quitarlo permite inyectar etiquetas XML de SAPI (`<silence>`, `<volume>`) desde el chat.
- `crates/hub/src/kick_account.rs` · `RENEWING`, `access_token`: las renovaciones de token de Kick se serializan con `RENEWING`; Kick rota el `refresh_token` en cada renovación y un segundo pedido concurrente con el viejo invalida la sesión.
- `crates/hub/src/canvas.rs` · `prune_images`: corre solo al arrancar (`server::start`), nunca al guardar, y mueve a `_archive/lienzo` en vez de borrar; al editar, Deshacer puede volver a traer una imagen quitada, y una escena dañada no debe borrar las imágenes.
- `crates/app/src/main.rs` · `main`, `crates/app/src/hilo.rs` · `Order::Act`: cuando la ventana se destruye para dormir en la bandeja (`win::is_asleep()`), `ExitRequested` tiene que llamar `api.prevent_exit()` o termina el proceso entero; además `Order::Act` refresca la ventana antes de responder el `oneshot` y forzando `in_sight = true` para no perder acciones si Windows la da por minimizada.
- `tools/release.ps1`: `CARGO_ENCODED_RUSTFLAGS` pisa los `rustflags` de `.cargo/config.toml` (debe repetir `-Ctarget-feature=+crt-static`), y Cargo ignora cambios en `CL` (`/d1trimfile`), así que hay que correr `cargo clean --release -p aws-lc-sys` para que el `.exe` no filtre rutas locales.

## 13. Mapa del repositorio

| Ruta | Qué hay |
|---|---|
| `crates/hub/src/` | Conectores, bus, servidor, motores y almacenamiento |
| `crates/hub/examples/serve.rs` | Servidor sin ventana, con chat y alertas de prueba |
| `crates/app/src/main.rs` | Arranque |
| `crates/app/src/network.rs` | Hilo de red |
| `crates/app/src/app.rs` | Las herramientas y el reparto de eventos |
| `crates/app/src/hilo.rs` | Mensajes entre la ventana, las herramientas y la red |
| `crates/app/src/pantallas/` | Lo que ve y puede hacer cada pantalla |
| `crates/app/src/win.rs` | Bandeja, instancia única y ventana fuera de la vista |
| `ui/src/` | La ventana: `App.svelte`, una pantalla por herramienta, piezas comunes en `kit/` y colores en `estilo.css` |
| `backend/tools.json` | Herramientas, puertos y carpetas |
| `backend/public*/` | Overlays; las piezas comunes, en `backend/public_shared/` |
| `backend/assets/` | Efectos del Chaos Mod y el mod de RDR2 |
| `relay/apps/relay/`, `relay/apps/panel/` | Worker con su Durable Object, y panel |
| `relay/packages/shared/` | Contrato y tipos comunes |
| `tools/` | Release, instalador, avisos de terceros y sonido por defecto |
| `docs/` | Esta documentación y las capturas |

### Dónde tocar

| Para… | Empezar por |
|---|---|
| Sumar una plataforma | `Platform` en `events.rs`, un conector nuevo y `connect()` en `network.rs` |
| Sumar un overlay | `backend/tools.json`, una carpeta `backend/public_*` y un evento con `set_overlay_state` |
| Sumar una herramienta | Motor en `crates/hub/src/`, `view` y `act` en `crates/app/src/pantallas/`, el reparto en `app.rs`, la pantalla en `ui/src/pantallas/` y su entrada en `ui/src/herramientas.js` |
| Cambiar un ajuste | La función `clean_*` o `normalize` del módulo, que valida todo lo que se guarda |
| Cambiar el relay | `contrato.ts` y sus tests |
