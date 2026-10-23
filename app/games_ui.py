"""Herramientas Chaos Mod (GTA SA y RDR2: ronda, reglas, efectos y pantalla) y Kick Plays.

La lógica vive en chaos.py y kickplays.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations


import ui_kit as ui
from PySide6.QtWidgets import (
    QCheckBox,
    QHBoxLayout,
    QSpinBox,
)
from games_common import (  # noqa: F401
    PLATFORMS,
    CONNECTION_NOTES,
)
from chaos_panel_ui import ChaosPanelMixin
from chaos_display_ui import ChaosDisplayMixin
from chaos_rules_ui import ChaosRulesMixin
from chaos_effects_ui import ChaosEffectsMixin
from kickplays_ui import KickPlaysMixin
from games_info_ui import GamesInfoMixin


class GamesUI(ChaosPanelMixin, ChaosDisplayMixin, ChaosRulesMixin, ChaosEffectsMixin, KickPlaysMixin, GamesInfoMixin):
    """Arma las pestañas de Chaos Mod y la página de Kick Plays. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        self.hub = hub
        self.chaos = hub.chaos
        self.kp = hub.kickplays
        self.chaos.state_changed.connect(self.refresh_chaos)
        self.chaos.log.connect(self._chaos_log)
        self.chaos.connection_changed.connect(lambda _: self.refresh_chaos())
        self.chaos.game_changed.connect(self._on_game_changed)
        self.kp.executed.connect(self._kp_executed)
        self.kp.votes_changed.connect(self._kp_votes)
        self.kp.log.connect(self._kp_log)

    # ------------------------------------------------------------------
    # Utilidades
    # ------------------------------------------------------------------
    def _save(self):
        self.hub.schedule_settings_save()

    def _platform_checks(self, cfg: dict) -> QHBoxLayout:
        checks = []
        plats = cfg.setdefault("platforms", {})
        for key, name in PLATFORMS:
            cb = QCheckBox(name)
            cb.setChecked(bool(plats.get(key, True)))
            cb.toggled.connect(lambda v, k=key: (plats.__setitem__(k, v), self._save()))
            checks.append(cb)
        return ui.inline(*checks, spacing=14)

    def _spin(self, cfg: dict, key: str, lo: int, hi: int, suffix: str) -> QSpinBox:
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        sp.setValue(int(cfg.get(key, lo)))
        sp.valueChanged.connect(lambda v: (cfg.__setitem__(key, v), self._save()))
        return sp
