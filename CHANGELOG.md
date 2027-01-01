# Cambios

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/). La versión sale de `Cargo.toml`
(`[workspace.package]`): es la que muestra la app, la del `.exe` y la del instalador.

## [0.1.0] - sin publicar

Primera versión pública (beta). El chat, el Clipper, Kick Plays y Chaos Mod ya se usaron de verdad; las demás herramientas
todavía no se probaron en un directo real y la app las marca como «Experimental».

### Incluye

- Chat unificado de Kick, Twitch, YouTube y TikTok.
- Alertas, overlays para OBS y temas.
- Lienzo: todos los overlays, textos e imágenes en una sola fuente de OBS, acomodados arrastrando.
- Texto a voz con voces de Windows, neuronales y en línea.
- Clipper, Personajes IA, puntos, casino, sorteos, votaciones, comandos, VideoShare, canciones, Kick Plays,
  Control Deck y Chaos Mod.
- Clipper: bandejas para revisar los clips con el teclado y un editor en una sola pantalla, con línea de tiempo por pistas,
  subtítulos palabra por palabra, efectos de sonido, pitido para las malas palabras, logo propio y placa con tus redes.
- Clipper: elige los momentos según el tamaño del canal y lo que se dice, propone el nombre y dónde está la cámara, y baja
  con un botón lo que le falte.
- Clipper: video largo, que escucha un stream entero, propone historias con principio y final y deja retocar el guion antes de
  armarlo. Con los subtítulos de Kick, escuchar un VOD tarda menos de un minuto. Usa tu clave de Gemini u OpenAI.
- Clipper: recopilaciones, que unen los mejores momentos en un video horizontal con capítulos para YouTube.
- El precio de cada modelo de IA, al elegirlo.
- Instalador por usuario (no pide permisos de administrador), con el motor de las voces neuronales. Al desinstalar
  pregunta si borrar la configuración.
- Pantalla Directo, para tener a mano durante la transmisión: el chat, tus botones y lo que está en juego.
- Primeros pasos al abrirla por primera vez: cargar el canal y llevar el chat y las alertas a OBS.
- En la bandeja, la ventana se cierra sola al minuto para gastar menos; todo lo demás sigue andando.
- Aviso de versión nueva, que se apaga en Ajustes → Versión.
- En Directo, qué falta instalar (ffmpeg, edge-tts, etc.) y cómo conseguirlo. No instala nada sola.
- Copia de seguridad con los archivos cargados en cada herramienta; lee también las copias de la versión en Python.

### Sin firma

El instalador y el `.exe` todavía no están firmados: Windows puede mostrar el aviso de SmartScreen.
