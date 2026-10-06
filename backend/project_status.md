# 🦭 Streamer Hub (MultiChat de Uplifto) - Project Status

**Ubicación:** `E:\Proyectos\Uplifto's stream utilities\streamer_hub`

## Arquitectura
- `streamer_hub.pyw` — app de escritorio (PySide6). Panel de control: lanza y vigila el
  servidor Node, se conecta por Socket.IO y maneja VideoShare y TTS.
- `backend/server.js` — servidor Node: une los chats de Kick, TikTok, Twitch y YouTube y
  los emite por Socket.IO. Sirve las fuentes de navegador para OBS en `backend/public/`.
- `tts.py` + `tts_worker.ps1` — TTS con voces SAPI de Windows (64 y 32 bits).
- `videoshare.py` — cola de videos pedidos por chat; se reproducen en `public_videoshare/`.
- `backend/tools.json` — herramientas con fuente de navegador; cada una tiene su puerto
  (editable en Settings → Puertos Locales, guardado en `config.json` → `ports`).
  Checklist para sumar herramientas nuevas: `CLAUDE.md`.
- `hub_settings.py` — ajustes de la app en `hub_settings.json` (no versionado).

## Fuentes para OBS (puertos por defecto)
- `http://localhost:3000/` — MultiChat (chat unificado).
- `http://localhost:3001/` — reproductor de VideoShare.

## ✅ Hecho
- Chat unificado de 4 plataformas con badges, emotes de Kick y 7TV, alertas.
- El servidor arranca con la app, logs visibles en el dashboard, limpieza de servidores huérfanos.
- TTS: comandos por voz, canjes de Kick, permisos, cooldown, filtros, cola con omitir/pausa.
- VideoShare: YouTube/Shorts/TikTok (incluye links cortos), anti-spam, auto-avance en OBS.
- Un puerto local por herramienta, configurable desde Settings.

## 🐛 Pendiente / ideas
- TikTok y YouTube no reintentan si el streamer todavía no está en vivo.
- Texto fijo en `public/script.js` (mención a "julkarr", ID del set de 7TV) → pasar a config.
- Escapar `username`/`title`/`color` en `public/script.js` (se insertan con innerHTML).
- Botones `-`/`X` de las ventanas retro no hacen nada.
- Settings (perfil de Kick) y modo oscuro no se guardan.
- Decidir si se mantienen `dashboard.html` y `terminal.html` (duplican la app).
- El servidor escucha en todas las interfaces; evaluar limitarlo a 127.0.0.1.
