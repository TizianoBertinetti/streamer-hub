# Streamer Hub

App de escritorio (PySide6, `streamer_hub.pyw`) que une las herramientas de stream de Uplifto.
Lanza el servidor Node (`backend/server.js`) y se conecta a él por Socket.IO.
Arquitectura y pendientes: [backend/project_status.md](backend/project_status.md).

- Hablamos en español.
- En la carpeta principal queda solo `streamer_hub.pyw`; todo el resto del código Python (y los
  `.ps1`) va en `app/`. Los ajustes, `assets/`, `backend/` y `logs/` siguen en la principal: para
  armar una ruta a ellos, `from hub_paths import ROOT` (no `__file__`, que apunta a `app/`).
- `streamer_hub.pyw` usa finales de línea CRLF.
- Tests: `pytest` (en `tests/`; ver README). Corren en CI con GitHub Actions; la lógica nueva va con su test.
- Los ajustes de la app van en `hub_settings.json` (vía `app/hub_settings.py`), no en
  `backend/config.json`: Node reescribe config.json con lo que tiene en memoria.

## ✅ Checklist al añadir una herramienta nueva

Cada herramienta con fuente de navegador para OBS tiene **su propio puerto local**,
configurable en *Ajustes → Puertos y fuentes para OBS*. Al sumar una herramienta:

1. **Registrarla en `backend/tools.json`** con `name`, `defaultPort` (el siguiente libre:
   3000 MultiChat, 3001 VideoShare, 3002 Alertas, 3003 Kick Plays, 3004 Emotes, 3005 Ahora suena, 3006 Casino, 3007 Chaos Mod, 3008 Votaciones y metas, 3009 Extensible, 3010 Personajes IA...), `publicDir` y `obsPath`.
   Con eso server.js le levanta su servidor y aparece sola en Ajustes → Puertos y fuentes para OBS.
2. **Sus archivos web van en `backend/public_<herramienta>/`**, no en `backend/public/`
   (esa carpeta es del MultiChat). En las páginas, `io()` sin URL, para que se conecte a su propio puerto.
   Para el estilo, cargar `/shared/overlay.css` (`backend/public_shared/`, servido en todos los
   puertos): colores, fuentes, sello (`.seal`) y animaciones, iguales a los de la app.
3. **Links en la app:** usar `obs_url("<id>")` / `tool_url("<id>", "/ruta")`, nunca
   `localhost:3000` fijo (las URLs usan `127.0.0.1`: el servidor escucha solo ahí). Para mostrar su link para OBS, `self.obs_link("<id>")`: devuelve
   un campo con botón Copiar que se actualiza solo al cambiar el puerto (también aparece
   en *Ajustes → Puertos y fuentes para OBS*, que recorre `tools.json`).
4. **Eventos de Socket.IO:** registrarlos en `onSocketConnection` de server.js y
   reemitir con `io.emit`, que llega a todos los puertos (la app está conectada al del MultiChat).
5. Herramientas sin fuente de navegador (como el TTS, el Control Deck o el Clipper) no necesitan puerto: saltear 1–4.
6. Sus ajustes van en `DEFAULTS` de `hub_settings.py`.
7. Actualizar "Fuentes para OBS" en `backend/project_status.md`.
8. **Interfaz:** sus pestañas van en `app/<herramienta>_ui.py`, en una clase `XxxUI(QObject)` que recibe
   la ventana como `hub` (`super().__init__(hub)`); nada de métodos de pantalla en `streamer_hub.pyw`.
   Que sea `QObject` importa. Una señal emitida desde otro hilo (OBS, Socket.IO, red) corre en el hilo
   del receptor si el receptor es un método de un `QObject`; si es una función, una lambda o un método de
   una clase común, corre en el hilo del objeto que *emite* la señal. Por eso: las señales que cruzan hilos
   van en un `QObject` creado en el hilo de la interfaz (como `sio_signals` o `_on_main_thread` del Deck), y
   lo que toca widgets se conecta a métodos de un `QObject` de la interfaz. Desde un hilo de Python nunca
   se toca un widget directo (ni con `QTimer.singleShot`, que fuera del hilo de Qt no se dispara).
   Sumarla a la lista `tools` de `StreamerHub.build_ui` (clave, número, título, descripción, pestañas,
   ayuda y vista previa) dentro de la sección del índice que le toque (*En vivo*, *En pantalla*, *El chat
   juega*, *Después del directo*: se usa durante el directo, se ve en OBS, el chat la juega o se usa al
   terminar), y renumerar las que siguen; con eso aparece
   en el índice lateral. Agregar su tarjeta en `descriptions` de `create_home_page` (en el mismo orden).
   Seguir *Diseño de la interfaz*.

## 🎨 Diseño de la interfaz (obligatorio para todo lo nuevo)

Estilo **japonés de los 90, sobrio y profesional**: papel washi, tinta sumi y un sello
bermellón; tema oscuro de laca negra. **Nada de cyberpunk, neón, futurista ni Y2K**
(cromados, brillos, degradés, translúcidos), ni emojis en títulos o botones.
El skill `desktop-ui-design` tiene la dirección de arte completa.

- **Fuente de verdad:** el paquete `uplifto-ui` (repo TizianoBertinetti/uplifto-ui; la app lleva
  una copia en `app/uplifto_ui/` que no se edita: se cambia en uplifto-ui y se vuelve a copiar con su
  `copiar_a_app.py`): paletas `light`/`dark`, fuentes, hoja de estilos QSS y componentes, la
  misma copia para Streamer Hub, Mic Relay y Postulaciones. `app/ui_theme.py` y `app/ui_kit.py`
  son envoltorios: se importan igual que antes. No usar `setStyleSheet` con colores fijos ni hex
  sueltos: los colores salen de `theme.color("token")` o del QSS. Un estilo solo de Streamer Hub
  va en `_EXTRA_QSS` de `app/ui_theme.py`; uno que sirve a cualquier app, en uplifto-ui. Se prueba
  en los dos temas.
- **Armar pantallas con el kit:** `ui.page_body()` + `ui.columns()` + `ui.Panel("Título")`; formularios con `ui.FormGrid`; botones con `ui.button` (una sola acción
  `"primary"` por panel; acciones del título del panel `"ghost"` + `size="small"`); estados
  con `self.status_badge("clave")` + `self.set_status(clave, "ok"|"warn"|"error"|"idle", texto)`;
  mensajes de resultado con `ui.status_text` / `ui.set_status_text`; aclaraciones con
  `ui.note` (※); la ayuda de cada herramienta con `ui.DocSheet` (se abre con el botón «Ayuda» del encabezado, no va como pestaña); la vista previa de un overlay va como `side` de la herramienta (botón «Vista previa»), no como pestaña; registros con `ui.log_list` +
  `ui.append_log` (marcas ○ △ ×).
- **Textos:** español rioplatense, cortos, sin emojis ni caracteres japoneses (se abandonaron
  los rótulos japoneses; del estilo quedan los colores, la tipografía y las marcas ○ △ × ※).
- **Propiedades dinámicas:** no usar nombres que ya existen en QWidget (`size`, `enabled`…):
  `setProperty` falla callado. Tras cambiar una usada en el QSS, `ui.repolish(widget)`.
- **Widgets pintados a mano** (como las teclas del Deck): leer colores de `theme` en
  `paintEvent` y conectar `theme.changed` a `update`.
- **Probar** cada pantalla en tema claro y oscuro y a 1080×680 (tamaño mínimo de la ventana).
