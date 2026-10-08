"""Emotes: biblioteca de 7TV y efectos en pantalla (combos y lluvia de emotes).

- EmoteLibrary: emotes de 7TV cargados desde links (set, usuario o emote suelto). Guarda el
  resultado en emotes_cache.json; el servidor lo sirve en /api/emotes y el MultiChat lo usa
  para dibujar los emotes en el chat. Cuando cambia, la app avisa con "emotes_updated".
- EmoteTracker: cuenta los emotes del chat (7TV + los propios de Kick, Twitch y YouTube) y
  dispara los efectos del overlay de Emotes:
    * combo: el mismo emote usado por varios usuarios seguidos ("×12"), se corta tras
      unos segundos sin que nadie lo use.
    * lluvia: si un emote lo usan muchos usuarios distintos en pocos segundos, llueve en pantalla.
"""
from __future__ import annotations

import json
import os
import random
import re
import time
from collections import deque
from datetime import datetime

from PySide6.QtCore import QObject, QTimer, QUrl, Signal
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest

API = "https://7tv.io/v3"
CACHE_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "emotes_cache.json")
LINK_RE = re.compile(r"7tv\.app/(emote-sets|users|emotes)/([A-Za-z0-9]{20,32})", re.I)
RAW_ID_RE = re.compile(r"^(?:[0-9A-HJKMNP-TV-Z]{26}|[0-9a-f]{24})$", re.I)
KICK_EMOTE_RE = re.compile(r"\[emote:(\d+):([^\]\s]+)\]")
KINDS = {"emote-sets": "set", "users": "user", "emotes": "emote"}
KIND_NAMES = {"set": "Set", "user": "Usuario", "emote": "Emote", "global": "Globales"}


def parse_7tv_link(text: str):
    """("set" | "user" | "emote", id) desde un link de 7TV o un ID suelto (se toma como set)."""
    text = (text or "").strip()
    match = LINK_RE.search(text)
    if match:
        return KINDS[match.group(1).lower()], match.group(2)
    if RAW_ID_RE.match(text):
        return "set", text
    return None


def emote_url(emote_id: str, host: str = "") -> str:
    base = ("https:" + host) if host.startswith("//") else (host or f"https://cdn.7tv.app/emote/{emote_id}")
    return f"{base}/2x.webp"


def find_emotes(message: str, library: dict, native: dict | None = None, use_native: bool = True):
    """Lista de (nombre, url) en el orden en que aparecen en el mensaje."""
    found = []
    text = message or ""
    if use_native:
        for emote_id, name in KICK_EMOTE_RE.findall(text):
            found.append((name, f"https://files.kick.com/emotes/{emote_id}/fullsize"))
    text = KICK_EMOTE_RE.sub(" ", text)
    native = native or {}
    for word in text.split():
        if word in library:
            found.append((word, library[word]["url"]))
        elif use_native and word in native:
            found.append((word, native[word]))
    return found


