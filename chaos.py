"""Chaos Mod de GTA San Andreas manejado desde la app.

El plugin del juego (TrilogyChaosMod.SA.asi) se conecta como cliente a un WebSocket local
(por defecto ws://127.0.0.1:42069, `Chaos.GUIWebsocketPort` en TrilogyChaosMod.SA.toml).
Este módulo es ese servidor: reemplaza a la KickChaosGUI en C# con el mismo protocolo.

Mensajes que se mandan al juego (JSON):
- {"type": "time", "data": {"remaining": s, "cooldown": s, "mode": "..."}}   barra de tiempo
- {"type": "votes", "data": {"effects": [3], "effectIDs": [3], "votes": [3], "pickedChoice": n}}
- {"type": "effect", "data": {"effectID", "displayName", "duration" (ms), "subtext"}}
- {"type": "pick_winner", "data": {"duration": ms}}   (modo "mod": el juego elige con sus votos de Kick)
Mensajes que llegan del juego: {"type": "rapid_fire"} (canje "Rapid Fire" detectado por el mod).

Votos:
- "app" (recomendado): la app cuenta los votos 1/2/3 de todas las plataformas y manda el ganador.
  En TrilogyChaosMod.SA.toml conviene `Kick.ChatroomId = 0` para que el mod no sume los suyos.
- "mod": como la GUI original; el mod cuenta solo los votos de Kick y elige el ganador.
"""

from __future__ import annotations

import json
import os
import random
import re
from dataclasses import dataclass

from PySide6.QtCore import QObject, QTimer, Signal
from PySide6.QtNetwork import QHostAddress
from PySide6.QtWebSockets import QWebSocketServer

EFFECTS_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "assets", "chaos_effects.json")

# Valores de pickedChoice que entiende el mod (eVoteChoice en DrawVoting.h)
VOTE_UNDETERMINED = -1

# Efectos que no se usan en el Fuego Rápido (duran mucho o rompen la partida)
RAPID_FIRE_EXCLUDED = ("effect_freefall", "rotat", "size", "t_pose", "spawn", "vehicle",
                       "teleport", "model", "cutscene", "weather")

PHASE_NAMES = {
    "idle": "Detenido",
    "voting": "Votación",
    "cooldown": "Enfriamiento",
    "rapid_fire": "Fuego rápido",
}


@dataclass
class ChaosEffect:
    id: str
    name: str
    category: str
    enabled: bool = True


# Salud va antes que Armas: "armadura" contiene "arma"
_CATEGORY_RULES = [
    ("Salud y estadísticas", ("health", "salud", "vida", "armor", "armadura", "pulmonar", "musculatura",
                              "resistencia", "lung", "muscle", "stamina", "fat", "skinny", "hungry",
                              "hambre", "curar", "healing")),
    ("Armas", ("weapon", "arma", "munición", "lanza", "ak47", "ak-47", "uzi", "francotirador", "sniper",
               "escopeta", "shotgun", "pistol", "minigun", "grenade", "granada", "chainsaw", "parachute",
               "bullet", "rpg", "bate", "cuchillo", "m4")),
    ("Vehículos", ("vehicle", "auto", "conducir", "tráfico", "coche", "taxi", "nitro", "boat", "car",
                   "wheel", "bicycle", "bicicleta", "drive", "manejo")),
    ("Spawns", ("spawn", "generar", "aparece")),
    ("Teletransportes", ("teleport", "ir a", "teletransportar", "ir con")),
    ("Clima y tiempo", ("weather", "tiempo", "clima", "medianoche", "reloj", "gravedad", "velocidad",
                        "midnight", "speed", "clock", "timelapse", "gravity")),
]


def guess_category(effect_id: str, name: str) -> str:
    text = f"{effect_id} {name}".lower()
    for category, keywords in _CATEGORY_RULES:
        if any(k in text for k in keywords):
            return category
    return "Varios"


