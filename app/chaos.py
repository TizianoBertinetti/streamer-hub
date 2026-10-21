"""Chaos Mod manejado desde la app: GTA San Andreas y Red Dead Redemption 2.

GTA SA: el plugin del juego (TrilogyChaosMod.SA.asi) se conecta como cliente a un WebSocket local
(por defecto ws://127.0.0.1:42069, `Chaos.GUIWebsocketPort` en TrilogyChaosMod.SA.toml).
Este módulo es ese servidor: reemplaza a la KickChaosGUI en C# con el mismo protocolo.

RDR2: el mod (fork de ChaosModRDR, mods/ChaosModRDR) abre el servidor en ws://127.0.0.1:9149
(`port` en ChaosMod/config.json) y la app se conecta como cliente (ChaosClient), con el mismo
protocolo de abajo. Además el mod manda {"type": "hello"} con su lista de efectos al conectarse,
{"type": "status"} al prenderlo o apagarlo con F7 y {"type": "request_viewer_name"} cuando sale
"Aparece alguien del chat" (la app contesta {"type": "viewer_name", "data": {"name"}}).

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

Cada efecto tiene una gravedad (define cuánto dura) y una frecuencia (peso en el sorteo), ver
chaos_levels.py. Los metaefectos (votos ocultos, doble caos...) los maneja la app: cambian la
ronda siguiente y en el juego se muestran con el efecto vacío del mod (effect__generic_empty).
"""

from __future__ import annotations

import json
import os
import random
import re
from collections import deque
from dataclasses import dataclass

from chaos_levels import (
    DEFAULT_SEVERITY_SECONDS,
    RARITY_WEIGHTS,
    SEVERITY_NAMES,
    default_rarity,
    default_severity,
    is_instant,
)
from hub_paths import ROOT
from PySide6.QtCore import QObject, QTimer, QUrl, Signal
from PySide6.QtNetwork import QAbstractSocket, QHostAddress
from PySide6.QtWebSockets import QWebSocket, QWebSocketServer

EFFECTS_PATH = os.path.join(ROOT, "assets", "chaos_effects.json")

# Valores de pickedChoice que entiende el mod (eVoteChoice en DrawVoting.h)
VOTE_UNDETERMINED = -1

# Efectos que no se usan en el Fuego Rápido (duran mucho o rompen la partida)
RAPID_FIRE_EXCLUDED = ("effect_freefall", "rotat", "size", "t_pose", "spawn", "vehicle",
                       "teleport", "model", "cutscene", "weather")
# En RDR2 además: cambios de cuerpo, cámaras, lluvias de objetos y lo que cuesta deshacer
RDR2_RAPID_FIRE_EXCLUDED = ("spawn", "tp_", "teleport", "skin", "body_swap", "alt_tab", "sleep", "intro",
                            "kidnap", "bankruptcy", "remove_all_weapons", "no_ammo", "to_the_stars",
                            "doomsday", "rain", "honor", "most_wanted", "ignite_player", "camera",
                            "first_person", "gamespeed", "disable_", "weather", "time", "outfit", "clothes")


@dataclass(frozen=True)
class GameProfile:
    """Lo que cambia entre juegos: lista de efectos, puerto y quién abre la conexión."""
    key: str
    name: str
    mod_name: str
    effects_file: str
    default_port: int
    app_connects: bool          # True: el mod es el servidor y la app se conecta (RDR2)
    rapid_fire_excluded: tuple
    mod_votes: bool             # el mod sabe contar votos de Kick por su cuenta ("vote_source": "mod")


GAMES = {
    "sa": GameProfile("sa", "GTA San Andreas", "TrilogyChaosMod.SA.asi", "chaos_effects.json", 42069, False,
                      RAPID_FIRE_EXCLUDED, True),
    "rdr2": GameProfile("rdr2", "Red Dead Redemption 2", "ChaosMod.asi (fork para Streamer Hub)",
                        "chaos_effects_rdr2.json", 9149, True, RDR2_RAPID_FIRE_EXCLUDED, False),
}
DEFAULT_GAME = "sa"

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
    # Valores por defecto que trae la lista del juego (RDR2). None: los decide chaos_levels.py (GTA SA)
    severity: str | None = None
    rarity: str | None = None
    instant: bool | None = None

    @property
    def is_meta(self) -> bool:
        return self.id.startswith("meta_")