class EmoteLibrary(QObject):
    """Emotes de 7TV de las fuentes configuradas (settings["emotes"]["sources"])."""

    changed = Signal()          # cambió el mapa de emotes
    busy_changed = Signal(bool)
    log = Signal(str, bool)

    def __init__(self, settings: dict, parent=None, cache_path: str = CACHE_PATH):
        super().__init__(parent)
        self.settings = settings
        self.cache_path = cache_path
        self.emotes: dict[str, dict] = {}
        self.status: dict[str, dict] = {}     # clave de fuente -> {"count", "error"}
        self.net = QNetworkAccessManager(self)
        self._pending = 0
        self._results: dict[str, list] = {}
        self._generation = 0
        self.load_cache()

    # --- Fuentes ---
    @staticmethod
    def source_key(src: dict) -> str:
        return f"{src.get('kind')}:{src.get('id')}"

    def add_source(self, link: str) -> str:
        """Agrega un link de 7TV. Devuelve un error para mostrar, o "" si se agregó."""
        parsed = parse_7tv_link(link)
        if not parsed:
            return "No es un link de 7TV (de un set, un usuario o un emote)."
        kind, sid = parsed
        sources = self.settings.setdefault("sources", [])
        if any(s.get("kind") == kind and s.get("id") == sid for s in sources):
            return "Ese link ya está cargado."
        sources.append({"kind": kind, "id": sid, "label": "", "enabled": True})
        self.refresh()
        return ""

    def remove_source(self, index: int):
        sources = self.settings.get("sources", [])
        if 0 <= index < len(sources):
            sources.pop(index)
            self.refresh()

    def set_source_enabled(self, index: int, enabled: bool):
        sources = self.settings.get("sources", [])
        if 0 <= index < len(sources):
            sources[index]["enabled"] = bool(enabled)
            self.refresh()

    # --- Carga ---
    def load_cache(self):
        try:
            with open(self.cache_path, encoding="utf-8") as fh:
                data = json.load(fh)
            self.emotes = data.get("emotes", {})
            self.status = data.get("status", {})
        except (OSError, ValueError):
            self.emotes, self.status = {}, {}

    def _save_cache(self):
        data = {"updated": datetime.now().isoformat(timespec="seconds"), "emotes": self.emotes,
                "status": self.status}
        tmp = self.cache_path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as fh:
            json.dump(data, fh, ensure_ascii=False)
        os.replace(tmp, self.cache_path)

    @property
    def busy(self) -> bool:
        return self._pending > 0

    def refresh(self):
        """Vuelve a pedir todas las fuentes activas a 7TV."""
        self._generation += 1
        gen = self._generation
        self._results = {}
        self._pending = 0
        jobs = []
        if self.settings.get("include_global", False):
            jobs.append({"kind": "global", "id": "global", "enabled": True})
        jobs += [s for s in self.settings.get("sources", []) if s.get("enabled", True)]
        if not jobs:
            self._finish(gen)
            return
        self.busy_changed.emit(True)
        for src in jobs:
            self._pending += 1
            key = self.source_key(src)
            if src["kind"] in ("set", "global"):
                self._fetch(f"{API}/emote-sets/{src['id']}", lambda d, k=key, s=src: self._on_set(gen, k, s, d))
            elif src["kind"] == "user":
                self._fetch(f"{API}/users/{src['id']}", lambda d, k=key, s=src: self._on_user(gen, k, s, d))
            elif src["kind"] == "emote":
                self._fetch(f"{API}/emotes/{src['id']}", lambda d, k=key, s=src: self._on_emote(gen, k, s, d))

    def _fetch(self, url, callback):
        req = QNetworkRequest(QUrl(url))
        req.setHeader(QNetworkRequest.UserAgentHeader, "StreamerHub/1.0")
        req.setTransferTimeout(15000)
        reply = self.net.get(req)

        def done():
            data = None
            if reply.error() == reply.NetworkError.NoError:
                try:
                    data = json.loads(bytes(reply.readAll()).decode("utf-8"))
                except ValueError:
                    data = None
            elif reply.attribute(QNetworkRequest.HttpStatusCodeAttribute) == 404:
                data = {"__error": "No existe en 7TV"}
            reply.deleteLater()
            callback(data)

        reply.finished.connect(done)

    @staticmethod
    def _set_emotes(data) -> list:
        out = []
        for e in (data or {}).get("emotes") or []:
            info = e.get("data") or {}
            host = (info.get("host") or {}).get("url", "")
            out.append((e.get("name") or info.get("name"),
                        {"id": e.get("id"), "url": emote_url(e.get("id"), host),
                         "animated": bool(info.get("animated"))}))
        return [x for x in out if x[0]]

    def _error_of(self, data, what):
        if data is None:
            return f"No se pudo conectar con 7TV ({what})"
        return data.get("__error") or f"Respuesta inesperada de 7TV ({what})"

    def _on_set(self, gen, key, src, data):
        if gen != self._generation:
            return
        if data and "emotes" in data:
            self._store(key, src, data.get("name") or "Set", self._set_emotes(data))
        else:
            self._store(key, src, None, [], self._error_of(data, "set"))
        self._done(gen)

    def _on_user(self, gen, key, src, data):
        if gen != self._generation:
            return
        set_ids = []
        for conn in (data or {}).get("connections") or []:
            sid = conn.get("emote_set_id") or (conn.get("emote_set") or {}).get("id")
            if sid and sid not in set_ids:
                set_ids.append(sid)
        if not set_ids:
            error = "El usuario no tiene un set de emotes activo" if data and "id" in data \
                else self._error_of(data, "usuario")
            self._store(key, src, (data or {}).get("display_name"), [], error)
            self._done(gen)
            return
        label = data.get("display_name") or "Usuario"
        collected = []
        remaining = [len(set_ids)]

        def got(set_data):
            if gen != self._generation:
                return
            collected.extend(self._set_emotes(set_data))
            remaining[0] -= 1
            if remaining[0] == 0:
                self._store(key, src, label, collected)
                self._done(gen)

        for sid in set_ids:
            self._fetch(f"{API}/emote-sets/{sid}", got)

    def _on_emote(self, gen, key, src, data):
        if gen != self._generation:
            return
        if data and data.get("name"):
            host = (data.get("host") or {}).get("url", "")
            item = (data["name"], {"id": data.get("id"), "url": emote_url(data.get("id"), host),
                                   "animated": bool(data.get("animated"))})
            self._store(key, src, data["name"], [item])
        else:
            self._store(key, src, None, [], self._error_of(data, "emote"))
        self._done(gen)

    def _store(self, key, src, label, items, error=""):
        if label and src.get("kind") != "global":
            src["label"] = label
        self._results[key] = items
        self.status[key] = {"count": len(items), "error": error}
        if error:
            self.log.emit(f"× {KIND_NAMES.get(src['kind'], '')} {src.get('label') or src['id']}: {error}", False)

    def _done(self, gen):
        self._pending -= 1
        if self._pending <= 0:
            self._finish(gen)

    def _finish(self, gen):
        if gen != self._generation:
            return
        # Orden: globales primero; después las fuentes en el orden de la lista (las últimas pisan)
        emotes = {}
        keys = (["global:global"] if self.settings.get("include_global") else []) + \
            [self.source_key(s) for s in self.settings.get("sources", []) if s.get("enabled", True)]
        for key in keys:
            for name, info in self._results.get(key, []):
                emotes[name] = dict(info, source=key)
        failed = [k for k in keys if self.status.get(k, {}).get("error")]
        # Si fallaron todas (sin internet), se conserva lo que había en el caché
        if keys and len(failed) == len(keys) and self.emotes:
            self.log.emit("△ 7TV no respondió; se siguen usando los emotes guardados", False)
        else:
            self.emotes = emotes
            try:
                self._save_cache()
            except OSError as e:
                self.log.emit(f"× No se pudo guardar emotes_cache.json: {e}", False)
            self.log.emit(f"○ {len(emotes)} emotes de 7TV cargados", True)
        self._pending = 0
        self.busy_changed.emit(False)
        self.changed.emit()


