"""Tests del sistema de diseño (ui_theme.py): paletas completas, contraste legible y hoja de estilos."""
import re

import pytest
from PySide6.QtWidgets import QApplication

from uplifto_ui.theme import _state_key
from ui_theme import PALETTES, STATES, build_stylesheet, theme

app = QApplication.instance() or QApplication([])

HEX = re.compile(r"^#[0-9A-Fa-f]{6}$")


def luminance(color):
    channels = [int(color[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    channels = [c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4 for c in channels]
    return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2]


def contrast(a, b):
    la, lb = luminance(a), luminance(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


def test_both_themes_define_the_same_tokens():
    assert set(PALETTES) == {"light", "dark"}
    assert set(PALETTES["light"]) == set(PALETTES["dark"])


@pytest.mark.parametrize("mode", sorted(PALETTES))
def test_every_token_is_a_hex_color(mode):
    bad = {k: v for k, v in PALETTES[mode].items() if not HEX.match(v)}
    assert not bad


@pytest.mark.parametrize("mode", sorted(PALETTES))
def test_text_is_readable_on_its_background(mode):
    p = PALETTES[mode]
    # Texto normal: WCAG AA (4.5:1). El terciario (rótulos chicos de apoyo) y el texto en negrita
    # de los botones principales piden al menos 3:1.
    pairs = [("ink", "paper"), ("ink", "panel"), ("ink_2", "panel"),
             ("console_ink", "console_bg"), ("preview_ink", "preview_bg")]
    pairs += [(f"{prefix}_ink", f"{prefix}_bg") for prefix in ("ok", "warn", "err", "idle")]
    for fg, bg in pairs:
        assert contrast(p[fg], p[bg]) >= 4.5, (mode, fg, bg)
    assert contrast(p["ink_3"], p["panel"]) >= 3, mode
    assert contrast(p["on_shu"], p["shu"]) >= 3, mode


def test_state_colors_exist_for_every_state():
    for state in STATES:
        for part in ("ink", "bg", "dot"):
            assert _state_key(state, part) in PALETTES["light"]
    assert _state_key("desconocido", "ink") == "idle_ink"


@pytest.mark.parametrize("mode", sorted(PALETTES))
def test_apply_builds_a_complete_stylesheet(mode):
    seen = []
    theme.changed.connect(seen.append)
    try:
        theme.apply(mode)
    finally:
        theme.changed.disconnect(seen.append)
    assert seen == [mode]
    assert theme.mode == mode
    qss = build_stylesheet(theme)
    assert "$" not in qss                       # ningún ${token} quedó sin reemplazar
    assert PALETTES[mode]["shu"] in qss
    assert app.styleSheet() == qss


def test_unknown_mode_falls_back_to_light():
    theme.apply("neón")
    assert theme.mode == "light"
    assert theme.color("ink").name().upper() == PALETTES["light"]["ink"].upper()
