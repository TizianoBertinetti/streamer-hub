# PROJECT STATUS: Streamer Hub (Uplifto's stream utilities)

## Actualización 20/10/2026

> **Objetivo del proyecto (decidido por Tiziano el 20/10/2026): publicar las 4 apps** (Streamer Hub, Mic Relay, Castly y Postulaciones). Este informe se escribió con la idea de que eran herramientas personales; donde dice "no publicar" o "solo uso privado", leer "falta para publicar".
>
> **Plan de corrección**, en el orden de la auditoría: 1) limpieza y status al día; 2) arreglos urgentes en los cuatro; 3) CI y kit de UI común; 4) camino a publicar, proyecto por proyecto.

- **Kick ya se adaptó.** Cuando Kick cambió su chat web (alrededor del 13/10), Tiziano lo arregló el mismo día: la app ahora le pregunta a Kick qué conexión usar (`web.kick.com/api/v1/realtime/channels/<id>/chat/connection`) y toma de ahí la clave y el cluster de Pusher. Si no puede, usa la clave nueva conocida (`34bf7a0f…`, `us2`). Está en `backend/server.js` (`KICK_PUSHER`) y en `app/clipper_sources.py` (`parse_realtime`, con tests en `tests/test_kick_realtime.py`). Las partes de este informe que dan la caída de Pusher como inminente quedan desactualizadas. **Riesgo que sigue:** si Kick deja de ofrecer Pusher y solo ofrece Centrifugo, la app vuelve a la clave conocida y el chat se cortaría. La salida de fondo sigue siendo la API oficial con webhooks (paso 4).
- **Se publicará.** Lo que falta es seguridad del bus local (C-01), secretos cifrados y el instalador.
- **Basura:** `java_pid11356.hprof` (764 MB) se borra del disco y `*.hprof` se suma al `.gitignore`.
- `backend/project_status.md` sigue siendo el documento de arquitectura para desarrollar; este archivo es el estado general.
- En GitHub hay ramas del 20/10 (`readme-tests-ci`, `personajes-ia`) sin integrar a `master`.

---

**Fecha:** 2026-10-20.

**Fuentes:**
- `streamer_hub/CLAUDE.md` y `streamer_hub/backend/project_status.md`.
- Lectura del código.
- 206 tests ejecutados.
- 82 capturas de la app real sin red.
- Investigación de competidores.

Detalle técnico en `AUDITORIA_CODIGO.md` y `AUDITORIA_UI.md` (misma carpeta).

---

## 1. Resumen

Streamer Hub es una app de escritorio para Windows (PySide6 más un servidor Node local) que junta en un solo lugar las herramientas de un streamer de **Kick** de habla hispana.

**Qué incluye:**
- Chat unificado de Kick, TikTok, Twitch y YouTube.
- Alertas, TTS, Control Deck tipo Stream Deck con OBS.
- VideoShare y pedidos de canciones.
- Emotes de 7TV, "Ahora suena", votaciones y metas, subathon ("Extensible").
- Puntos, casino y sorteos.
- Juegos que maneja el chat: Chaos Mod para GTA SA y RDR2, y Kick Plays.
- Clipper con detección de momentos, editor vertical, subtítulos y subida a YouTube.
- Resumen del directo.

**Qué problema resuelve:** reemplaza el combo de varias herramientas (bot, alertas, multichat, deck, clipper) por una sola app local, gratuita, en español y con una identidad visual sobria. Hoy la usa su autor (Uplifto).

---

## 2. Estado actual

**Etapa: MVP funcional de uso personal (beta privada).** No está lista para distribuirse a terceros.

**Completitud estimada: ~55 %** respecto de "app competente y distribuible para streamers de Kick". El criterio es explícito y ponderado:

| Dimensión | Peso | Estado | Aporte |
|---|---|---|---|
| Amplitud de funciones (contra Streamer.bot, Botrix, StreamElements) | 30 % | ~90 %: muy completa, incluso por encima en Clipper, Chaos y overlays propios | 27 |
| Integración con Kick estable y por vías oficiales | 20 % | ~30 %: solo escribir y moderar es oficial; lectura y eventos por Pusher no documentado, y los eventos no se confirmaron en vivo | 6 |
| Seguridad y privacidad | 15 % | ~40 % (C-01 crítico, secretos en texto plano) | 6 |
| Calidad y testing (tests, CI, cobertura) | 10 % | ~50 % (206 tests y 38,9 % de cobertura, sin CI) | 5 |
| Distribución (instalador, actualización, firma, onboarding) | 15 % | ~20 % (zip con .bat; actualización apagada) | 3 |
| UX y accesibilidad | 10 % | ~70 % (estética lograda, accesibilidad pobre, cortes a tamaño mínimo) | 7 |
| **Total** | | | **~54 %** |