def load_effects(path: str = EFFECTS_PATH) -> list[ChaosEffect]:
    """Lista de efectos (id del mod, nombre en pantalla, categoría)."""
    try:
        with open(path, encoding="utf-8") as f:
            raw = json.load(f)
    except (OSError, json.JSONDecodeError):
        return []
    effects = []
    for item in raw:
        eid = str(item.get("id", "")).strip()
        if not eid:
            continue
        name = str(item.get("name") or eid)
        category = str(item.get("category") or "").strip()
        if not category or category == "Otros":
            category = guess_category(eid, name)
        effects.append(ChaosEffect(eid, name, category, bool(item.get("enabled", True))))
    return effects


def parse_vote(message: str) -> int | None:
    """"1", "2" o "3" (también "#2" u "opción 3") -> índice 0..2."""
    m = re.fullmatch(r"\s*(?:#|opci[oó]n\s*)?([123])\s*", str(message or ""), re.IGNORECASE)
    return int(m.group(1)) - 1 if m else None


def read_mod_config(path: str) -> dict:
    """Lee los valores que importan de TrilogyChaosMod.SA.toml (puerto y ChatroomId)."""
    result = {"port": None, "chatroom_id": None}
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
    except OSError:
        return result
    m = re.search(r"^\s*GUIWebsocketPort\s*=\s*(\d+)", text, re.MULTILINE)
    if m:
        result["port"] = int(m.group(1))
    m = re.search(r"^\s*ChatroomId\s*=\s*(\d+)", text, re.MULTILINE)
    if m:
        result["chatroom_id"] = int(m.group(1))
    return result


def disable_mod_kick_votes(path: str) -> bool:
    """Pone Kick.ChatroomId = 0 en el .toml del mod (así no cuenta votos por su cuenta)."""
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
    except OSError:
        return False
    new_text, n = re.subn(r"^(\s*ChatroomId\s*=\s*)\d+", r"\g<1>0", text, flags=re.MULTILINE)
    if not n:
        return False
    with open(path, "w", encoding="utf-8") as f:
        f.write(new_text)
    return True


class ChaosServer(QObject):
    """Servidor WebSocket local al que se conecta el mod del juego."""

    client_changed = Signal(bool)
    message_received = Signal(dict)

    def __init__(self, parent=None):
        super().__init__(parent)
        self._server = QWebSocketServer("StreamerHub Chaos", QWebSocketServer.NonSecureMode, self)
        self._server.newConnection.connect(self._on_new_connection)
        self._client = None

    def start(self, port: int) -> tuple[bool, str]:
        if self._server.isListening():
            return True, ""
        if not self._server.listen(QHostAddress.LocalHost, port):
            return False, (f"No se pudo abrir el puerto {port}: {self._server.errorString()}. "
                           "¿Está abierta la KickChaosGUI u otro programa en ese puerto?")
        return True, ""

    def stop(self):
        if self._client is not None:
            self._client.close()
            self._client = None
        self._server.close()

    def is_listening(self) -> bool:
        return self._server.isListening()

    def is_connected(self) -> bool:
        return self._client is not None

    def send(self, payload: dict):
        if self._client is not None:
            self._client.sendTextMessage(json.dumps(payload, ensure_ascii=False))

    def _on_new_connection(self):
        socket = self._server.nextPendingConnection()
        if self._client is not None:
            self._client.close()  # el juego se reconectó: queda la conexión nueva
        self._client = socket
        socket.textMessageReceived.connect(self._on_text)
        socket.disconnected.connect(lambda s=socket: self._on_disconnected(s))
        self.client_changed.emit(True)

    def _on_disconnected(self, socket):
        if socket is self._client:
            self._client = None
            self.client_changed.emit(False)
        socket.deleteLater()

    def _on_text(self, text: str):
        try:
            data = json.loads(text)
        except ValueError:
            return
        if isinstance(data, dict):
            self.message_received.emit(data)