class EmoteTracker(QObject):
    """Detecta combos y usos masivos de emotes en el chat y pide los efectos al overlay."""

    combo = Signal(dict)   # {"phase": "update"|"end", "name", "url", "count", "position"}
    rain = Signal(dict)    # {"name", "url", "amount", "style", "count"}
    log = Signal(str, bool)
    stats_changed = Signal()

    def __init__(self, settings: dict, library: EmoteLibrary, parent=None, clock=time.monotonic):
        super().__init__(parent)
        self.settings = settings
        self.library = library
        self.clock = clock
        self._combos: dict[str, dict] = {}
        self._uses: dict[str, deque] = {}
        self._rain_ready_at: dict[str, float] = {}
        self._last_rain = -1e9
        self.counts: dict[str, int] = {}     # usos en la sesión (para el ranking del panel)
        self.urls: dict[str, str] = {}
        self._timer = QTimer(self)
        self._timer.setInterval(500)
        self._timer.timeout.connect(self.tick)
        self._timer.start()

    @property
    def enabled(self) -> bool:
        return bool(self.settings.get("enabled", True))

    def handle_chat(self, data: dict):
        if not self.enabled or data.get("type") == "reward":
            return
        plat = data.get("platform", "")
        if not self.settings.get("platforms", {}).get(plat, True):
            return
        found = find_emotes(data.get("message", ""), self.library.emotes, data.get("nativeEmotes"),
                            self.settings.get("native", True))
        if not found:
            return
        blocked = {b.strip().lower() for b in self.settings.get("blocked", []) if b.strip()}
        user = f"{plat}:{(data.get('username') or '').lower()}"
        now = self.clock()
        seen = set()
        for name, url in found:
            if name in seen or name.lower() in blocked:
                continue
            seen.add(name)
            self.counts[name] = self.counts.get(name, 0) + 1
            self.urls[name] = url
            self._count_combo(name, url, user, now)
            self._count_rain(name, url, user, now)
        self.stats_changed.emit()

    # --- Combos ---
    def _count_combo(self, name, url, user, now):
        if not self.settings.get("combo_enabled", True):
            return
        timeout = float(self.settings.get("combo_timeout", 8))
        st = self._combos.get(name)
        if st and now - st["last"] > timeout:
            self._end_combo(name)
            st = None
        if st is None:
            st = self._combos[name] = {"count": 0, "users": set(), "last": now, "url": url}
        if self.settings.get("combo_one_per_user", True) and user in st["users"]:
            return
        st["users"].add(user)
        st["count"] += 1
        st["last"] = now
        if st["count"] >= int(self.settings.get("combo_min", 3)):
            self.combo.emit(self._combo_payload("update", name, st))

    def _combo_payload(self, phase, name, st):
        return {"phase": phase, "name": name, "url": st["url"], "count": st["count"],
                "position": self.settings.get("combo_position", "bottom-left")}

    def _end_combo(self, name):
        st = self._combos.pop(name, None)
        if st and st["count"] >= int(self.settings.get("combo_min", 3)):
            self.combo.emit(self._combo_payload("end", name, st))
            self.log.emit(f"○ Combo de {name} ×{st['count']}", True)

    def tick(self):
        timeout = float(self.settings.get("combo_timeout", 8))
        now = self.clock()
        for name in [n for n, st in self._combos.items() if now - st["last"] > timeout]:
            self._end_combo(name)

    # --- Lluvia ---
    def _count_rain(self, name, url, user, now):
        if not self.settings.get("rain_enabled", True):
            return
        window = float(self.settings.get("rain_window", 10))
        uses = self._uses.setdefault(name, deque())
        uses.append((now, user))
        while uses and now - uses[0][0] > window:
            uses.popleft()
        users = {u for _, u in uses}
        if len(users) < int(self.settings.get("rain_threshold", 6)):
            return
        if now < self._rain_ready_at.get(name, -1e9) or now - self._last_rain < 4:
            return
        self._rain_ready_at[name] = now + float(self.settings.get("rain_cooldown", 30))
        self._last_rain = now
        uses.clear()
        self.rain.emit(self._rain_payload(name, url, len(users)))
        self.log.emit(f"○ Lluvia de {name} ({len(users)} usuarios)", True)

    def _rain_payload(self, name, url, count):
        return {"name": name, "url": url, "count": count,
                "amount": int(self.settings.get("rain_amount", 30)),
                "style": self.settings.get("rain_style", "fall")}

    # --- Pruebas desde la app ---
    def _sample(self):
        if self.urls:
            name = max(self.counts, key=self.counts.get)
            return name, self.urls[name]
        if self.library.emotes:
            name = random.choice(list(self.library.emotes))
            return name, self.library.emotes[name]["url"]
        return None

    def test_combo(self):
        sample = self._sample()
        if not sample:
            return False
        name, url = sample
        count = random.randint(5, 15)
        self.combo.emit({"phase": "update", "name": name, "url": url, "count": count,
                         "position": self.settings.get("combo_position", "bottom-left")})
        QTimer.singleShot(2500, lambda: self.combo.emit({
            "phase": "end", "name": name, "url": url, "count": count,
            "position": self.settings.get("combo_position", "bottom-left")}))
        return True

    def test_rain(self):
        sample = self._sample()
        if not sample:
            return False
        self.rain.emit(self._rain_payload(sample[0], sample[1], 0))
        return True

    def top(self, n=10):
        return sorted(self.counts.items(), key=lambda kv: -kv[1])[:n]

    def reset_stats(self):
        self.counts.clear()
        self.stats_changed.emit()