---

## 3. Qué funciona hoy (verificado)

| Feature | Evidencia |
|---|---|
| Suite de tests de lógica | `pytest`: **206 passed** en unos 25 s (lo corrí dos veces). Cubren Chaos, Votaciones, Puntos, Sorteos, Casino, Extensible, Kick Plays, reglas de TTS, VideoShare, copia de seguridad, `kick_api` y `youtube_upload` (contra servidores falsos locales), importación de alertas, audio y VOD del Clipper, cadenas y lógica del Deck |
| La ventana completa se construye sin errores | 41 pestañas y páginas capturadas en tema claro y oscuro. `StreamerHub()` se construye en 4,08 s sin red |
| Servidor local con 10 fuentes para OBS | `logs/streamer_hub.log` (20/10/2026 03:06): los 10 puertos 3000-3009 levantan, más «Servidor corriendo» |
| Chat de Kick llegando en vivo | `backend/chat_history.json`: 200 mensajes de Kick entre las 03:08 y las 03:24 del 20/10/2026. El log registra un evento de Kick por Pusher a las 03:20 |
| Clipper (detección más editor) | El editor abre clips reales de la biblioteca del usuario, con vista "como va a salir" y subtítulos ya generados (captura `clipper_3_Editor`) |
| Sistema de diseño coherente | Solo 2 `setStyleSheet` en toda la app (los dos en `ui_theme.py`). Ningún neón, degradé ni glassmorphism en el código de estilos |
| Copia de seguridad con protección contra zip-slip | `backup.py:30-39`; tests en `test_backup.py` |
| Chaos Mod RDR2 | Fork del mod en `mods/ChaosModRDR` con commit «Control desde Streamer Hub»; `.asi` en `assets/mods/rdr2`; tests en `test_chaos_rdr2.py` |

---

## 4. Qué está roto o incompleto

**Declarado por el propio proyecto** (`backend/project_status.md:242-252`):

- **Escribir y moderar en Kick:** solo se probó contra un Kick falso. Falta una app real.
- **Subida a YouTube:** probada contra un servidor falso. Falta una cuenta real y el proyecto de Google Cloud.
- **Importar alertas de Streamlabs y StreamElements:** solo conexiones simuladas.
- **Clipper "Mi stream":** se probó con un OBS simulado.
- **Eventos de Kick** (subs, resubs, regalos, raids, follows, KICKs): salen de librerías de la comunidad y **falta confirmarlos en un stream real**. De ellos dependen alertas, puntos, Extensible, Chaos y reglas del Deck.
- **Aviso de versión** apagado (`update_check.py:20`, `UPDATE_URL = ""`).
- **Escribir y moderar en Twitch y YouTube:** no existe.
- **Importar o exportar páginas del Deck:** no existe.
- **Puntos:** falta el ranking en el overlay y las apuestas en predicciones.

**Encontrado en la auditoría:**

- **C-01 (crítico):** el bus Socket.IO local acepta eventos de cualquier web. Permite alertas y donaciones falsas o videos al aire (`server.js:940`).
- **C-06:** los botones deshabilitados `danger` y `ghost` se ven activos (`ui_theme.py:477`, `:489-498`).
- **Cortes de layout** al tamaño mínimo 1080×680 en Kick Plays y en VideoShare → Configuración.
- **Emojis en el registro de VideoShare** (`videoshare.py:273`, `:558`).
- **El paquete para repartir incluye `subathon.json`**, con nombres de seguidores (`tools/empaquetar.py:19-21`).
- **El mensaje de requisitos** apunta a `1_Instalar.bat`, pero en el repo el archivo es `0_Instalar.bat` (`requirements_check.py:28`).
- **Gift bombs de Twitch** sin vencimiento (`server.js:318`, `:649-661`).
- **TODO y FIXME:** no hay ninguno en el código (0 resultados). La deuda vive en `project_status.md`, no en comentarios.

