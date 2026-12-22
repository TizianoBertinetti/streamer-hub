# Mod de RDR2 (Chaos Mod)

`ChaosMod.asi` es un fork de [ChaosModRDR](https://github.com/clixff/ChaosModRDR) de clixff, modificado
para que lo controle Streamer Hub en lugar de Twitch y con efectos nuevos.

- Licencia: GPL-3.0 (texto completo en `LICENSE-ChaosMod.txt`). No está cubierto por la licencia MIT del
  resto del repositorio.
- Código fuente de este binario: <https://github.com/TizianoBertinetti/ChaosModRDR>, rama `streamer-hub`
  (commit `43e342f` más el rechazo de conexiones desde páginas web: `src/origin.h`, `server.cpp`, `app.cpp` y el
  proyecto). PENDIENTE: esos cambios no están commiteados; antes de publicar la release hay que commitearlos,
  subirlos y anotar acá el commit. Ahí está también `PROTOCOL.md`, el protocolo entre el mod y el Hub.
- El binario incluye WebSocket++, Asio y RapidJSON: sus licencias están en los `LICENSE-*.txt` de esta carpeta.