# Metaefectos: (id, nombre en la votación, qué hace). Salvo el triple, afectan la ronda siguiente.
META_EFFECTS = (
    ("meta_hidden", "Votos ocultos", "La próxima votación no muestra los votos hasta que termina"),
    ("meta_inverse", "Gana el menos votado", "En la próxima votación gana la opción con menos votos"),
    ("meta_double", "Doble caos", "En la próxima votación ganan las dos opciones más votadas"),
    ("meta_lightning", "Votación relámpago", "La próxima votación dura 10 segundos"),
    ("meta_triple", "Triple caos", "Salen tres efectos al azar en el momento"),
)
META_BY_ID = {mid: ChaosEffect(mid, name, "Meta") for mid, name, _ in META_EFFECTS}
META_MODIFIER = {"meta_hidden": "hidden", "meta_inverse": "inverse", "meta_double": "double",
                 "meta_lightning": "lightning"}
MODIFIER_NAMES = {"hidden": "votos ocultos", "inverse": "gana el menos votado", "double": "doble caos",
                  "lightning": "votación relámpago"}
LIGHTNING_SECONDS = 10
EMPTY_EFFECT_ID = "effect__generic_empty"

# Eventos del stream que pueden lanzar caos: (tipo, nombre). Mismos tipos que las alertas.
EVENT_TYPES = (("follow", "Follow"), ("sub", "Sub"), ("resub", "Resub"), ("gift", "Subs regaladas"),
               ("bits", "Bits"), ("donation", "Donación"), ("raid", "Raid"))
EVENT_NAMES = dict(EVENT_TYPES)
# Qué hace cada evento: (clave, nombre)
EVENT_ACTIONS = (("none", "Nada"), ("suave", "Efecto suave"), ("random", "Efecto al azar"),
                 ("heavy", "Efecto heavy"), ("rapid_fire", "Fuego rápido"))
EVENT_QUEUE_MAX = 10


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


def effects_path(game: str) -> str:
    profile = GAMES.get(game, GAMES[DEFAULT_GAME])
    return os.path.join(ROOT, "assets", profile.effects_file)


def load_effects(path: str = EFFECTS_PATH) -> list[ChaosEffect]:
    """Lista de efectos (id del mod, nombre en pantalla, categoría y, si los trae, gravedad y frecuencia)."""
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
        severity = item.get("severity") if item.get("severity") in SEVERITY_NAMES else None
        rarity = item.get("rarity") if item.get("rarity") in RARITY_WEIGHTS else None
        instant = bool(item["instant"]) if isinstance(item.get("instant"), bool) else None
        effects.append(ChaosEffect(eid, name, category, bool(item.get("enabled", True)), severity, rarity, instant))
    return effects


def parse_vote(message: str) -> int | None:
    """"1", "2" o "3" (también "#2" u "opción 3") -> índice 0..2."""
    m = re.fullmatch(r"\s*(?:#|opci[oó]n\s*)?([123])\s*", str(message or ""), re.IGNORECASE)
    return int(m.group(1)) - 1 if m else None


# Opciones de dibujo del .toml del mod que se pueden cambiar desde la app: (clave, texto)
MOD_DRAWING_KEYS = (
    ("DrawRemainingTimeBar", "Barra de tiempo arriba de todo"),
    ("DrawVotesOnTop", "Votación arriba (abajo se pisa con los subtítulos)"),
    ("RainbowColors", "Colores arcoíris"),
)


def read_mod_config(path: str) -> dict:
    """Lee los valores que importan de TrilogyChaosMod.SA.toml (puerto, ChatroomId y dibujo)."""
    result = {"port": None, "chatroom_id": None, "drawing": {}}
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
    for key, _ in MOD_DRAWING_KEYS:
        m = re.search(rf"^\s*{key}\s*=\s*(true|false)", text, re.MULTILINE | re.IGNORECASE)
        if m:
            result["drawing"][key] = m.group(1).lower() == "true"
    return result


