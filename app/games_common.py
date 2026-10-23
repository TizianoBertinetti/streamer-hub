"""Lo que comparten las pestañas de los juegos del chat (Chaos Mod y Kick Plays)."""
from __future__ import annotations




PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))

CONNECTION_NOTES = {
    "sa": "El mod (TrilogyChaosMod.SA.asi) se conecta solo a la app cuando el Chaos está iniciado y el "
          "juego abierto. El puerto tiene que coincidir con Chaos.GUIWebsocketPort del archivo .toml del "
          "mod. Cerrá la KickChaosGUI: usan el mismo puerto.",
    "rdr2": "La app se conecta sola al mod (ChaosMod.asi, versión para Streamer Hub) cuando el Chaos está "
            "iniciado y el juego abierto, y el mod se prende solo: no hace falta F7. Instalalo desde la "
            "pestaña Pantalla. El puerto tiene que coincidir con «port» de ChaosMod/config.json.",
}
