"""Ayuda de Chaos Mod y Kick Plays."""
from __future__ import annotations


import ui_kit as ui
from games_common import (  # noqa: F401
    PLATFORMS,
    CONNECTION_NOTES,
)


class GamesInfoMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Ayuda
    # ------------------------------------------------------------------
    def create_info_page(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Chaos Mod · GTA San Andreas")
        doc.paragraph("La app reemplaza a la KickChaosGUI: el mod del juego se conecta a la app y el chat "
                      "vota cada ronda entre tres efectos.")
        doc.steps([
            "Instalá el mod (TrilogyChaosMod.SA.asi y su .toml) en la carpeta del GTA San Andreas.",
            "En **Ronda**, tocá **Iniciar Chaos** y abrí el juego: se conecta solo.",
            "El chat vota con `1`, `2` o `3`. Con *La app* cuentan los votos de Kick, TikTok, Twitch y YouTube.",
            "Para que el mod no cuente los votos de Kick por su cuenta, elegí su archivo .toml en "
            "**Pantalla → Archivo del mod** y poné `ChatroomId = 0` con el botón. Con *La app* los votos "
            "de Kick llegan por el MultiChat, así que el mod no necesita conectarse a Kick.",
            "En **Pantalla** está el **overlay para OBS** (opciones numeradas, gravedad, votos y tiempo) y "
            "el interruptor para ver o no la votación dentro del juego.",
            "En **Efectos** elegís cuáles pueden salir, su gravedad y su frecuencia, y podés lanzar uno a mano.",
        ])
        doc.note("El canje de fuego rápido (por defecto «Rapid Fire») dispara 15 segundos de efectos al azar.")
        doc.heading("Reglas")
        doc.bullets([
            "**Gravedad:** cada efecto es suave, normal, fuerte o extremo, y dura según eso (por defecto "
            "60, 45, 30 y 20 segundos). Unos peatones girando duran un minuto; que todos ataquen a CJ, "
            "medio minuto.",
            "**Frecuencia:** común, raro o muy raro. Los que matan a CJ o cortan la partida vienen como raros.",
            "**Sin repetidos:** un efecto que estuvo en la votación no vuelve hasta pasadas unas rondas.",
            "**Metaefectos:** a veces una opción cambia las reglas de la próxima votación: votos ocultos, "
            "gana el menos votado, doble caos o votación relámpago. *Triple caos* lanza tres efectos al instante.",
            "**Eventos del stream:** un sub, una donación o un raid pueden lanzar un efecto (suave, al azar "
            "o heavy) o el fuego rápido, con un mínimo por tipo.",
        ])
        lay.addWidget(doc)
        lay.addStretch(1)
        return body

    def create_kickplays_info(self):
        body, lay = ui.page_body()
        doc = ui.DocSheet()
        doc.heading("Kick Plays")
        doc.paragraph("El chat juega: cada comando del chat aprieta teclas en el juego, como Twitch Plays.")
        doc.bullets([
            "**Anarquía:** se ejecuta cada comando que llega, con un máximo por segundo y cooldown por usuario.",
            "**Democracia:** el chat vota durante unos segundos y se ejecuta el comando más votado.",
            "Elegí la **ventana del juego** (con *Detectar*): solo se mandan teclas si el juego es la ventana "
            "activa, así el chat nunca escribe en otro programa.",
            "Los presets traen comandos para GTA San Andreas, emuladores (mGBA) y juegos con WASD; "
            "la tabla se puede editar.",
            "Agregá el **Link para OBS** como fuente de navegador para mostrar los comandos en pantalla.",
        ])
        doc.note("Algunos juegos que corren como administrador no aceptan teclas de programas comunes: "
                 "en ese caso abrí la app como administrador.")
        lay.addWidget(doc)
        lay.addStretch(1)
        return body
