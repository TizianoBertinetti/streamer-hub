"""Comunidad: encuestas, predicciones, metas y rankings que el chat mueve y OBS muestra.

  Encuesta      el streamer (o un mod con !encuesta) hace una pregunta con 2 a 5 opciones; el chat
                vota escribiendo el número. Al terminar el tiempo se muestra el resultado.
  Predicción    "¿Gana o pierde?": el chat elige un lado mientras está abierta, el streamer la
                cierra y marca el resultado; los que acertaron suman en el ranking.
  Metas         barras que avanzan solas con follows, subs, regalos, donaciones o bits, o a mano.
  Ranking       los que más chatean, regalan subs, donan o aciertan predicciones.

La lógica no tiene reloj propio: `tick()` se llama una vez por segundo (un QTimer en la app, a
mano en tests/test_community.py). El overlay recibe todo junto con "community_state" y dibuja.
"""
from __future__ import annotations

import re
import uuid

from PySide6.QtCore import QObject, QTimer, Signal

from tts import is_mod

POLL_MIN_OPTIONS, POLL_MAX_OPTIONS = 2, 5
PRED_MIN_OPTIONS, PRED_MAX_OPTIONS = 2, 4

GOAL_KINDS = (
    ("follow", "Follows"),
    ("sub", "Suscripciones"),
    ("gift", "Subs regalados"),
    ("donation", "Donaciones"),
    ("bits", "Bits"),
    ("manual", "A mano"),
)
GOAL_KIND_NAMES = dict(GOAL_KINDS)
# Tipo de evento de alerta -> tipo de meta que lo cuenta
EVENT_TO_GOAL = {"follow": "follow", "sub": "sub", "resub": "sub", "gift": "gift",
                 "donation": "donation", "bits": "bits"}

BOARDS = (
    ("chat", "Los que más chatean", "mensajes"),
    ("gifts", "Regaladores de subs", "subs"),
    ("donations", "Donadores", "donado"),
    ("bits", "Bits", "bits"),
    ("predictions", "Videntes", "aciertos"),
)
BOARD_NAMES = {k: n for k, n, _ in BOARDS}
BOARD_UNITS = {k: u for k, _, u in BOARDS}

# Dónde se dibuja cada cosa en pantalla: lugar (una de las 9 zonas), márgenes en píxeles y tamaño en %
POSITIONS = ("top-left", "top", "top-right", "left", "center", "right", "bottom-left", "bottom", "bottom-right")
ELEMENTS = (("poll", "Encuesta"), ("prediction", "Predicción"), ("goals", "Metas"), ("board", "Ranking"))
DEFAULT_LAYOUT = {
    "poll": {"pos": "top", "mx": 28, "my": 28, "scale": 100},
    "prediction": {"pos": "top", "mx": 28, "my": 28, "scale": 100},
    "goals": {"pos": "top-left", "mx": 28, "my": 28, "scale": 100},
    "board": {"pos": "top-right", "mx": 28, "my": 28, "scale": 100},
}


def layout_of(settings) -> dict:
    """El lugar de cada elemento, completando y acotando lo guardado en los ajustes."""
    saved = settings.get("layout") or {}
    out = {}
    for key, base in DEFAULT_LAYOUT.items():
        item = dict(base)
        got = saved.get(key) or {}
        if got.get("pos") in POSITIONS:
            item["pos"] = got["pos"]
        for field, low, high in (("mx", 0, 800), ("my", 0, 500), ("scale", 40, 250)):
            try:
                item[field] = min(high, max(low, int(got.get(field, item[field]))))
            except (TypeError, ValueError):
                pass
        out[key] = item
    return out


_NUMBER = re.compile(r"^[!#]?\s*(\d)\s*$")


def parse_choice(text, options, numbers_ok=True):
    """"2", "#2", "!2" o el texto exacto de una opción -> índice. None si no es un voto.

    Con `numbers_ok` en False (otro juego usa los números) solo valen "!2" y el texto."""
    text = str(text or "").strip()
    if not text:
        return None
    m = _NUMBER.match(text)
    if m:
        if not numbers_ok and not text.startswith("!"):
            return None
        idx = int(m.group(1)) - 1
        return idx if 0 <= idx < len(options) else None
    low = text.lower()
    for i, opt in enumerate(options):
        if low == str(opt).strip().lower():
            return i
    return None