---

## 5. Deuda técnica priorizada

1. **Seguridad del bus local** (C-01, C-04): validar el Origin y usar un token de sesión entre la app y Node.
2. **Integración con Kick por vías oficiales**: webhooks más un relay. Hoy depende de Pusher y de `kick.com/api/v1|v2` con un User-Agent falso.
3. **Secretos en texto plano:** usar `keyring`/DPAPI y sacar `obs_password` de la copia de seguridad.
4. **Empaquetado reproducible:**
   - versiones fijadas o lock (uv o pip-tools);
   - venv propio y Python embebido;
   - instalador firmado;
   - actualización real;
   - empaquetar por lista blanca.
5. **CI:** GitHub Actions con pytest, ruff y una configuración de ruff en el repo, más un smoke test de la UI.
6. **Desacoplar `StreamerHub`:**
   - un contenedor o registro de servicios en vez del objeto dios de 215 líneas en `__init__`;
   - ajustes con esquema (dataclasses o pydantic) en vez de un `dict` mutable compartido;
   - una sola fuente de configuración, en vez de que Python y Node reescriban `config.json`.
7. **Partir los archivos gigantes:** `clipper_ui.py` (1.766 líneas), `deck.py` (1.432), `deck_ui.py` (1.321), `games_ui.py` (1.179), y las 14 funciones de más de 100 líneas.
8. **Hilo de OBS:** las acciones del Deck y de las reglas fuera del hilo de la interfaz (C-07).
9. **Registro sin emojis:** que los motores emitan niveles y no emojis.
10. **Tests de la UI** (hoy hay 23 módulos al 0 %) y de `server.js`.
11. **Documentación desactualizada:**
    - rótulos japoneses apagados pero exigidos por el `CLAUDE.md`;
    - la regla sobre hilos y `QObject` no se cumple en PySide6 6.11;
    - falta un README para humanos.

---

## 6. Mapa de funcionalidades

| Feature | Estado | Notas |
|---|---|---|
| Chat unificado Kick / TikTok / Twitch / YouTube | 🟡 | Kick funciona hoy por Pusher no oficial (riesgo de rotura). TikTok y YouTube van por librerías no oficiales |
| Overlay de chat para OBS | ✅ | Escapa HTML; estilo propio |
| Alertas (overlay, personalización por tipo, sonido, imagen) | 🟡 | Las de Kick no se confirmaron en un stream real; Twitch y YouTube Super Chat sí tienen código maduro |
| Importar donaciones (Streamlabs, StreamElements) | 🟡 | Solo probado con simulaciones |
| TTS: SAPI, Piper neural y voces en línea | ✅ / 🟡 | SAPI y Piper sólidos. Las voces "Streamlabs" usan un endpoint ajeno con Referer falso: es un riesgo |
| Control Deck (3×12 teclas, hotkeys globales, cadenas) | ✅ | Probado con tests; las llamadas a OBS bloquean la UI |
| Integración con OBS (obs-websocket v5) | ✅ | Reconexión con backoff y tests con fake |
| Reglas por evento (automatizaciones) | 🟡 | Dependen de los eventos de Kick sin confirmar |
| VideoShare y pedidos de canciones | ✅ | Hace scraping de YouTube sin API key (riesgo de ToS) |
| Emotes de 7TV, combos y lluvia | ✅ | La API v3 de 7TV está archivada y puede cambiar |
| Ahora suena | ✅ | Sesiones multimedia de Windows |
| Votaciones, predicciones, metas y rankings | ✅ | 91 % de cobertura |
| Extensible (subathon) | 🟡 | La lógica está sólida (87 %); los follows y subs de Kick no se confirmaron |
| Puntos del canal y sorteos | ✅ | Le falta el ranking en el overlay y las apuestas |
| Casino del chat | ✅ | |
| Chaos Mod GTA SA y RDR2 | ✅ | Requiere el mod (fork GPL-3 sin publicar) |
| Kick Plays | ✅ | La protección por título de ventana se puede falsear |
| Escribir y moderar en Kick (API oficial) | 🟡 | Solo probado con un Kick falso; exige que el usuario cree una app de desarrollador |
| Escribir y moderar en Twitch y YouTube | ❌ | Pendiente |
| Clipper en vivo (canales de Kick) | 🟡 | Funciona; usa la API no oficial y baja streams de terceros (riesgo de copyright) |
| Clipper de VODs (picos de chat y voz) | ✅ | Probado por el autor en VODs largos |
| Editor vertical, subtítulos (faster-whisper) y exportación | ✅ | |
| Subida a YouTube | 🟡 | Solo contra un servidor falso |
| Resumen del directo | ✅ | |
| Copia de seguridad e importación | ✅ | Exporta la contraseña de OBS en texto plano |
| Inicio con Windows y bandeja | ✅ | |
| Instalador y distribución | 🟡 | Zip con `.bat` y winget; sin firma, sin versiones fijadas, sin venv |
| Auto-actualización | ❌ | Apagada (`UPDATE_URL = ""`) |
| Accesibilidad (teclado, contraste, lector de pantalla) | ❌ | Ver `AUDITORIA_UI.md` |
| Localización | 🟡 | Solo español rioplatense, con textos en inglés en las teclas del Deck |
| CI y tests automáticos en cada cambio | ❌ | |

