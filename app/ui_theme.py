"""Sistema de diseño de Streamer Hub.

El tema y los componentes viven en el paquete `uplifto-ui` (una sola copia para todas las apps
de Uplifto: https://github.com/TizianoBertinetti/uplifto-ui). Acá va solo lo propio de Streamer Hub:
inicial del sello y los estilos de sus pantallas.
Un estilo que sirve para cualquier app se agrega en uplifto-ui, no acá.
"""

from uplifto_ui import configure
from uplifto_ui.theme import (  # noqa: F401  (lo usan las pantallas)
    BASE_FONT_PX,
    FONT_STACKS,
    PALETTES,
    STATES,
    Theme,
    app_icon,
    build_palette,
    build_stylesheet,
    icon_path,
    paint_seal,
    theme,
)


# Estilos de pantallas propias de Streamer Hub (teclas del Deck, Ahora suena, votaciones, Subathon, Clipper)
_EXTRA_QSS = r"""
#keyCap {
    font-family: "${f_mono}"; font-size: 22px; font-weight: 700; color: ${ink};
    background: ${key_face}; border: 1px solid ${line_strong}; border-bottom: 3px solid ${key_edge};
    padding: 10px 22px; min-width: 120px;
}
#coverArt { background: ${field_ro}; border: 1px solid ${line_strong}; color: ${shu};
            font-family: "${f_jp}"; font-size: 30px; font-weight: 700; }
#keyGear { background: transparent; border: none; color: ${ink_3}; padding: 0px; font-size: 16px; }
#keyGear:hover { color: ${ink}; background: ${hover}; }
#keyGear[onShu="true"] { color: ${on_shu}; }
#keyGear[onShu="true"]:hover { background: ${shu_hover}; }
#bigTime { font-family: "${f_display}"; font-size: 40px; color: ${ink}; }
#voteNum { font-family: "${f_display}"; font-size: 12px; color: ${paper}; background: ${ink}; padding: 1px 6px 2px 6px; }
#voteName { font-weight: 600; }
#voteCount { font-family: "${f_terminal}"; font-size: 13px; color: ${ink_2}; }
#subathonTime { font-family: "${f_display}"; font-size: 48px; color: ${ink}; }
#subathonTime[state="paused"], #subathonTime[state="ended"], #subathonTime[state="idle"] { color: ${ink_3}; }
#clipPreview { background: ${preview_bg}; border: 1px solid ${line_strong}; color: ${preview_ink}; }"""

# "U" por *Uplifto*
configure("streamer_hub_ui", seal_char="U", seal_font="ui", extra_qss=_EXTRA_QSS)
