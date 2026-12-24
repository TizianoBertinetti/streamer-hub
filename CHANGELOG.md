# Cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/). La versión sale de `Cargo.toml`
(`[workspace.package]`): es la que muestra la app, la del `.exe` y la del instalador.

## [0.1.0] - sin publicar

Primera versión pública (beta). El chat, el Clipper, Kick Plays y Chaos Mod ya se usaron de verdad; las demás herramientas
todavía no se probaron en un directo real y la app las marca como «Experimental».

### Incluye

- Chat unificado de Kick, Twitch, YouTube y TikTok.
- Alertas, overlays para OBS, Lienzo y temas.
- Texto a voz con voces de Windows, neuronales y en línea.
- Clipper, Personajes IA, puntos, casino, sorteos, votaciones, comandos, VideoShare, canciones, Kick Plays,
  Control Deck y Chaos Mod.
- Instalador por usuario (no pide permisos de administrador), con el motor de las voces neuronales.
- Visita guiada en el primer arranque: señala en la propia ventana qué tocar para conectar el canal y OBS.
- Aviso de versión nueva, que se apaga en Ajustes → Versión.
- Pantalla de requisitos en Inicio: dice qué falta (ffmpeg, edge-tts, etc.) sin instalar nada.
- Copia de seguridad con los archivos cargados en cada herramienta; lee también las copias de la versión en Python.

### Sin firma

El instalador y el `.exe` todavía no están firmados: Windows puede mostrar el aviso de SmartScreen.