def split_question(text):
    """"¿Cuál juego? | A | B | C" -> ("¿Cuál juego?", ["A", "B", "C"])."""
    parts = [p.strip() for p in str(text or "").split("|")]
    parts = [p for p in parts if p]
    if not parts:
        return "", []
    return parts[0], parts[1:]


def _percent(votes, total):
    return round(100 * votes / total) if total else 0


class CommunityEngine(QObject):
    state_changed = Signal()
    log = Signal(str, bool)
    goal_reached = Signal(dict)
    prediction_hit = Signal(str, str)   # plataforma, usuario que acertó

    def __init__(self, settings, parent=None, save=None, numbers_blocked=None):
        super().__init__(parent)
        self.settings = settings
        self._save = save or (lambda: None)
        self._numbers_blocked = numbers_blocked or (lambda: False)
        self._dirty = False
        self._stats_dirty = False
        self.session = {k: {} for k, _, _ in BOARDS}

        # Encuesta
        self.poll = None            # None, o dict con question, options, votes, left, total, ended
        self._poll_voters = {}      # voter -> índice
        self._poll_hide = 0
        # Predicción
        self.pred = None            # idem, con state: open / locked / resolved
        self._pred_voters = {}
        self._pred_hide = 0

        self.timer = QTimer(self)
        self.timer.setInterval(1000)
        self.timer.timeout.connect(self.tick)

    # --- Arranque ---
    def start_timer(self):
        self.timer.start()

    @property
    def enabled(self) -> bool:
        return bool(self.settings.get("enabled", True))

    def _platform_ok(self, platform) -> bool:
        return bool((self.settings.get("platforms") or {}).get(str(platform), True))

    def _arm(self):
        # El reloj solo corre mientras hay algo que contar o guardar
        if not self.timer.isActive():
            self.timer.start()

    def _changed(self):
        self._dirty = True
        self._arm()

    def _emit_now(self):
        self._dirty = False
        self._arm()
        self.state_changed.emit()

    # --- Reloj ---
    def tick(self):
        changed = self._dirty
        if self.poll:
            if self.poll["state"] == "open":
                self.poll["left"] -= 1
                changed = True
                if self.poll["left"] <= 0:
                    self.close_poll()
            elif self._poll_hide > 0:
                self._poll_hide -= 1
                if self._poll_hide == 0:
                    self.poll = None
                    changed = True
        if self.pred:
            if self.pred["state"] == "open":
                self.pred["left"] -= 1
                changed = True
                if self.pred["left"] <= 0:
                    self.lock_prediction()
            elif self.pred["state"] == "resolved" and self._pred_hide > 0:
                self._pred_hide -= 1
                if self._pred_hide == 0:
                    self.pred = None
                    changed = True
        if self._stats_dirty:
            self._stats_dirty = False
            self._save()
        if changed:
            self._emit_now()
        if not (self.poll or self.pred or self._dirty or self._stats_dirty):
            self.timer.stop()

    # --- Encuesta ---
    def start_poll(self, question, options, seconds=None) -> bool:
        options = [str(o).strip() for o in options if str(o).strip()]
        question = str(question or "").strip()
        if not question or not (POLL_MIN_OPTIONS <= len(options) <= POLL_MAX_OPTIONS):
            return False
        if self.poll and self.poll["state"] == "open":
            return False
        seconds = max(5, int(seconds or (self.settings.get("poll") or {}).get("seconds", 60)))
        self.poll = {"state": "open", "question": question, "options": options,
                     "votes": [0] * len(options), "left": seconds, "total": seconds}
        self._poll_voters = {}
        self._poll_hide = 0
        self.log.emit(f"Encuesta abierta: {question}", True)
        self._emit_now()
        return True

    def close_poll(self):
        if not self.poll or self.poll["state"] != "open":
            return
        self.poll["state"] = "closed"
        self.poll["left"] = 0
        self._poll_hide = max(3, int((self.settings.get("poll") or {}).get("hide_after", 12)))
        votes = self.poll["votes"]
        total = sum(votes)
        if total:
            top = max(votes)
            names = [o for o, v in zip(self.poll["options"], votes) if v == top]
            self.log.emit(f"Encuesta cerrada: ganó {' / '.join(names)} ({top} de {total} votos)", True)
        else:
            self.log.emit("Encuesta cerrada sin votos.", False)
        self._emit_now()

    def cancel_poll(self):
        if self.poll:
            self.poll = None
            self._poll_voters = {}
            self._poll_hide = 0
            self.log.emit("Encuesta cancelada.", False)
            self._emit_now()

    # --- Predicción ---
    def start_prediction(self, question, options, seconds=None) -> bool:
        options = [str(o).strip() for o in options if str(o).strip()]
        question = str(question or "").strip()
        if not question or not (PRED_MIN_OPTIONS <= len(options) <= PRED_MAX_OPTIONS):
            return False
        if self.pred and self.pred["state"] in ("open", "locked"):
            return False
        seconds = max(5, int(seconds or (self.settings.get("prediction") or {}).get("seconds", 90)))
        self.pred = {"state": "open", "question": question, "options": options,
                     "votes": [0] * len(options), "left": seconds, "total": seconds, "winner": None}
        self._pred_voters = {}
        self._pred_hide = 0
        self.log.emit(f"Predicción abierta: {question}", True)
        self._emit_now()
        return True

    def lock_prediction(self):
        if not self.pred or self.pred["state"] != "open":
            return
        self.pred["state"] = "locked"
        self.pred["left"] = 0
        self.log.emit(f"Predicción cerrada: {sum(self.pred['votes'])} votos. Falta marcar el resultado.", True)
        self._emit_now()

    def resolve_prediction(self, winner: int) -> int:
        """Marca la opción correcta. Devuelve cuántos acertaron (-1 si no se pudo)."""
        if not self.pred or self.pred["state"] not in ("open", "locked"):
            return -1
        if not 0 <= winner < len(self.pred["options"]):
            return -1
        self.pred["state"] = "resolved"
        self.pred["winner"] = winner
        self.pred["left"] = 0
        self._pred_hide = max(3, int((self.settings.get("prediction") or {}).get("hide_after", 15)))
        hits = [v for v, idx in self._pred_voters.items() if idx == winner]
        for voter in hits:
            platform, _, user = voter.partition(":")
            self._bump("predictions", platform, user, 1)
            self.prediction_hit.emit(platform, user)
        self.pred["hits"] = len(hits)
        self.log.emit(f"Predicción resuelta: «{self.pred['options'][winner]}», acertaron {len(hits)}.", True)
        self._emit_now()
        return len(hits)

    def cancel_prediction(self):
        if self.pred:
            self.pred = None
            self._pred_voters = {}
            self._pred_hide = 0
            self.log.emit("Predicción cancelada.", False)
            self._emit_now()

    # --- Metas ---
    @property
    def goals(self) -> list:
        return self.settings.setdefault("goals", [])

    def add_goal(self, label, kind, target) -> dict | None:
        label = str(label or "").strip()
        try:
            target = int(target)
        except (TypeError, ValueError):
            return None
        if not label or target < 1 or kind not in GOAL_KIND_NAMES:
            return None
        goal = {"id": uuid.uuid4().hex[:8], "label": label, "kind": kind, "target": target,
                "current": 0, "done": False}
        self.goals.append(goal)
        self._after_goals()
        return goal

    def remove_goal(self, goal_id):
        self.settings["goals"] = [g for g in self.goals if g.get("id") != goal_id]
        self._after_goals()

    def reset_goal(self, goal_id):
        for g in self.goals:
            if g.get("id") == goal_id:
                g["current"] = 0
                g["done"] = False
        self._after_goals()

    def update_goal(self, goal_id, **fields):
        for g in self.goals:
            if g.get("id") == goal_id:
                g.update({k: v for k, v in fields.items() if k in ("label", "target", "current", "kind")})
                g["done"] = g.get("current", 0) >= g.get("target", 1)
        self._after_goals()

    def add_to_goal(self, goal_id, amount):
        for g in self.goals:
            if g.get("id") == goal_id:
                self._advance(g, amount)
        self._after_goals()

    def _advance(self, goal, amount):
        goal["current"] = max(0, goal.get("current", 0) + amount)
        reached = goal["current"] >= goal.get("target", 1)
        if reached and not goal.get("done"):
            goal["done"] = True
            self.log.emit(f"¡Meta cumplida: {goal['label']}!", True)
            self.goal_reached.emit(dict(goal))
        elif not reached:
            goal["done"] = False

    def _after_goals(self):
        self._stats_dirty = True
        self._emit_now()

    # --- Ranking ---
    def _bump(self, board, platform, user, amount):
        user = str(user or "").strip()
        if not user or amount <= 0:
            return
        key = f"{platform}:{user.lower()}"
        for store in (self.session[board], self.settings.setdefault("stats", {}).setdefault(board, {})):
            entry = store.setdefault(key, {"name": user, "n": 0})
            entry["name"] = user
            entry["n"] += amount
        self._stats_dirty = True
        self._changed()

    def leaderboard(self, board, scope=None, size=None) -> list:
        cfg = self.settings.get("leaderboard") or {}
        scope = scope or cfg.get("scope", "session")
        size = size or int(cfg.get("size", 5))
        store = self.session[board] if scope == "session" else (self.settings.get("stats") or {}).get(board, {})
        rows = sorted(store.values(), key=lambda e: (-e["n"], e["name"].lower()))
        out = []
        for e in rows[:size]:
            n = e["n"]
            out.append({"name": e["name"], "value": round(n, 2) if isinstance(n, float) and n % 1 else int(n)})
        return out

    def reset_leaderboard(self, scope="session"):
        if scope == "session":
            self.session = {k: {} for k, _, _ in BOARDS}
        else:
            self.settings["stats"] = {}
        self._stats_dirty = True
        self._emit_now()

    def _ignored(self, user) -> bool:
        ignore = [str(u).strip().lower() for u in (self.settings.get("leaderboard") or {}).get("ignore", [])]
        return str(user or "").strip().lower() in ignore

    # --- Entradas ---
    def handle_chat(self, data):
        if not self.enabled or not isinstance(data, dict):
            return
        platform = str(data.get("platform", ""))
        if not self._platform_ok(platform):
            return
        if data.get("type") == "reward":
            return
        user = str(data.get("username", "")).strip()
        text = str(data.get("message", "") or "").strip()
        if not user or not text:
            return
        if self._mod_command(data, text):
            return
        voted = self._vote(platform, user, text)
        if not voted and not text.startswith("!") and not self._ignored(user):
            self._bump("chat", platform, user, 1)

    def _vote(self, platform, user, text) -> bool:
        voter = f"{platform}:{user.lower()}"
        numbers_ok = not self._numbers_blocked()
        counted = False
        if self.poll and self.poll["state"] == "open":
            idx = parse_choice(text, self.poll["options"], numbers_ok)
            if idx is not None and voter not in self._poll_voters:
                self._poll_voters[voter] = idx
                self.poll["votes"][idx] += 1
                self._changed()
                counted = True
        if self.pred and self.pred["state"] == "open":
            idx = parse_choice(text, self.pred["options"], numbers_ok)
            if idx is not None and voter not in self._pred_voters:
                self._pred_voters[voter] = idx
                self.pred["votes"][idx] += 1
                self._changed()
                counted = True
        return counted

    def _mod_command(self, data, text) -> bool:
        """!encuesta y !prediccion para mods (y el dueño del canal)."""
        low = text.lower()
        poll_cmd = str((self.settings.get("poll") or {}).get("command", "!encuesta")).lower()
        pred_cmd = str((self.settings.get("prediction") or {}).get("command", "!prediccion")).lower()
        for cmd, kind in ((poll_cmd, "poll"), (pred_cmd, "pred")):
            if not cmd or not (low == cmd or low.startswith(cmd + " ")):
                continue
            if not is_mod(data.get("badges")):
                return True     # lo escribió alguien sin permiso: se ignora, pero no cuenta como charla
            rest = text[len(cmd):].strip()
            word = rest.lower()
            if kind == "poll":
                if word in ("cancelar", "cancel"):
                    self.cancel_poll()
                elif word in ("cerrar", "terminar", "fin"):
                    self.close_poll()
                else:
                    q, opts = split_question(rest)
                    if not self.start_poll(q, opts):
                        self.log.emit("!encuesta: pregunta | opción | opción (de 2 a 5 opciones).", False)
            else:
                if word in ("cancelar", "cancel"):
                    self.cancel_prediction()
                elif word in ("cerrar", "lock"):
                    self.lock_prediction()
                elif word.startswith(("ganador", "resultado")) and word.split()[-1].isdigit():
                    self.resolve_prediction(int(word.split()[-1]) - 1)
                else:
                    q, opts = split_question(rest)
                    if not self.start_prediction(q, opts):
                        self.log.emit("!prediccion: pregunta | opción | opción (de 2 a 4 opciones).", False)
            return True
        return False

    def handle_alert(self, data):
        """Follows, subs, regalos, donaciones y bits: avanzan metas y rankings."""
        if not self.enabled or not isinstance(data, dict):
            return
        platform = str(data.get("platform", ""))
        if not self._platform_ok(platform):
            return
        ev = str(data.get("type") or "")
        kind = EVENT_TO_GOAL.get(ev)
        if not kind:
            return
        try:
            amount = float(data.get("amount") or 1)
        except (TypeError, ValueError):
            amount = 1
        if kind in ("follow", "sub"):
            amount = 1
        user = str(data.get("username") or "")
        touched = False
        for goal in self.goals:
            if goal.get("kind") == kind:
                self._advance(goal, int(amount) if amount == int(amount) else amount)
                touched = True
        board = {"gift": "gifts", "donation": "donations", "bits": "bits"}.get(kind)
        if board and user and not self._ignored(user):
            self._bump(board, platform, user, amount)
        if touched:
            self._after_goals()

    # --- Para el overlay y la app ---
    def poll_view(self):
        p = self.poll
        if not p:
            return None
        total = sum(p["votes"])
        top = max(p["votes"]) if total else 0
        return {
            "state": p["state"], "question": p["question"], "left": p["left"], "total": p["total"],
            "totalVotes": total,
            "options": [{"name": o, "votes": v, "pct": _percent(v, total),
                         "winner": p["state"] == "closed" and bool(total) and v == top}
                        for o, v in zip(p["options"], p["votes"])],
        }

    def prediction_view(self):
        p = self.pred
        if not p:
            return None
        total = sum(p["votes"])
        return {
            "state": p["state"], "question": p["question"], "left": p["left"], "total": p["total"],
            "totalVotes": total, "hits": p.get("hits", 0),
            "options": [{"name": o, "votes": v, "pct": _percent(v, total),
                         "winner": p["winner"] == i}
                        for i, (o, v) in enumerate(zip(p["options"], p["votes"]))],
        }

    def overlay_state(self) -> dict:
        cfg = self.settings
        lb = cfg.get("leaderboard") or {}
        boards = [b for b in (lb.get("boards") or ["chat"]) if b in BOARD_NAMES] or ["chat"]
        return {
            "enabled": self.enabled,
            "style": cfg.get("style", "lacquer"),
            "layout": layout_of(cfg),
            "poll": self.poll_view(),
            "prediction": self.prediction_view(),
            "goals": [{"id": g["id"], "label": g["label"], "kind": g["kind"], "target": g["target"],
                       "current": g["current"], "done": bool(g.get("done"))} for g in self.goals],
            "leaderboard": {
                "scope": lb.get("scope", "session"),
                "rotate": int(lb.get("rotate", 12)),
                "boards": [{"key": b, "title": BOARD_NAMES[b], "unit": BOARD_UNITS[b],
                            "rows": self.leaderboard(b)} for b in boards],
            },
        }