def write_mod_values(path: str, values: dict) -> bool:
    """Cambia valores del .toml del mod sin tocar el resto (comentarios incluidos).

    Las claves usadas (ChatroomId, DrawVotesOnTop...) aparecen una sola vez en el archivo.
    """
    try:
        with open(path, encoding="utf-8") as f:
            text = f.read()
    except OSError:
        return False
    for key, value in values.items():
        shown = ("true" if value else "false") if isinstance(value, bool) else str(int(value))
        text, n = re.subn(rf"^(\s*{key}\s*=\s*)\S+", lambda m: m.group(1) + shown, text, flags=re.MULTILINE)
        if not n:
            return False
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    return True


def disable_mod_kick_votes(path: str) -> bool:
    """Pone Kick.ChatroomId = 0 en el .toml del mod (así no cuenta votos por su cuenta)."""
    return write_mod_values(path, {"ChatroomId": 0})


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


class ChaosClient(QObject):
    """Cliente WebSocket para los mods que abren su propio servidor (RDR2). Reintenta solo hasta conectar.

    Misma interfaz que ChaosServer, así el motor no sabe quién abrió la conexión.
    """

    client_changed = Signal(bool)
    message_received = Signal(dict)

    RETRY_MS = 2000

    def __init__(self, parent=None):
        super().__init__(parent)
        self._socket = QWebSocket(parent=self)
        self._socket.connected.connect(self._on_connected)
        self._socket.disconnected.connect(self._on_disconnected)
        self._socket.textMessageReceived.connect(self._on_text)
        self._retry = QTimer(self)
        self._retry.setInterval(self.RETRY_MS)
        self._retry.timeout.connect(self._try_connect)
        self._url = QUrl()
        self._active = False
        self._connected = False

    def start(self, port: int) -> tuple[bool, str]:
        self._url = QUrl(f"ws://127.0.0.1:{int(port)}")
        self._active = True
        self._try_connect()
        self._retry.start()
        return True, ""

    def stop(self):
        self._active = False
        self._retry.stop()
        self._socket.abort()

    def is_listening(self) -> bool:
        return self._active

    def is_connected(self) -> bool:
        return self._connected

    def send(self, payload: dict):
        if self._connected:
            self._socket.sendTextMessage(json.dumps(payload, ensure_ascii=False))

    def _try_connect(self):
        if not self._active or self._connected:
            return
        if self._socket.state() != QAbstractSocket.SocketState.UnconnectedState:
            self._socket.abort()  # un intento anterior quedó colgado
        self._socket.open(self._url)

    def _on_connected(self):
        self._connected = True
        self.client_changed.emit(True)

    def _on_disconnected(self):
        if self._connected:
            self._connected = False
            self.client_changed.emit(False)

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
    effect_fired = Signal(dict)     # para el overlay: nombre, subtexto, gravedad, segundos
    log = Signal(str, bool)         # mensaje, ok
    connection_changed = Signal(bool)
    game_changed = Signal(str)

    TICK_MS = 250

    def __init__(self, settings: dict, parent=None):
        super().__init__(parent)
        self.settings = settings
        self.game = settings.get("game") if settings.get("game") in GAMES else DEFAULT_GAME
        self.server = None
        self._load_game()
        self.mod_info: dict = {}               # lo que mandó el mod al conectarse (RDR2: versión y efectos)
        self._chatters: deque[str] = deque(maxlen=60)  # para "Aparece alguien del chat" (RDR2)

        self.phase = "idle"
        self.time_left = 0
        self.phase_total = 0
        self.options: list[ChaosEffect] = []
        self.votes = [0, 0, 0]
        self.voters: set[str] = set()
        self.last_effect = ""
        self.modifiers: set[str] = set()       # reglas de la ronda actual (metaefectos)
        self.next_modifiers: set[str] = set()  # las que ganaron y valen desde la próxima ronda
        self.picked: list[int] = []            # ganadores de la votación que acaba de cerrar
        self._recent: deque[set[str]] = deque()
        self._events: deque[dict] = deque()
        self._event_wait = 0                   # segundos hasta poder lanzar el próximo evento
        self._ticks = 0
        self._votes_dirty = False

        self._timer = QTimer(self)
        self._timer.setInterval(self.TICK_MS)
        self._timer.timeout.connect(self._tick)

    # --- Juego ---
    @property
    def profile(self) -> GameProfile:
        return GAMES[self.game]

    @property
    def game_cfg(self) -> dict:
        """Ajustes de cada juego: puerto, efectos habilitados y niveles cambiados.

        Los de GTA SA están arriba de todo en settings (como antes de sumar RDR2); los demás, en
        settings[<juego>]. Lo demás (tiempos, votación, eventos, overlay) es igual para todos los juegos.
        """
        if self.game == DEFAULT_GAME:
            return self.settings
        cfg = self.settings.setdefault(self.game, {})
        cfg.setdefault("port", self.profile.default_port)
        cfg.setdefault("effect_overrides", {})
        cfg.setdefault("disabled_effects", None)
        return cfg

    def _load_game(self):
        self.effects = load_effects(effects_path(self.game))
        self._by_id = {e.id: e for e in self.effects}
        cfg = self.game_cfg
        if cfg.get("disabled_effects") is None:
            # Primera vez: respetar lo que venía desactivado en la lista del mod
            cfg["disabled_effects"] = [e.id for e in self.effects if not e.enabled]
        if self.server is not None:
            self.server.stop()
            self.server.deleteLater()
        self.server = ChaosClient(self) if self.profile.app_connects else ChaosServer(self)
        self.server.client_changed.connect(self._on_client_changed)
        self.server.message_received.connect(self._on_game_message)
        self.mod_info = {}

    def set_game(self, game: str) -> bool:
        """Cambia de juego (solo con el Chaos detenido): lista de efectos, puerto y conexión."""
        if game not in GAMES or self.running:
            return False
        if game == self.game:
            return True
        self.game = game
        self.settings["game"] = game
        self._recent.clear()
        self._load_game()
        self.game_changed.emit(game)
        self.state_changed.emit()
        return True

    @property
    def vote_source(self) -> str:
        """"app" o "mod". Solo el mod de GTA SA sabe contar votos de Kick por su cuenta."""
        return self.settings.get("vote_source", "app") if self.profile.mod_votes else "app"

    # --- Efectos ---
    def enabled_effects(self) -> list[ChaosEffect]:
        disabled = set(self.game_cfg.get("disabled_effects") or [])
        return [e for e in self.effects if e.id not in disabled]

    def set_effect_enabled(self, effect_id: str, enabled: bool):
        cfg = self.game_cfg
        disabled = set(cfg.get("disabled_effects") or [])
        if enabled:
            disabled.discard(effect_id)
        else:
            disabled.add(effect_id)
        cfg["disabled_effects"] = sorted(disabled)

    def level_override(self, effect_id: str) -> dict:
        return (self.game_cfg.get("effect_overrides") or {}).get(effect_id) or {}

    def reset_effect_levels(self, effect_id: str):
        (self.game_cfg.get("effect_overrides") or {}).pop(effect_id, None)

    def default_severity(self, effect_id: str) -> str:
        effect = self._by_id.get(effect_id)
        return effect.severity if effect and effect.severity else default_severity(effect_id)

    def default_rarity(self, effect_id: str) -> str:
        effect = self._by_id.get(effect_id)
        return effect.rarity if effect and effect.rarity else default_rarity(effect_id)

    def is_instant(self, effect_id: str) -> bool:
        effect = self._by_id.get(effect_id)
        return effect.instant if effect and effect.instant is not None else is_instant(effect_id)

    def severity_of(self, effect_id: str) -> str:
        value = self.level_override(effect_id).get("severity")
        return value if value in SEVERITY_NAMES else self.default_severity(effect_id)

    def rarity_of(self, effect_id: str) -> str:
        value = self.level_override(effect_id).get("rarity")
        return value if value in RARITY_WEIGHTS else self.default_rarity(effect_id)

    def set_effect_level(self, effect_id: str, severity: str | None = None, rarity: str | None = None):
        """Cambia gravedad o frecuencia de un efecto; solo se guarda lo que difiere del valor por defecto."""
        overrides = self.game_cfg.setdefault("effect_overrides", {})
        entry = dict(overrides.get(effect_id) or {})
        if severity is not None:
            entry["severity"] = severity
            if severity == self.default_severity(effect_id):
                entry.pop("severity")
        if rarity is not None:
            entry["rarity"] = rarity
            if rarity == self.default_rarity(effect_id):
                entry.pop("rarity")
        if entry:
            overrides[effect_id] = entry
        else:
            overrides.pop(effect_id, None)

    def severity_seconds(self, severity: str) -> int:
        seconds = (self.settings.get("severity_seconds") or {}).get(severity)
        return int(seconds or DEFAULT_SEVERITY_SECONDS.get(severity, 30))

    def duration_ms(self, effect: ChaosEffect) -> int:
        return self.severity_seconds(self.severity_of(effect.id)) * 1000

    def _pick(self, count: int, exclude=None, fresh: bool = True) -> list[ChaosEffect]:
        """Sorteo pesado por frecuencia, sin repetir. Con fresh, evita lo que salió en las últimas rondas."""
        pool = self.enabled_effects()
        if exclude:
            pool = [e for e in pool if not exclude(e)]
        if fresh and self._recent:
            seen = set().union(*self._recent)
            unseen = [e for e in pool if e.id not in seen]
            if len(unseen) >= count:
                pool = unseen
        picked = []
        while pool and len(picked) < count:
            weights = [RARITY_WEIGHTS[self.rarity_of(e.id)] for e in pool]
            picked.append(pool.pop(random.choices(range(len(pool)), weights=weights)[0]))
        return picked

    def _remember(self, ids):
        keep = max(0, int(self.settings.get("no_repeat_rounds", 4)))
        self._recent.append(set(ids))
        while len(self._recent) > keep:
            self._recent.popleft()

    def enabled_meta(self) -> list[ChaosEffect]:
        disabled = set(self.settings.get("meta_disabled") or [])
        return [m for mid, m in META_BY_ID.items() if mid not in disabled]

    # --- Ciclo ---
    @property
    def running(self) -> bool:
        return self.phase != "idle"

    @property
    def votes_hidden(self) -> bool:
        return "hidden" in self.modifiers and self.phase == "voting"

    def start(self) -> bool:
        if self.running:
            return True
        if len(self.enabled_effects()) < 3:
            self.log.emit("Hacen falta al menos 3 efectos habilitados.", False)
            return False
        port = int(self.game_cfg.get("port", self.profile.default_port))
        ok, err = self.server.start(port)
        if not ok:
            self.log.emit(err, False)
            return False
        self.log.emit(f"Chaos de {self.profile.name} iniciado. Esperando al juego en el puerto {port}…", True)
        self._start_round()
        self._timer.start()
        return True

    def stop(self):
        self._timer.stop()
        if self.profile.app_connects:
            self.server.send({"type": "idle"})  # que el mod deje de dibujar la barra y la votación
        self.server.stop()
        self.phase = "idle"
        self.time_left = 0
        self.options = []
        self.votes = [0, 0, 0]
        self.modifiers = set()
        self.next_modifiers = set()
        self._events.clear()
        self.state_changed.emit()
        self.log.emit("Chaos detenido.", True)

    def _set_phase(self, phase: str, seconds: int):
        self.phase = phase
        self.time_left = seconds
        self.phase_total = seconds
        self._ticks = 0
        self.state_changed.emit()

    def _start_round(self):
        self.modifiers, self.next_modifiers = self.next_modifiers, set()
        app_votes = self.vote_source == "app"
        metas = self.enabled_meta() if app_votes and not self.modifiers else []
        chance = float(self.settings.get("meta_chance", 15))
        if metas and random.random() * 100 < chance:
            self.options = self._pick(2) + [random.choice(metas)]
            random.shuffle(self.options)
        else:
            self.options = self._pick(3)
        self._remember(e.id for e in self.options if not e.is_meta)
        self.votes = [0, 0, 0]
        self.voters = set()
        self.picked = []
        two_phase = bool(self.settings.get("two_phase", False))
        seconds = int(self.settings.get("vote_window" if two_phase else "interval", 30))
        if "lightning" in self.modifiers:
            seconds = LIGHTNING_SECONDS
        self._set_phase("voting", max(5, seconds))
        self._send_votes(VOTE_UNDETERMINED)
        self._send_time()
        rules = f" [{', '.join(MODIFIER_NAMES[m] for m in sorted(self.modifiers))}]" if self.modifiers else ""
        self.log.emit("Nueva votación" + rules + ": " +
                      " · ".join(f"{i + 1}) {e.name}" for i, e in enumerate(self.options)), True)

    def _mode_label(self) -> str:
        return {"voting": "Votación", "cooldown": "Próxima votación", "rapid_fire": "Fuego rápido"}.get(self.phase, "")

    def _send_time(self):
        self.server.send({"type": "time", "data": {
            "remaining": max(0, self.time_left), "cooldown": max(1, self.phase_total), "mode": self._mode_label(),
            "rapidFire": self.phase == "rapid_fire"}})

    @property
    def game_voting(self) -> bool:
        return bool(self.settings.get("game_voting", True))

    def set_game_voting(self, show: bool):
        """Muestra u oculta la votación dibujada en el juego (el overlay de OBS sigue igual)."""
        self.settings["game_voting"] = bool(show)
        if self.phase == "voting":
            self._send_votes(VOTE_UNDETERMINED)

    def _send_votes(self, picked: int):
        if self.vote_source != "app":
            votes = [0, 0, 0]
        elif picked == VOTE_UNDETERMINED and "hidden" in self.modifiers:
            votes = [-1, -1, -1]   # el mod dibuja "?%"
        else:
            votes = list(self.votes)
        # Sin descripción el mod no dibuja la opción: así se apaga la votación en el juego
        names = [f"{i + 1}. {e.name}" if self.game_voting else "" for i, e in enumerate(self.options)]
        self.server.send({"type": "votes", "data": {
            "effects": names,
            "effectIDs": [e.id for e in self.options],
            "votes": votes,
            "pickedChoice": picked,
        }})

    def fire_effect(self, effect: ChaosEffect, subtext: str, duration_ms: int | None = None):
        severity = self.severity_of(effect.id)
        duration = self.duration_ms(effect) if duration_ms is None else duration_ms
        shown = subtext
        if duration_ms is None and not self.is_instant(effect.id):
            shown = f"{SEVERITY_NAMES[severity]} · {subtext}"
        self.server.send({"type": "effect", "data": {
            "effectID": effect.id, "displayName": effect.name, "duration": duration, "subtext": shown}})
        self.last_effect = effect.name
        self.effect_fired.emit({"name": effect.name, "subtext": subtext, "severity": severity,
                                "seconds": 0 if self.is_instant(effect.id) else duration // 1000, "meta": False})
        self.state_changed.emit()

    def _show_meta(self, meta: ChaosEffect, subtext: str):
        """En el juego, el metaefecto aparece en la lista de efectos con el efecto vacío del mod."""
        self.server.send({"type": "effect", "data": {
            "effectID": EMPTY_EFFECT_ID, "displayName": meta.name, "duration": 10000, "subtext": subtext}})
        self.last_effect = meta.name
        self.effect_fired.emit({"name": meta.name, "subtext": subtext, "severity": "", "seconds": 0,
                                "meta": True})
        self.state_changed.emit()

    def overlay_state(self) -> dict:
        """Todo lo que dibuja el overlay de OBS (votación, tiempo y reglas de la ronda)."""
        hidden = self.votes_hidden
        overlay = self.settings.get("overlay") or {}
        options = [{
            "name": e.name,
            "severity": "" if e.is_meta else self.severity_of(e.id),
            "meta": e.is_meta,
            "votes": None if hidden else self.votes[i],
        } for i, e in enumerate(self.options)] if self.phase in ("voting", "cooldown") else []
        return {
            "running": self.running,
            "phase": self.phase,
            "mode": self._mode_label(),
            "timeLeft": max(0, self.time_left),
            "total": max(1, self.phase_total),
            "options": options,
            "hidden": hidden,
            "totalVotes": None if hidden else sum(self.votes),
            "picked": list(self.picked),
            "rules": [MODIFIER_NAMES[m] for m in sorted(self.modifiers)],
            "next": [MODIFIER_NAMES[m] for m in sorted(self.next_modifiers)],
            "pending": len(self._events),
            "appVotes": self.vote_source == "app",
            "game": self.game,
            "style": overlay.get("style", "lacquer"),
            "position": "top" if str(overlay.get("position", "bottom")).startswith("top") else "bottom",
            "showEffects": bool(overlay.get("show_effects", True)),
        }

    def apply_meta(self, meta: ChaosEffect, subtext: str):
        if meta.id == "meta_triple":
            self._show_meta(meta, subtext)
            for effect in self._pick(3):
                self.fire_effect(effect, "Triple caos")
                self.log.emit(f"{effect.name} (triple caos)", True)
            return
        self.next_modifiers.add(META_MODIFIER[meta.id])
        self._show_meta(meta, "Próxima votación")
        self.log.emit(f"Próxima votación: {MODIFIER_NAMES[META_MODIFIER[meta.id]]}", True)

    def _tick(self):
        self._ticks += 1
        second = self._ticks % 4 == 0
        if second:
            self._run_events()

        if self.phase == "rapid_fire":
            if self._ticks % 2 == 0:
                excluded = self.profile.rapid_fire_excluded
                for effect in self._pick(1, lambda e: any(k in e.id for k in excluded), fresh=False):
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
            if not self.votes_hidden:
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

    def _winners(self) -> list[int]:
        """Índices ganadores según el modo de votación y las reglas de la ronda."""
        count = 2 if "double" in self.modifiers else 1
        idxs = list(range(len(self.options)))
        random.shuffle(idxs)  # desempate al azar
        if not sum(self.votes):
            return idxs[:count]
        if "inverse" in self.modifiers:
            return sorted(idxs, key=lambda i: self.votes[i])[:count]
        if self.settings.get("vote_mode", "most") == "proportional":
            picked = []
            while len(picked) < count:
                left = [i for i in idxs if i not in picked]
                weights = [self.votes[i] for i in left]
                picked.append(random.choices(left, weights=weights)[0] if sum(weights) else left[0])
            return picked
        return sorted(idxs, key=lambda i: -self.votes[i])[:count]

    def _finish_vote(self):
        if not self.options:
            return
        if self.vote_source == "mod":
            self.server.send({"type": "pick_winner", "data": {"duration": self.severity_seconds("normal") * 1000}})
            self.log.emit("Votación cerrada: el mod elige el ganador con los votos de Kick.", True)
            return
        winners = self._winners()
        self.picked = winners
        self._send_votes(sum(1 << i for i in winners))
        total = sum(self.votes)
        for idx in winners:
            effect = self.options[idx]
            subtext = f"Chat · {self.votes[idx]} de {total} votos" if total else "Elegido al azar"
            if effect.is_meta:
                self.apply_meta(effect, subtext)
            else:
                self.fire_effect(effect, subtext)
            self.log.emit(f"Ganó {effect.name} ({self.votes[idx]} de {total} votos)", True)

    # --- Entradas ---
    def handle_chat(self, data: dict):
        """Votos 1/2/3 desde el chat unificado (todas las plataformas habilitadas)."""
        if not isinstance(data, dict):
            return
        user = str(data.get("username") or "").strip()
        if user and self.running:
            if user in self._chatters:
                self._chatters.remove(user)
            self._chatters.append(user)
        if self.phase != "voting" or self.vote_source != "app":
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

    def handle_stream_event(self, data: dict):
        """Subs, donaciones, raids...: según la configuración, encolan un efecto o el fuego rápido."""
        if not self.running or not isinstance(data, dict):
            return
        cfg = self.settings.get("events") or {}
        if not cfg.get("enabled", True):
            return
        ev_type = str(data.get("type") or "")
        rule = (cfg.get("types") or {}).get(ev_type) or {}
        action = rule.get("action", "none")
        if action == "none":
            return
        platform = str(data.get("platform", ""))
        if platform and not (self.settings.get("platforms") or {}).get(platform, True):
            return
        try:
            amount = float(data.get("amount") or 1)
        except (TypeError, ValueError):
            amount = 1
        if amount < float(rule.get("min", 0) or 0):
            return
        if len(self._events) >= EVENT_QUEUE_MAX:
            self.log.emit(f"Cola de eventos llena: se descartó el {EVENT_NAMES.get(ev_type, ev_type)}.", False)
            return
        user = str(data.get("username") or "alguien")
        self._events.append({"action": action, "subtext": f"{EVENT_NAMES.get(ev_type, ev_type)} de @{user}"})
        self.state_changed.emit()

    @property
    def pending_events(self) -> int:
        return len(self._events)

    def _run_events(self):
        """Lanza los efectos de eventos de a uno, separados por settings["events"]["gap"] segundos."""
        if self._event_wait > 0:
            self._event_wait -= 1
            return
        if not self._events or self.phase == "rapid_fire":
            return
        ev = self._events[0]
        if ev["action"] == "rapid_fire":
            if self.phase != "voting":
                return  # espera a la próxima votación
            self._events.popleft()
            self.trigger_rapid_fire()
        else:
            self._events.popleft()
            levels = {"suave": ("suave",), "heavy": ("fuerte", "extremo")}.get(ev["action"])
            exclude = (lambda e: self.severity_of(e.id) not in levels) if levels else None
            picked = self._pick(1, exclude, fresh=False) or self._pick(1, fresh=False)
            for effect in picked:
                self.fire_effect(effect, ev["subtext"])
                self.log.emit(f"{effect.name} ({ev['subtext']})", True)
        self._event_wait = max(0, int((self.settings.get("events") or {}).get("gap", 8)))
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
        kind = data.get("type")
        payload = data.get("data") if isinstance(data.get("data"), dict) else {}
        if kind == "rapid_fire":
            self.trigger_rapid_fire()
        elif kind == "hello":
            self._on_hello(payload)
        elif kind == "status":
            on = bool(payload.get("enabled"))
            self.mod_info["enabled"] = on
            self.log.emit("El mod se prendió en el juego." if on else
                          "El mod se apagó en el juego (F7): los efectos no van a salir hasta prenderlo.", on)
            self.state_changed.emit()
        elif kind == "request_viewer_name":
            name = random.choice(list(self._chatters)) if self._chatters else "Alguien del chat"
            self.server.send({"type": "viewer_name", "data": {"name": name}})
            self.log.emit(f"Aparece @{name} en el juego", True)

    def _on_hello(self, payload: dict):
        """El mod de RDR2 se presenta: versión, si está prendido y sus efectos (para avisar diferencias)."""
        mod_ids = {str(e.get("id")) for e in payload.get("effects") or [] if isinstance(e, dict)}
        self.mod_info = {"version": str(payload.get("version") or "?"), "enabled": bool(payload.get("enabled")),
                         "effects": len(mod_ids)}
        self.log.emit(f"Mod {self.mod_info['version']} conectado: {len(mod_ids)} efectos.", True)
        missing = [e.name for e in self.effects if mod_ids and e.id not in mod_ids]
        if missing:
            self.log.emit(f"El mod no tiene {len(missing)} efecto(s) de la lista y no van a hacer nada: "
                          + ", ".join(missing[:5]) + ("…" if len(missing) > 5 else ""), False)
        self.state_changed.emit()

    def _on_client_changed(self, connected: bool):
        if not connected:
            self.mod_info = {}
        self.log.emit("Juego conectado." if connected else "El juego se desconectó.", connected)
        self.connection_changed.emit(connected)
        if connected and self.phase == "voting":
            self._send_votes(VOTE_UNDETERMINED)
            self._send_time()