---

## 7. Brecha para ser una app competente

### 7.1 Qué hace el mercado (datos al 2026-10-20)

| App | Kick | Modelo | Qué ofrece |
|---|---|---|---|
| **Streamer.bot** | Sí. API oficial, con eventos por webhooks que reenvía su sitio (login obligatorio). Nativo desde la v1.0; Rewards y Gifted desde la 1.0.3 (12/01/2026) | Gratis, con perks en Patreon | Unos 467 triggers, scripting en C#, OBS v4/v5, plugin oficial de Stream Deck, HTTP/WS. Windows |
| **StreamElements** | Sí. Chatbot en Kick desde el 07/04/2025 y KICKs desde el 13/09/2026 | Cloud, gratis | Comandos, alertas, loyalty y overlays web. La moderación en Kick es más limitada que en Twitch |
| **Mix It Up** | Sí: chat, channel points, KICKs y subs. No documenta el método | Escritorio, Patreon | Comandos, eventos y auto-update al iniciar. Bugs conocidos: subs siempre como Tier 1 y eventos una vez por usuario |
| **Botrix** | Sí (login con Kick) | Cloud más extensión de Chrome, premium opcional | Moderación, comandos, timers, alertas, puntos, TTS, clips, minijuegos, canciones y overlay de chat |
| **Streamlabs** | Sí desde el 29/01/2025 | Escritorio más Cloudbot | Alertas, widgets (media share, polls, ruleta) y go-live sin stream key |
| *Otros* | Lumia Stream (Kick, multichat, luces, desde USD 5,99/mes). Social Stream Ninja (GPL-3, multichat, Kick parcial) | | |

Fuentes:
- streamer.bot/features, streamer.bot/changelogs/v1.0.3, docs.streamer.bot/guide/platforms/kick.
- docs.streamelements.com/changelog (13/09/2026).
- mixitup.bot/docs/platforms/kick.
- Chrome Web Store de Botrix.
- streamlabs.com/content-hub (anuncio de Kick).
- lumiastream.com/pricing.
- github.com/steveseguin/social_stream.