class ChaosEngine(QObject):
    """Rondas de votación del Chaos Mod: elige 3 efectos, cuenta votos y lanza el ganador."""

    state_changed = Signal()        # fase, tiempo, opciones o votos cambiaron
    log = Signal(str, bool)         # mensaje, ok
    connection_changed = Signal(bool)

    TICK_MS = 250

    def __init__(self, settings: dict, parent=None):
        super().__init__(parent)
        self.settings = settings
        self.effects = load_effects()
        if self.settings.get("disabled_effects") is None:
            # Primera vez: respetar lo que estaba desactivado en la GUI original
            self.settings["disabled_effects"] = [e.id for e in self.effects if not e.enabled]
        self.server = ChaosServer(self)
        self.server.client_changed.connect(self._on_client_changed)
        self.server.message_received.connect(self._on_game_message)

        self.phase = "idle"
        self.time_left = 0
        self.phase_total = 0
        self.options: list[ChaosEffect] = []
        self.votes = [0, 0, 0]
        self.voters: set[str] = set()
        self.last_effect = ""
        self._ticks = 0
        self._votes_dirty = False

        self._timer = QTimer(self)
        self._timer.setInterval(self.TICK_MS)
        self._timer.timeout.connect(self._tick)

    # --- Efectos ---
    def enabled_effects(self) -> list[ChaosEffect]:
        disabled = set(self.settings.get("disabled_effects") or [])
        return [e for e in self.effects if e.id not in disabled]

    def set_effect_enabled(self, effect_id: str, enabled: bool):
        disabled = set(self.settings.get("disabled_effects") or [])
        if enabled:
            disabled.discard(effect_id)
        else:
            disabled.add(effect_id)
        self.settings["disabled_effects"] = sorted(disabled)

    def _pick(self, count: int, exclude=None) -> list[ChaosEffect]:
        pool = self.enabled_effects()
        if exclude:
            pool = [e for e in pool if not exclude(e)]
        return random.sample(pool, min(count, len(pool)))

    # --- Ciclo ---
    @property
    def running(self) -> bool:
        return self.phase != "idle"

    def start(self) -> bool:
        if self.running:
            return True
        if len(self.enabled_effects()) < 3:
            self.log.emit("Hacen falta al menos 3 efectos habilitados.", False)
            return False
        ok, err = self.server.start(int(self.settings.get("port", 42069)))
        if not ok:
            self.log.emit(err, False)
            return False
        self.log.emit(f"Chaos iniciado. Esperando al juego en el puerto {self.settings.get('port', 42069)}…", True)
        self._start_round()
        self._timer.start()
        return True

    def stop(self):
        self._timer.stop()
        self.server.stop()
        self.phase = "idle"
        self.time_left = 0
        self.options = []
        self.votes = [0, 0, 0]
        self.state_changed.emit()
        self.log.emit("Chaos detenido.", True)

    def _set_phase(self, phase: str, seconds: int):
        self.phase = phase
        self.time_left = seconds
        self.phase_total = seconds
        self._ticks = 0
        self.state_changed.emit()

    def _start_round(self):
        self.options = self._pick(3)
        self.votes = [0, 0, 0]
        self.voters = set()
        two_phase = bool(self.settings.get("two_phase", False))
        seconds = int(self.settings.get("vote_window" if two_phase else "interval", 30))
        self._set_phase("voting", max(5, seconds))
        self._send_votes(VOTE_UNDETERMINED)
        self._send_time()
        self.log.emit("Nueva votación: " + " · ".join(f"{i + 1}) {e.name}" for i, e in enumerate(self.options)), True)

    def _mode_label(self) -> str:
        return {"voting": "Votación", "cooldown": "Próxima votación", "rapid_fire": "Fuego rápido"}.get(self.phase, "")

    def _send_time(self):
        self.server.send({"type": "time", "data": {
            "remaining": max(0, self.time_left), "cooldown": max(1, self.phase_total), "mode": self._mode_label()}})

    def _send_votes(self, picked: int):
        self.server.send({"type": "votes", "data": {
            "effects": [e.name for e in self.options],
            "effectIDs": [e.id for e in self.options],
            "votes": list(self.votes) if self.settings.get("vote_source", "app") == "app" else [0, 0, 0],
            "pickedChoice": picked,
        }})

    def _duration_ms(self) -> int:
        return int(self.settings.get("effect_duration", 30)) * 1000

    def fire_effect(self, effect: ChaosEffect, subtext: str, duration_ms: int | None = None):
        self.server.send({"type": "effect", "data": {
            "effectID": effect.id, "displayName": effect.name,
            "duration": self._duration_ms() if duration_ms is None else duration_ms, "subtext": subtext}})
        self.last_effect = effect.name
        self.state_changed.emit()

    def _tick(self):
        self._ticks += 1
        second = self._ticks % 4 == 0

        if self.phase == "rapid_fire":
            if self._ticks % 2 == 0:
                for effect in self._pick(1, lambda e: any(k in e.id for k in RAPID_FIRE_EXCLUDED)):
                    self.fire_effect(effect, "Fuego rápido", 5000)
                    self.log.emit(f"{effect.name} (fuego rápido)", True)
            if second:
                self.time_left -= 1
                self._send_time()
                if self.time_left <= 0:
                    self._set_phase("cooldown", 15)
                    self._send_time()
                self.state_changed.emit()
            return

        if self._votes_dirty and self.phase == "voting":
            self._votes_dirty = False
            self._send_votes(VOTE_UNDETERMINED)

        if not second:
            return
        self.time_left -= 1
        self._send_time()
        self.state_changed.emit()
        if self.time_left > 0:
            return

        if self.phase == "voting":
            self._finish_vote()
            if self.settings.get("two_phase", False):
                self._set_phase("cooldown", max(5, int(self.settings.get("interval", 30))))
                self._send_time()
            else:
                self._start_round()
        elif self.phase == "cooldown":
            self._start_round()

    def _finish_vote(self):
        if not self.options:
            return
        if self.settings.get("vote_source", "app") == "mod":
            self.server.send({"type": "pick_winner", "data": {"duration": self._duration_ms()}})
            self.log.emit("Votación cerrada: el mod elige el ganador con los votos de Kick.", True)
            return
        best = max(self.votes)
        winners = [i for i, v in enumerate(self.votes) if v == best]
        idx = random.choice(winners)
        effect = self.options[idx]
        self._send_votes(1 << idx)
        total = sum(self.votes)
        subtext = f"Chat · {self.votes[idx]} de {total} votos" if total else "Elegido al azar"
        self.fire_effect(effect, subtext)
        self.log.emit(f"Ganó {effect.name} ({self.votes[idx]} de {total} votos)", True)

    # --- Entradas ---
    def handle_chat(self, data: dict):
        """Votos 1/2/3 desde el chat unificado (todas las plataformas habilitadas)."""
        if self.phase != "voting" or self.settings.get("vote_source", "app") != "app":
            return
        if not isinstance(data, dict):
            return
        platform = str(data.get("platform", ""))
        if not (self.settings.get("platforms") or {}).get(platform, True):
            return
        reward = str(data.get("rewardTitle") or "")
        if data.get("type") == "reward" and reward:
            self.handle_reward(reward)
            return
        idx = parse_vote(data.get("message", ""))
        if idx is None or idx >= len(self.options):
            return
        voter = f"{platform}:{str(data.get('username', '')).lower()}"
        if voter in self.voters:
            return
        self.voters.add(voter)
        self.votes[idx] += 1
        self._votes_dirty = True
        self.state_changed.emit()

    def handle_reward(self, title: str):
        wanted = str(self.settings.get("rapid_fire_reward", "") or "").strip().lower()
        if wanted and title.strip().lower() == wanted:
            self.trigger_rapid_fire()

    def trigger_rapid_fire(self) -> bool:
        if self.phase in ("idle", "rapid_fire", "cooldown"):
            return False
        self._set_phase("rapid_fire", max(5, int(self.settings.get("rapid_fire_seconds", 15))))
        self._send_time()
        self.log.emit("¡Fuego rápido!", True)
        return True

    def _on_game_message(self, data: dict):
        if data.get("type") == "rapid_fire":
            self.trigger_rapid_fire()

    def _on_client_changed(self, connected: bool):
        self.log.emit("Juego conectado." if connected else "El juego se desconectó.", connected)
        self.connection_changed.emit(connected)
        if connected and self.phase == "voting":
            self._send_votes(VOTE_UNDETERMINED)
            self._send_time()
