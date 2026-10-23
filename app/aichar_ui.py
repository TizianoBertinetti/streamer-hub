"""Pestañas de Personajes IA: panel en vivo, editor de personajes e IA y chat, más la ayuda y la vista previa.

La lógica vive en aichar.py (motor), aichar_llm.py (Gemini / OpenAI) y aichar_mic.py (micrófono);
acá solo la interfaz (con ui_kit, ver CLAUDE.md).
"""

from __future__ import annotations


from PySide6.QtCore import QObject, Signal
from PySide6.QtWidgets import (
    QCheckBox,
    QComboBox,
    QLineEdit,
    QSpinBox,
)

from aichar_common_ui import (  # noqa: F401
    PLATFORMS,
    PERMISSIONS,
    MIC_MODES,
    WHISPER_MODELS,
    LANGUAGES,
    POSITIONS,
    PHASES,
    MIC_STATES,
    narrow,
    swap,
    LevelMeter,
)
from aichar_panel_ui import AiCharPanelMixin
from aichar_chars_ui import AiCharCharactersMixin
from aichar_ai_ui import AiCharAiMixin
from aichar_info_ui import AiCharInfoMixin


class AiCharUI(AiCharPanelMixin, AiCharCharactersMixin, AiCharAiMixin, AiCharInfoMixin, QObject):
    """Arma las pestañas de Personajes IA. `hub` es la ventana principal (StreamerHub)."""

    _test_done = Signal(bool, str)
    _core_done = Signal(str)

    def __init__(self, hub):
        super().__init__(hub)
        self.hub = hub
        self.engine = hub.aichar
        self.mic = hub.aichar_mic
        self.cfg = self.engine.settings
        self.current_id = None
        self._loading = False
        self._pip = None
        self.engine.log.connect(self._log)
        self.engine.exchange.connect(self._on_exchange)
        self.engine.phase_changed.connect(self._on_phase)
        self.engine.queue_changed.connect(self._on_queue)
        self.mic.state_changed.connect(self._on_mic_state)
        self.mic.level.connect(self._on_mic_level)
        self.mic.log.connect(self._log)
        self.mic.heard.connect(self._on_heard)
        self.hub.tts_engine.voices_changed.connect(lambda _: self._fill_voices())
        self._test_done.connect(self._on_test_done)
        self._core_done.connect(self._on_core_done)

    # --- utilidades ---
    def _save(self, resend=False):
        self.hub.schedule_settings_save()
        if resend:
            self.engine.send_state()

    def _check(self, text, cfg, key, default=True, resend=False):
        cb = QCheckBox(text)
        cb.setChecked(bool(cfg.get(key, default)))
        cb.toggled.connect(lambda v: (cfg.__setitem__(key, v), self._save(resend)))
        return cb

    def _spin(self, cfg, key, lo, hi, suffix="", special=None, default=0):
        sp = QSpinBox()
        sp.setRange(lo, hi)
        if suffix:
            sp.setSuffix(suffix)
        if special:
            sp.setSpecialValueText(special)
        sp.setValue(int(cfg.get(key, default)))
        sp.valueChanged.connect(lambda v: (cfg.__setitem__(key, v), self._save()))
        return sp

    def _line(self, cfg, key, placeholder="", password=False, as_list=False):
        value = cfg.get(key, "")
        inp = QLineEdit(", ".join(value) if as_list else str(value or ""))
        inp.setPlaceholderText(placeholder)
        if password:
            inp.setEchoMode(QLineEdit.Password)

        def store():
            text = inp.text().strip()
            cfg[key] = [t.strip() for t in text.split(",") if t.strip()] if as_list else text
            self._save()
        inp.editingFinished.connect(store)
        return inp

    def _combo(self, options, current, on_change):
        cmb = narrow(QComboBox())
        for value, text in options:
            cmb.addItem(text, value)
        cmb.setCurrentIndex(max(0, cmb.findData(current)))
        cmb.currentIndexChanged.connect(lambda _: on_change(cmb.currentData()))
        return cmb
