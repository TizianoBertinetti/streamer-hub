"""Pestaña Casino de Puntos del chat: tragamonedas, ruleta y blackjack para el chat.

La lógica vive en casino.py; acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations

from PySide6.QtWidgets import QAbstractItemView, QCheckBox, QComboBox, QLineEdit, QListWidget, QSpinBox

import ui_kit as ui

PLATFORMS = (("kick", "Kick"), ("tiktok", "TikTok"), ("twitch", "Twitch"), ("youtube", "YouTube"))
POSITIONS = (("bottom-right", "Abajo a la derecha"), ("bottom-left", "Abajo a la izquierda"),
             ("top-right", "Arriba a la derecha"), ("top-left", "Arriba a la izquierda"))
COMMANDS = (("slots", "Tragamonedas"), ("roulette", "Ruleta"), ("blackjack", "Blackjack"),
            ("hit", "Pedir carta"), ("stand", "Plantarse"))


class CasinoUI:
    """Arma la pestaña Casino. `hub` es la ventana principal (StreamerHub)."""

    def __init__(self, hub):
        self.hub = hub
        self.casino = hub.casino
        self.cfg = self.casino.settings
        self.casino.state_changed.connect(lambda _: self._refresh_table())
        self.casino.queue_changed.connect(lambda _: self._refresh_table())
        self.casino.winners_changed.connect(self._refresh_winners)
        self.casino.log.connect(self._log)

    def _save(self, resend=False):
        self.hub.schedule_settings_save()
        if resend:
            self.hub.emit_socket("casino_state", self.casino.state())

    def _spin(self, key, lo, hi, suffix, special=None):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        sp.setSuffix(suffix)
        if special:
            sp.setSpecialValueText(special)
        sp.setValue(int(self.cfg.get(key, lo)))
        sp.valueChanged.connect(lambda v: (self.cfg.__setitem__(key, v), self._save()))
        return sp

    def create_page(self):
        cfg = self.cfg
        body, lay = ui.page_body()
        table = self._casino_table_panel()
        games = self._casino_games_panel(cfg)
        rules = self._casino_rules_panel(cfg)
        look = self._casino_overlay_panel(cfg)
        winners = self._casino_winners_panel()
        log = self._casino_log_panel()

        lay.addLayout(ui.columns([table, games, rules], [look, winners, log], stretches=[1, 1]))
        self._refresh_table()
        self._refresh_winners()
        return body

    def _casino_table_panel(self):
        table = ui.Panel("Mesa")
        self.now = ui.NowPlaying("Mesa libre", "En juego", "Nadie está jugando")
        table.add(self.now)
        self.list_queue = QListWidget()
        self.list_queue.setMinimumHeight(90)
        self.list_queue.setSelectionMode(QAbstractItemView.NoSelection)
        table.add(self.list_queue)
        table.add(ui.button_row(
            ui.button("Terminar partida", on_click=self.casino.cancel_current),
            ui.button("Vaciar mesa", "danger", on_click=self.casino.clear),
        ))
        self.lbl_test = ui.status_text()
        table.add(ui.label("Probar desde acá (como @streamer, sin cooldown):", "muted"))
        table.add(ui.button_row(
            ui.button("Tragamonedas", size="small", on_click=lambda: self._test("slots")),
            ui.button("Ruleta", size="small", on_click=lambda: self._test("roulette")),
            ui.button("Blackjack", size="small", on_click=lambda: self._test("blackjack")),
        ))
        table.add(self.lbl_test)
        return table

    def _casino_games_panel(self, cfg):
        games = ui.Panel("Juegos y comandos")
        form = ui.FormGrid()
        self.cb_enabled = QCheckBox("Casino abierto (el chat puede jugar)")
        self.cb_enabled.setChecked(self.casino.enabled)
        self.cb_enabled.toggled.connect(self._set_enabled)
        form.add_full(self.cb_enabled)
        form.add_spacing(2)
        enabled_games = cfg.setdefault("games", {})
        commands = cfg.setdefault("commands", {})
        for key, name in COMMANDS:
            inp = QLineEdit(commands.get(key, ""))
            inp.setPlaceholderText("separados por coma")
            inp.editingFinished.connect(lambda k=key, w=inp: (commands.__setitem__(k, w.text().strip()), self._save()))
            if key in ("slots", "roulette", "blackjack"):
                cb = QCheckBox(name)
                cb.setChecked(bool(enabled_games.get(key, True)))
                cb.toggled.connect(lambda v, k=key, w=inp: (enabled_games.__setitem__(k, v), w.setEnabled(v),
                                                            self._save()))
                inp.setEnabled(cb.isChecked())
                form.add_row(cb, inp)
            else:
                form.add_row(name, inp)
        games.add(form)
        games.add(ui.note("Ruleta: «!ruleta rojo», negro, par, impar, verde o un número del 0 al 36. "
                          "Mientras la ronda está abierta se suman todos los que apuesten."))
        return games

    def _casino_rules_panel(self, cfg):
        rules = ui.Panel("Reglas")
        form = ui.FormGrid()
        plats = cfg.setdefault("platforms", {})
        checks = []
        for key, name in PLATFORMS:
            cb = QCheckBox(name)
            cb.setChecked(bool(plats.get(key, True)))
            cb.toggled.connect(lambda v, k=key: (plats.__setitem__(k, v), self._save()))
            checks.append(cb)
        form.add_row("Plataformas", ui.inline(*checks, spacing=14))
        form.add_row("Cooldown por usuario", self._spin("user_cooldown", 0, 3600, " s", "Sin cooldown"))
        form.add_row("Partidas en espera", self._spin("max_queue", 1, 30, " como máximo"))
        form.add_row("Tiempo para apostar", self._spin("roulette_seconds", 5, 120, " s (ruleta)"))
        form.add_row("Tiempo para jugar", self._spin("blackjack_timeout", 5, 120, " s (blackjack)"))
        seg = ui.Segmented([("kanji", "Kanji"), ("emotes", "Emotes del canal")], cfg.get("slot_symbols", "kanji"))
        seg.changed.connect(lambda v: (cfg.__setitem__("slot_symbols", v), self._save()))
        form.add_row("Símbolos del tragamonedas", seg)
        rules.add(form)
        rules.add(ui.note("Es solo para divertirse: no se apuestan puntos de ninguna plataforma. "
                          "Los mods no tienen cooldown."))
        return rules

    def _casino_overlay_panel(self, cfg):
        look = ui.Panel("Overlay")
        look.add(self.hub.obs_link("casino"))
        form = ui.FormGrid()
        seg_style = ui.Segmented([("lacquer", "Laca"), ("paper", "Papel")], cfg.get("style", "lacquer"))
        seg_style.changed.connect(lambda v: (cfg.__setitem__("style", v), self._save(resend=True)))
        form.add_row("Estilo", seg_style)
        cmb_pos = QComboBox()
        for value, text in POSITIONS:
            cmb_pos.addItem(text, value)
        cmb_pos.setCurrentIndex(max(0, cmb_pos.findData(cfg.get("position", "bottom-right"))))
        cmb_pos.currentIndexChanged.connect(lambda _: (cfg.__setitem__("position", cmb_pos.currentData()),
                                                      self._save(resend=True)))
        form.add_row("Esquina", cmb_pos)
        look.add(form)
        look.add(ui.note("Fuente de navegador de pantalla completa (1920×1080): la mesa ocupa una esquina "
                         "y se esconde sola cuando nadie juega."))
        self.view = self.hub.make_preview_view()
        self.view.setMinimumHeight(250)
        self.hub.register_preview(self.view, "casino")
        look.add(self.hub.preview_frame(self.view))
        return look

    def _casino_winners_panel(self):
        self.list_winners = QListWidget()
        self.list_winners.setMinimumHeight(110)
        self.list_winners.setSelectionMode(QAbstractItemView.NoSelection)
        winners = ui.Panel("Ganadores de hoy", actions=[
            ui.button("Reiniciar", "ghost", "small", on_click=self.casino.reset_winners),
        ])
        winners.add(self.list_winners)
        return winners

    def _casino_log_panel(self):
        self.list_log = ui.log_list(130)
        log = ui.Panel("Actividad", actions=[
            ui.button("Limpiar", "ghost", "small", on_click=self.list_log.clear),
        ])
        log.add(self.list_log)
        return log

    def _set_enabled(self, value):
        self.casino.set_enabled(value)
        self._save()

    def sync_enabled(self):
        if hasattr(self, "cb_enabled"):
            self.cb_enabled.blockSignals(True)
            self.cb_enabled.setChecked(self.casino.enabled)
            self.cb_enabled.blockSignals(False)

    def _test(self, game):
        if not self.hub.socket_connected():
            ui.set_status_text(self.lbl_test, "warn", "El servidor no está conectado.")
            return
        bet = self.casino.rng.choice(["red", "black", "even", "odd", "17"]) if game == "roulette" else None
        self.casino.request(game, "streamer", "", bet=bet, test=True)
        ui.set_status_text(self.lbl_test, "ok", "Enviado a la mesa.")

    def _refresh_table(self):
        if not hasattr(self, "now"):
            return
        self.now.set_text(self.casino.describe_current())
        self.list_queue.clear()
        items = self.casino.describe_queue()
        if not items:
            self.list_queue.addItem("No hay partidas esperando.")
        for i, text in enumerate(items, start=1):
            self.list_queue.addItem(f"{i}. {text}")

    def _refresh_winners(self):
        if not hasattr(self, "list_winners"):
            return
        self.list_winners.clear()
        top = self.casino.top_winners()
        if not top:
            self.list_winners.addItem("Todavía no ganó nadie.")
        for i, (user, wins) in enumerate(top, start=1):
            self.list_winners.addItem(f"{i}.  @{user}  —  {wins} {'partida' if wins == 1 else 'partidas'}")

    def _log(self, line, ok=True):
        if hasattr(self, "list_log"):
            ui.append_log(self.list_log, line, limit=300)