**Lo que dice la API oficial de Kick** (docs.kick.com):
- OAuth 2.1 con PKCE.
- Scopes de chat, moderación, rewards, KICKs y eventos.
- Eventos **solo por webhooks** con URL pública y firma RSA.
- No hay WebSocket oficial: KickDevDocs #20 está en *backlog*.
- No hay evento de raids (#102 abierto).

**Situación de Pusher:** la comunidad reporta que Kick migró su chat web a Centrifugo alrededor del 13/10/2026 (issues de AxelChat, ghost-chat y Kick.bot).

### 7.2 Qué le falta a Streamer Hub

| Brecha | Área | Clasificación |
|---|---|---|
| Eventos de Kick por la API oficial (webhooks más relay o túnel) en vez de Pusher | Funcionalidad y estabilidad | **Imprescindible** |
| No exigir que cada streamer cree su app de Kick y su proyecto de Google Cloud: app propia del producto con PKCE y relay | UX y distribución | **Imprescindible** |
| Cerrar el bus local (Origin más token) | Seguridad | **Imprescindible** |
| Instalador firmado, Python y Node embebidos, versiones fijadas y auto-actualización | Distribución | **Imprescindible** |
| Secretos en el almacén de Windows | Seguridad | **Imprescindible** |
| Comandos personalizados y timers del bot (Botrix y StreamElements los tienen; Streamer Hub tiene comandos fijos por herramienta) | Funcionalidad | **Imprescindible** |
| Accesibilidad básica (foco, contraste, nombres) y layout sin cortes al tamaño mínimo | UX | **Imprescindible** |
| Moderación automática (filtros de spam, links, mayúsculas) | Funcionalidad | **Imprescindible** para competir con Botrix |
| Soporte: Discord, documentación pública, reportes de errores (log exportable) | Soporte | **Imprescindible** para tener usuarios |
| Integración con Stream Deck físico (plugin o WebSocket) | Funcionalidad | Diferenciador |
| Scripting y extensiones (acciones HTTP, webhooks salientes) | Funcionalidad | Diferenciador |
| Clipper con IA (picos de chat y voz, vertical, subtítulos) | Funcionalidad | **Diferenciador fuerte**: casi ningún competidor de escritorio lo trae integrado |
| Chaos Mod y Kick Plays nativos | Funcionalidad | **Diferenciador** (nicho) |
| Identidad visual sobria y producto 100 % en español rioplatense | UX y marca | **Diferenciador**: ninguno de los 5 competidores está localizado al español |
| Escribir y moderar en Twitch y YouTube | Funcionalidad | Nice-to-have (el foco es Kick) |
| Monetización: tier "apoyo" (Patreon) con backups en la nube o temas | Monetización | Nice-to-have, y solo después de resolver la parte legal |
| Versión para macOS y Linux | Distribución | Nice-to-have (hoy depende de ctypes, SAPI y PowerShell, que son solo de Windows) |

---

## 8. Roadmap recomendado

### Fase 0: arreglos críticos (1-2 semanas)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Validar Origin en Socket.IO (`allowRequest`) y token de sesión entre la app y Node para los eventos privilegiados (C-01) | S | — |
| Validar `POST /api/config` con lista blanca (C-04) | S | Token de C-01 |
| QSS: variantes `:disabled` de `danger` y `ghost` (C-06) | S | — |
| Empaquetado por lista blanca; sacar `subathon.json`, `.ruff_cache` y datos de terceros (C-05) | S | — |
| Secretos a `keyring` (OBS, Kick, YouTube, Streamlabs, StreamElements) y `obs_password` fuera del zip | M | — |
| Grabar payloads reales de eventos de Kick en un directo (`tools/backend/kick-spy.js`) y convertirlos en tests de contrato de `kick_events.js` | S | Un directo propio |
| Aviso de permisos o derechos de autor en el Clipper al vigilar o subir canales ajenos | S | — |

### Fase 1: MVP sólido (4-6 semanas)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Relay mínimo propio (Cloudflare Worker o similar) para webhooks oficiales de Kick, con la app conectada por WebSocket al relay y Pusher solo como plan B | L | Fase 0 (token) y una app de Kick del producto |
| App de Kick "Streamer Hub" con PKCE sin secret del usuario, y onboarding de 3 o 4 pasos (Kick, OBS, overlays, alerta de prueba) | M | Relay |
| CI: GitHub Actions con pytest, ruff (config en `pyproject.toml`), pyright básico y smoke test de la UI offscreen | S | — |
| Lock de dependencias (uv), venv propio e instalador (Inno Setup o MSIX) con Python embebido y Node portable | M | — |
| Auto-actualización (JSON firmado más descarga verificada) | M | Instalador |
| Layout responsivo a 1080×680 (Kick Plays, VideoShare) y accesibilidad (foco en el índice, contraste de `ink_3`, nombres accesibles, tarjetas con teclado) | M | — |
| Worker de OBS fuera del hilo de la interfaz (C-07) | S | — |
| Motores sin emojis (niveles más texto) | S | — |
| README para humanos y política de datos (qué se guarda de los espectadores y por cuánto tiempo) | S | — |

### Fase 2: competitividad (6-10 semanas)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Comandos personalizados y timers del bot, con variables | M | Fase 1 |
| Moderación automática (links, spam, mayúsculas, palabras) por la API oficial | M | Relay y scope `moderation:*` |
| Channel Rewards oficiales de Kick (crear, aceptar y rechazar canjes) | M | Relay |
| Desacoplar `StreamerHub` (registro de servicios) y ajustes con esquema | L | CI |
| Partir `clipper_ui`, `deck` y `games_ui`, y tests de la UI | M | CI |
| Comunidad y soporte: Discord, documentación pública, exportar el log desde la app | S | — |

### Fase 3: diferenciación (continuo)

| Tarea | Esfuerzo | Depende de |
|---|---|---|
| Clipper como producto estrella: publicación programada, plantillas de subtítulos, Shorts y Reels; solo para contenido propio o con permiso | L | Verificación de la app de Google |
| Plugin o integración con Stream Deck físico | M | Fase 2 |
| Acciones HTTP y webhooks salientes (extensibilidad) | M | Fase 2 |
| Publicar el fork GPL-3 de ChaosModRDR con su código fuente y un catálogo de efectos "argentinos" como marca | S | — |
| Tier de apoyo opcional (backups en la nube y temas extra) | M | Fase 1 de distribución |

---

## 9. Riesgos y bloqueos

**Plataforma (Kick)**
- La lectura de chat y eventos usa Pusher y endpoints no documentados, con un User-Agent falso.
- Eso choca con los ToS de Kick (§1.4 k, l, m; versión del 23/03/2026).
- La comunidad reporta la migración a Centrifugo. En esta instalación seguía funcionando el 20/10/2026, pero el riesgo de corte es inminente.
- **Bloqueo:** la vía oficial exige URL pública (relay), es decir, infraestructura y costo.

**Plataformas secundarias**
- **TikTok:** `tiktok-live-connector` es ingeniería inversa.
- **YouTube:** chat y búsqueda por scraping.
- **Streamlabs Polly:** se usa con Referer falso.
- **7TV:** API v3 archivada.
- Cualquiera de ellas puede cortarse sin aviso.

**Legal**
- **Derechos de autor:** el Clipper permite bajar y re-subir contenido de otros canales.
- **GPL-3:** el `.asi` del fork se distribuye sin el código fuente publicado.
- **SDK de ScriptHook RDR2:** no es redistribuible (`mods/_sdk/rdr2_sdk/readme.txt:1`).
- **Datos de espectadores:** chat, puntos y follows se guardan sin una política explícita.

**Seguridad**
- C-01: cualquier web puede inyectar contenido al aire.
- Secretos en texto plano.

**Técnicos**
- Proyecto de una sola persona con un objeto dios y archivos de más de 1.000 líneas, sin CI.
- Se desarrolla en Python 3.14 y el instalador usa 3.12, sin probar esa combinación.
- Windows-only por diseño: ctypes, SAPI, PowerShell, `RegisterHotKey`, `SendInput`.

**Producto**
- La fricción de onboarding (crear apps de desarrollador en Kick y Google) bloquea la adopción por streamers no técnicos.

---

## 10. Próximos 5 pasos (ordenados por impacto y esfuerzo)

1. **Cerrar el bus local** (S, impacto crítico). `allowRequest` que valide el Origin, más un token de sesión pasado por variable de entorno de la app a Node, exigido para todos los eventos que el servidor reemite.
2. **Confirmar los eventos de Kick en un directo real** (S). Correr `kick-spy.js`, guardar los payloads como fixtures y corregir `kick_events.js`. Hoy alertas, puntos, Extensible y reglas dependen de nombres de evento no verificados.
3. **CI y lock** (S). Un `pyproject.toml` con ruff y pytest, GitHub Actions en cada push, y `uv lock` o `pip-tools` para fijar las versiones.
4. **Arreglos visibles de la UI** (S). QSS `:disabled` de `danger`/`ghost`, cortes a 1080×680 en Kick Plays y VideoShare, emojis del registro, contraste de `ink_3` y foco del índice.
5. **Decidir la estrategia oficial de Kick** (M, de diseño). Un prototipo de relay con webhooks (Cloudflare Worker) y una app de Kick del producto con PKCE. Es lo que habilita distribuir la app a otros streamers sin depender de Pusher ni de que cada uno cree una app.
