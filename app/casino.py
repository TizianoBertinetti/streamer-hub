"""Casino del chat: tragamonedas, ruleta y blackjack, solo para divertirse (sin puntos ni apuestas).

Hay una sola mesa y un overlay chico en una esquina (backend/public_casino/): se juega una
partida a la vez y las que llegan mientras tanto esperan en una cola corta.

  !slots                 tira el tragamonedas
  !ruleta rojo|negro|par|impar|verde|<0-36>
                         abre una ronda de apuestas (o se suma a la abierta); al terminar el
                         tiempo gira una vez para todos y se muestran los que acertaron
  !bj                    reparte una mano de blackjack contra la banca;
  !pedir / !plantarse    solo el que la empezó; si no contesta, se planta solo

La lógica es determinista con un `rng` y un `clock` inyectables (tests/test_casino.py).
El overlay recibe el estado completo con "casino_state" y lo dibuja.
"""
from __future__ import annotations

import random
import time
from datetime import datetime

from PySide6.QtCore import QObject, QTimer, Signal

from tts import is_mod

GAMES = {"slots": "Tragamonedas", "roulette": "Ruleta", "blackjack": "Blackjack"}

# --- Tragamonedas ---
KANJI_SYMBOLS = ["7", "B", "C", "D", "E", "F"]   # 7 = el siete: triple de 7 es el premio mayor
SPIN_SECONDS = 3.4
SLOTS_RESULT_SECONDS = 4.0

# --- Ruleta (europea, un solo cero) ---
RED = {1, 3, 5, 7, 9, 12, 14, 16, 18, 19, 21, 23, 25, 27, 30, 32, 34, 36}
WHEEL_SECONDS = 4.5
ROULETTE_RESULT_SECONDS = 6.0
BET_WORDS = {
    "rojo": "red", "roja": "red", "red": "red",
    "negro": "black", "negra": "black", "black": "black",
    "par": "even", "even": "even",
    "impar": "odd", "odd": "odd",
    "verde": "0", "green": "0", "cero": "0",
}
BET_NAMES = {"red": "rojo", "black": "negro", "even": "par", "odd": "impar"}

# --- Blackjack ---
SUITS = "♠♥♦♣"
RANKS = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"]
BJ_RESULT_SECONDS = 5.0
DEALER_STEP_SECONDS = 0.9
RESULT_NAMES = {"blackjack": "¡Blackjack!", "win": "Ganó", "push": "Empate", "lose": "Perdió",
                "bust": "Se pasó"}


def number_color(n: int) -> str:
    return "green" if n == 0 else ("red" if n in RED else "black")


def parse_bet(text: str):
    """"rojo" -> "red", "17" -> "17", "0"/"verde" -> "0". None si no es una apuesta válida."""
    word = (text or "").strip().lower().lstrip("#")
    if word in BET_WORDS:
        return BET_WORDS[word]
    if word.isdigit() and 0 <= int(word) <= 36:
        return str(int(word))
    return None


def bet_label(bet: str) -> str:
    return BET_NAMES.get(bet, "verde (0)" if bet == "0" else f"al {bet}")


def bet_wins(bet: str, n: int) -> bool:
    if bet == "red":
        return number_color(n) == "red"
    if bet == "black":
        return number_color(n) == "black"
    if bet == "even":
        return n != 0 and n % 2 == 0
    if bet == "odd":
        return n % 2 == 1
    return bet == str(n)


def hand_value(cards) -> int:
    total, aces = 0, 0
    for rank, _ in cards:
        if rank == "A":
            total, aces = total + 11, aces + 1
        elif rank in ("J", "Q", "K"):
            total += 10
        else:
            total += int(rank)
    while total > 21 and aces:
        total, aces = total - 10, aces - 1
    return total


def slots_outcome(reels) -> str:
    a, b, c = reels
    if a == b == c:
        return "jackpot" if a == 0 else "win"
    if a == b or b == c or a == c:
        return "pair"
    return "lose"


