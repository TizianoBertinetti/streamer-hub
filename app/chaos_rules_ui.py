"""Chaos Mod → Reglas: tiempos, gravedad y eventos del stream."""
from __future__ import annotations


import ui_kit as ui
from chaos import (
    EVENT_ACTIONS,
    EVENT_TYPES,
    META_EFFECTS,
)
from chaos_levels import SEVERITIES
from PySide6.QtWidgets import (
    QCheckBox,
    QComboBox,
    QGridLayout,
    QSpinBox,
)
from games_common import (  # noqa: F401
    PLATFORMS,
    CONNECTION_NOTES,
)


class ChaosRulesMixin:
    """Métodos de la pestaña; se mezclan en la clase principal (que es el QObject)."""

    # ------------------------------------------------------------------
    # Reglas: duración por gravedad, votación, metaefectos y eventos
    # ------------------------------------------------------------------
    def create_rules_page(self):
        cfg = self.chaos.settings
        body, lay = ui.page_body()
        dur = self._rules_duration_panel(cfg)
        vote = self._rules_vote_panel(cfg)
        meta = self._rules_meta_panel(cfg)
        events = self._rules_events_panel(cfg)

        lay.addLayout(ui.columns([dur, vote, meta], [events], stretches=[5, 4]))
        return body

    def _rules_duration_panel(self, cfg):
        dur = ui.Panel("Duración por gravedad")
        form = ui.FormGrid()
        secs = cfg.setdefault("severity_seconds", {})
        hints = {"suave": "Visuales y graciosos: peatones girando, autos chiquitos, letras raras.",
                 "normal": "Cambian la forma de jugar sin ser un castigo.",
                 "fuerte": "Todos contra vos, controles bloqueados, cámara imposible.",
                 "extremo": "Lo más probable es que mueras: gravedad demente, morir de un golpe."}
        for key, name, default in SEVERITIES:
            secs.setdefault(key, default)
            sp = self._spin(secs, key, 5, 600, " s")
            sp.valueChanged.connect(lambda _: self._refresh_fx_rows())
            form.add_row(name, sp, hint=hints[key])
        dur.add(form)
        dur.add(ui.note("La gravedad de cada efecto se cambia en la pestaña Efectos. Los efectos "
                        "instantáneos (muerte, teletransportes, dinero) no usan la duración."))
        return dur

    def _rules_vote_panel(self, cfg):
        vote = ui.Panel("Votación")
        form = ui.FormGrid()
        cmb_mode = QComboBox()
        cmb_mode.addItem("Gana el más votado", "most")
        cmb_mode.addItem("Sorteo según los votos", "proportional")
        cmb_mode.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        cmb_mode.setMinimumContentsLength(12)
        cmb_mode.setCurrentIndex(max(0, cmb_mode.findData(cfg.get("vote_mode", "most"))))
        cmb_mode.currentIndexChanged.connect(
            lambda _: (cfg.__setitem__("vote_mode", cmb_mode.currentData()), self._save()))
        form.add_row("Ganador", cmb_mode,
                     hint="Proporcional: una opción con 30 % de los votos tiene 30 % de chances de ganar.")
        form.add_row("No repetir durante", self._spin(cfg, "no_repeat_rounds", 0, 20, " rondas"),
                     hint="Un efecto que estuvo en la votación no vuelve hasta pasadas esas rondas.")
        vote.add(form)
        vote.add(ui.note("La frecuencia de cada efecto (común, raro, muy raro) también se cambia en Efectos: "
                         "un efecto común sale unas 10 veces más que uno muy raro."))
        return vote

    def _rules_meta_panel(self, cfg):
        meta = ui.Panel("Metaefectos")
        form = ui.FormGrid()
        form.add_row("Aparecen en", self._spin(cfg, "meta_chance", 0, 100, " % de las rondas"))
        meta.add(form)
        disabled = cfg.setdefault("meta_disabled", [])
        for mid, name, desc in META_EFFECTS:
            cb = QCheckBox(name)
            cb.setChecked(mid not in disabled)
            cb.setToolTip(desc)
            cb.toggled.connect(lambda v, m=mid: self._toggle_meta(m, v))
            meta.add(ui.column(cb, ui.note(desc), spacing=0, stretch_end=False))
        meta.add(ui.note("Un metaefecto ocupa una de las tres opciones. Si gana, cambia las reglas de la "
                         "votación siguiente. Solo funcionan cuando la app cuenta los votos."))
        return meta

    def _rules_events_panel(self, cfg):
        ev_cfg = cfg.setdefault("events", {})
        events = ui.Panel("Eventos del stream")
        cb_on = QCheckBox("Subs, donaciones y raids lanzan caos")
        cb_on.setChecked(bool(ev_cfg.get("enabled", True)))
        events.add(cb_on)
        grid = QGridLayout()
        grid.setHorizontalSpacing(10)
        grid.setVerticalSpacing(6)
        grid.setColumnStretch(1, 1)
        grid.addWidget(ui.caption("Evento"), 0, 0)
        grid.addWidget(ui.caption("Qué pasa"), 0, 1)
        grid.addWidget(ui.caption("Mínimo"), 0, 2)
        types = ev_cfg.setdefault("types", {})
        mins_hint = {"gift": " subs", "bits": " bits", "raid": " personas", "resub": " meses"}
        rows = []
        for r, (key, name) in enumerate(EVENT_TYPES, start=1):
            rule = types.setdefault(key, {"action": "none", "min": 0})
            cmb = QComboBox()
            for akey, aname in EVENT_ACTIONS:
                cmb.addItem(aname, akey)
            cmb.setCurrentIndex(max(0, cmb.findData(rule.get("action", "none"))))
            cmb.currentIndexChanged.connect(
                lambda _, c=cmb, rl=rule: (rl.__setitem__("action", c.currentData()), self._save()))
            sp = QSpinBox()
            sp.setRange(0, 100000)
            sp.setSuffix(mins_hint.get(key, ""))
            sp.setValue(int(rule.get("min", 0) or 0))
            sp.setFixedWidth(118)
            cmb.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
            cmb.setMinimumContentsLength(12)
            sp.valueChanged.connect(lambda v, rl=rule: (rl.__setitem__("min", v), self._save()))
            if key in ("follow", "sub"):
                sp.setVisible(False)
            grid.addWidget(ui.field_label(name), r, 0)
            grid.addWidget(cmb, r, 1)
            grid.addWidget(sp, r, 2)
            rows += [cmb, sp]
        events.add(grid)
        form = ui.FormGrid()
        sp_gap = self._spin(ev_cfg, "gap", 0, 120, " s")
        form.add_row("Separación", sp_gap, hint="Si llegan varios eventos juntos, se lanzan de a uno con "
                                                "esta pausa (como mucho 10 en cola).")
        events.add(form)

        def set_enabled(v):
            ev_cfg["enabled"] = v
            for w in rows + [sp_gap]:
                w.setEnabled(v)
            self._save()
        cb_on.toggled.connect(set_enabled)
        for w in rows + [sp_gap]:
            w.setEnabled(cb_on.isChecked())
        events.add(ui.note("Solo funcionan con el Chaos iniciado. «Efecto heavy» elige entre los fuertes y "
                           "extremos; el fuego rápido espera a la próxima votación. El mínimo de donación es "
                           "en la moneda en que llega. Las alertas de prueba también cuentan."))
        return events

    def _toggle_meta(self, meta_id: str, enabled: bool):
        disabled = set(self.chaos.settings.get("meta_disabled") or [])
        if enabled:
            disabled.discard(meta_id)
        else:
            disabled.add(meta_id)
        self.chaos.settings["meta_disabled"] = sorted(disabled)
        self._save()
