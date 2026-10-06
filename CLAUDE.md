# Streamer Hub

App de escritorio (PySide6, `streamer_hub.pyw`) que une las herramientas de stream de Uplifto.
Lanza el servidor Node (`backend/server.js`) y se conecta a él por Socket.IO.
Arquitectura y pendientes: [backend/project_status.md](backend/project_status.md).

- Hablamos en español.
- `streamer_hub.pyw` usa finales de línea CRLF.
- Los ajustes de la app van en `hub_settings.json` (vía `hub_settings.py`), no en
  `backend/config.json`: Node reescribe config.json con lo que tiene en memoria.

## ✅ Checklist al añadir una herramienta nueva

Cada herramienta con fuente de navegador para OBS tiene **su propio puerto local**,
configurable en *Settings → Puertos Locales*. Al sumar una herramienta:

1. **Registrarla en `backend/tools.json`** con `name`, `defaultPort` (el siguiente libre:
   3000 MultiChat, 3001 VideoShare, 3002...), `publicDir` y `obsPath`.
   Con eso server.js le levanta su servidor y aparece sola en Settings → Puertos Locales.
2. **Sus archivos web van en `backend/public_<herramienta>/`**, no en `backend/public/`
   (esa carpeta es del MultiChat). En las páginas, `io()` sin URL, para que se conecte a su propio puerto.
3. **Links en la app:** usar `obs_url("<id>")` / `tool_url("<id>", "/ruta")`, nunca
   `localhost:3000` fijo. Si muestra su link para OBS, guardar el QLineEdit en
   `self.obs_link_fields["<id>"]` para que se actualice al cambiar el puerto.
4. **Eventos de Socket.IO:** registrarlos en `onSocketConnection` de server.js y
   reemitir con `io.emit`, que llega a todos los puertos (la app está conectada al del MultiChat).
5. Herramientas sin fuente de navegador (como el TTS) no necesitan puerto: saltear 1–4.
6. Sus ajustes van en `DEFAULTS` de `hub_settings.py`.
7. Actualizar "Fuentes para OBS" en `backend/project_status.md`.