class CasinoEngine(QObject):
    state_changed = Signal(dict)     # lo que se manda al overlay
    queue_changed = Signal(list)
    winners_changed = Signal()
    won = Signal(str)                # usuario que ganó una partida
    charge = None                    # función (usuario, plataforma) -> bool que cobra la partida en puntos
    log = Signal(str, bool)

    def __init__(self, settings: dict, parent=None, rng: random.Random | None = None, clock=time.monotonic,
                 emotes=None):
        super().__init__(parent)
        self.settings = settings
        self.rng = rng or random.Random()
        self.clock = clock
        self.emotes = emotes            # callable -> [(nombre, url)] para los símbolos de emotes
        self.queue: list[dict] = []
        self.current: dict | None = None
        self.wins: dict[str, int] = {}  # usuario -> partidas ganadas en la sesión
        self._last_play: dict[str, float] = {}
        self._seq = 0
        self._timer = QTimer(self)
        self._timer.setInterval(250)
        self._timer.timeout.connect(self.tick)   # corre solo mientras hay una partida en curso

    # ------------------------------------------------------------------
    # Comandos del chat
    # ------------------------------------------------------------------
    @property
    def enabled(self) -> bool:
        return bool(self.settings.get("enabled", True))

    def set_enabled(self, value: bool):
        self.settings["enabled"] = bool(value)
        if not value:
            self.clear()

    def _commands(self, key: str) -> list[str]:
        raw = (self.settings.get("commands") or {}).get(key, "")
        return [c.strip().lower() for c in raw.split(",") if c.strip()]

    def handle_chat(self, data: dict):
        if not self.enabled or data.get("type") == "reward":
            return
        platform = data.get("platform", "")
        if not self.settings.get("platforms", {}).get(platform, True):
            return
        words = (data.get("message") or "").strip().split()
        if not words:
            return
        cmd = words[0].lower()
        user = data.get("username") or "alguien"
        mod = is_mod(data.get("badges"))
        games = self.settings.get("games", {})

        if cmd in self._commands("hit") or cmd in self._commands("stand"):
            self._bj_action(user, "hit" if cmd in self._commands("hit") else "stand")
            return
        if cmd in self._commands("slots") and games.get("slots", True):
            self.request("slots", user, platform, mod=mod)
        elif cmd in self._commands("roulette") and games.get("roulette", True):
            bet = parse_bet(words[1]) if len(words) > 1 else None
            if bet is None:
                self._log(f"△ @{user}: la ruleta necesita una apuesta (rojo, negro, par, impar o un número)", False)
                return
            self.request("roulette", user, platform, bet=bet, mod=mod)
        elif cmd in self._commands("blackjack") and games.get("blackjack", True):
            self.request("blackjack", user, platform, mod=mod)

    def _cooldown_left(self, user: str, platform: str) -> float:
        cd = float(self.settings.get("user_cooldown", 30))
        last = self._last_play.get(f"{platform}:{user.lower()}", -1e9)
        return cd - (self.clock() - last)

    def request(self, game: str, user: str, platform: str = "", bet: str | None = None, mod: bool = False,
                test: bool = False) -> bool:
        """Pide una partida. Devuelve True si se jugó, se sumó a la ronda o quedó en cola."""
        key = f"{platform}:{user.lower()}"
        # Ronda de ruleta abierta: sumarse no tiene cooldown (y se puede cambiar la apuesta)
        cur = self.current
        if game == "roulette" and cur and cur["game"] == "roulette" and cur["phase"] == "betting":
            self._add_bet(cur, user, bet)
            return True
        if game == "roulette":
            pending = next((q for q in self.queue if q["game"] == "roulette"), None)
            if pending:   # ya hay una ronda esperando turno: la apuesta se suma a esa
                pending.setdefault("bets", {})[user] = bet
                self._emit_queue()
                return True
        if not (mod or test):
            left = self._cooldown_left(user, platform)
            if left > 0:
                self._log(f"△ @{user} en cooldown ({int(left) + 1} s)", False)
                return False
            if any(q["key"] == key for q in self.queue) or (cur and cur.get("key") == key):
                return False
        if len(self.queue) >= int(self.settings.get("max_queue", 5)) and not test:
            self._log(f"△ Mesa llena: no entró la partida de @{user}", False)
            return False
        # Si jugar cuesta puntos, se cobra recién acá: cuando ya se sabe que la partida entra
        if not test and self.charge is not None and not self.charge(user, platform):
            self._log(f"△ @{user} no tiene puntos suficientes para jugar", False)
            return False
        self._last_play[key] = self.clock()
        item = {"game": game, "user": user, "platform": platform, "key": key}
        if game == "roulette":
            item["bets"] = {user: bet}
        self.queue.append(item)
        self._emit_queue()
        if self.current is None:
            self._next()
        return True

    # ------------------------------------------------------------------
    # Mesa
    # ------------------------------------------------------------------
    def _next(self):
        self.current = None
        if not self.queue:
            self._emit_state()
            return
        item = self.queue.pop(0)
        self._emit_queue()
        self._seq += 1
        getattr(self, f"_start_{item['game']}")(item)

    def _arm(self):
        if not self._timer.isActive():
            self._timer.start()

    def tick(self):
        cur = self.current
        if not cur:
            self._timer.stop()
            return
        now = self.clock()
        if cur["game"] == "roulette" and cur["phase"] == "betting":
            left = max(0, int(cur["closes"] - now + 0.999))
            if left != cur.get("left"):
                cur["left"] = left
                self._emit_state()
            if now >= cur["closes"]:
                self._spin_roulette(cur)
            return
        if cur["game"] == "blackjack" and cur["phase"] == "playing":
            left = max(0, int(cur["deadline"] - now + 0.999))
            if left != cur.get("left"):
                cur["left"] = left
                self._emit_state()
            if now >= cur["deadline"]:
                self._log(f"△ @{cur['user']} no contestó: se planta", False)
                self._bj_stand(cur)
            return
        if cur["game"] == "blackjack" and cur["phase"] == "dealer" and now >= cur["next_step"]:
            self._dealer_step(cur)
            return
        if now >= cur.get("until", float("inf")):
            self._next()

    def cancel_current(self):
        if self.current:
            self._log(f"△ Partida de {GAMES[self.current['game']].lower()} cancelada", False)
        self._next()

    def clear(self):
        self.queue.clear()
        self._emit_queue()
        self.current = None
        self._emit_state()

    def _win(self, user: str):
        self.wins[user] = self.wins.get(user, 0) + 1
        self.winners_changed.emit()
        self.won.emit(user)

    def top_winners(self, n=8):
        return sorted(self.wins.items(), key=lambda kv: -kv[1])[:n]

    def reset_winners(self):
        self.wins.clear()
        self.winners_changed.emit()

    # --- Tragamonedas ---
    def _symbols(self):
        if self.settings.get("slot_symbols") == "emotes" and self.emotes:
            pool = [e for e in self.emotes() if e[1]]
            if len(pool) >= 6:
                chosen = self.rng.sample(pool, 6)
                return [{"t": name, "url": url} for name, url in chosen]
        return [{"t": k} for k in KANJI_SYMBOLS]

    def _start_slots(self, item):
        n = 6
        if self.rng.random() < float(self.settings.get("slots_luck", 0.06)):
            s = self.rng.randrange(n)          # un empujoncito para que el triple no sea imposible
            reels = [s, s, s]
        else:
            reels = [self.rng.randrange(n) for _ in range(3)]
        outcome = slots_outcome(reels)
        self.current = dict(item, id=self._seq, symbols=self._symbols(), reels=reels, outcome=outcome,
                            phase="spin", until=self.clock() + SPIN_SECONDS + SLOTS_RESULT_SECONDS)
        if outcome in ("jackpot", "win"):
            self._win(item["user"])
        names = " ".join(self.current["symbols"][r]["t"] for r in reels)
        text = {"jackpot": "¡PREMIO MAYOR!", "win": "ganó", "pair": "casi", "lose": "nada"}[outcome]
        self._log(f"○ Tragamonedas de @{item['user']}: {names} — {text}", outcome in ("jackpot", "win"))
        self._emit_state()

    # --- Ruleta ---
    def _start_roulette(self, item):
        secs = int(self.settings.get("roulette_seconds", 20))
        self.current = dict(item, id=self._seq, phase="betting", closes=self.clock() + secs, left=secs,
                            bets=dict(item.get("bets", {})))
        self._log(f"○ Ruleta abierta por @{item['user']} ({secs} s para apostar)", True)
        self._emit_state()

    def _add_bet(self, cur, user, bet):
        if user not in cur["bets"]:
            self._log(f"○ @{user} apuesta {bet_label(bet)}", True)
        cur["bets"][user] = bet
        self._emit_state()

    def _spin_roulette(self, cur):
        n = self.rng.randrange(37)
        winners = [u for u, b in cur["bets"].items() if bet_wins(b, n)]
        for u in winners:
            self._win(u)
        cur.update(phase="spin", number=n, color=number_color(n), winners=winners,
                   until=self.clock() + WHEEL_SECONDS + ROULETTE_RESULT_SECONDS)
        color = {"red": "rojo", "black": "negro", "green": "verde"}[cur["color"]]
        who = ", ".join(f"@{u}" for u in winners) if winners else "nadie"
        self._log(f"○ Ruleta: salió el {n} {color}. Acertaron: {who}", bool(winners))
        self._emit_state()

    # --- Blackjack ---
    def _start_blackjack(self, item):
        deck = [(r, s) for s in SUITS for r in RANKS]
        self.rng.shuffle(deck)
        player = [deck.pop(), deck.pop()]
        dealer = [deck.pop(), deck.pop()]
        timeout = float(self.settings.get("blackjack_timeout", 20))
        self.current = dict(item, id=self._seq, deck=deck, player=player, dealer=dealer, phase="playing",
                            deadline=self.clock() + timeout, left=int(timeout))
        self._log(f"○ Blackjack de @{item['user']}: {self._cards(player)} ({hand_value(player)})", True)
        if hand_value(player) == 21:
            self._finish_bj(self.current, "push" if hand_value(dealer) == 21 else "blackjack")
        else:
            self._emit_state()

    def _bj_action(self, user, action):
        cur = self.current
        if not (cur and cur["game"] == "blackjack" and cur["phase"] == "playing"):
            return
        if user.lower() != cur["user"].lower():
            return
        if action == "stand":
            self._bj_stand(cur)
            return
        cur["player"].append(cur["deck"].pop())
        value = hand_value(cur["player"])
        cur["deadline"] = self.clock() + float(self.settings.get("blackjack_timeout", 20))
        if value > 21:
            self._finish_bj(cur, "bust")
        elif value == 21:
            self._bj_stand(cur)
        else:
            self._emit_state()

    def _bj_stand(self, cur):
        # La banca da vuelta su carta y pide de a una (se ve en el overlay) hasta llegar a 17
        cur.update(phase="dealer", next_step=self.clock() + DEALER_STEP_SECONDS)
        self._emit_state()

    def _dealer_step(self, cur):
        if hand_value(cur["dealer"]) < 17:
            cur["dealer"].append(cur["deck"].pop())
            cur["next_step"] = self.clock() + DEALER_STEP_SECONDS
            self._emit_state()
            return
        p, d = hand_value(cur["player"]), hand_value(cur["dealer"])
        self._finish_bj(cur, "win" if d > 21 or p > d else ("push" if p == d else "lose"))

    def _finish_bj(self, cur, result):
        cur.update(phase="done", result=result, until=self.clock() + BJ_RESULT_SECONDS)
        if result in ("win", "blackjack"):
            self._win(cur["user"])
        self._log(f"○ Blackjack de @{cur['user']}: {self._cards(cur['player'])} ({hand_value(cur['player'])}) "
                  f"contra {self._cards(cur['dealer'])} ({hand_value(cur['dealer'])}) — {RESULT_NAMES[result]}",
                  result in ("win", "blackjack"))
        self._emit_state()

    @staticmethod
    def _cards(cards):
        return " ".join(r + s for r, s in cards)

    # ------------------------------------------------------------------
    # Estado para el overlay
    # ------------------------------------------------------------------
    def state(self) -> dict:
        cfg = self.settings
        base = {"position": cfg.get("position", "bottom-right"), "style": cfg.get("style", "lacquer"),
                "queue": len(self.queue)}
        cur = self.current
        if not cur:
            return dict(base, game=None)
        out = dict(base, game=cur["game"], id=cur["id"], user=cur["user"], phase=cur.get("phase"))
        if cur["game"] == "slots":
            out.update(symbols=cur["symbols"], reels=cur["reels"], outcome=cur["outcome"])
        elif cur["game"] == "roulette":
            bets = list(cur["bets"].items())
            out.update(left=cur.get("left", 0), count=len(bets),
                       bets=[{"user": u, "bet": bet_label(b)} for u, b in bets[-5:]])
            if cur["phase"] == "spin":
                out.update(number=cur["number"], color=cur["color"], winners=cur["winners"][:8],
                           winners_total=len(cur["winners"]))
        elif cur["game"] == "blackjack":
            hidden = cur["phase"] == "playing"
            dealer = [list(c) for c in cur["dealer"]]
            if hidden:
                dealer[1] = ["?", ""]
            out.update(player=[list(c) for c in cur["player"]], dealer=dealer,
                       player_value=hand_value(cur["player"]),
                       dealer_value=hand_value(cur["dealer"][:1]) if hidden else hand_value(cur["dealer"]),
                       left=cur.get("left", 0), result=cur.get("result"),
                       result_text=RESULT_NAMES.get(cur.get("result"), ""),
                       hit_cmd=(self._commands("hit") or ["!pedir"])[0],
                       stand_cmd=(self._commands("stand") or ["!plantarse"])[0])
        return out

    def _emit_state(self):
        if self.current:
            self._arm()
        self.state_changed.emit(self.state())

    def describe_queue(self) -> list[str]:
        out = []
        for q in self.queue:
            text = f"{GAMES[q['game']]} — @{q['user']}"
            if q["game"] == "roulette" and len(q.get("bets", {})) > 1:
                text += f" (+{len(q['bets']) - 1} apuestas)"
            out.append(text)
        return out

    def describe_current(self) -> str:
        cur = self.current
        if not cur:
            return ""
        if cur["game"] == "roulette" and cur["phase"] == "betting":
            return f"Ruleta: apuestas abiertas ({cur.get('left', 0)} s, {len(cur['bets'])} apuestas)"
        if cur["game"] == "blackjack" and cur["phase"] == "playing":
            return f"Blackjack de @{cur['user']}: juega ({hand_value(cur['player'])})"
        return f"{GAMES[cur['game']]} de @{cur['user']}"

    def _emit_queue(self):
        self.queue_changed.emit(self.describe_queue())

    def _log(self, msg, ok=True):
        self.log.emit(f"[{datetime.now():%H:%M:%S}] {msg}", ok)
