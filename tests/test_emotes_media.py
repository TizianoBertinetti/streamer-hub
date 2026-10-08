"""Tests de Emotes (emotes.py) y Ahora suena (media.py)."""
import copy
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication, QObject, Signal  # noqa: E402

from emotes import EmoteLibrary, EmoteTracker, find_emotes, parse_7tv_link  # noqa: E402
from hub_settings import DEFAULTS  # noqa: E402
from media import NowPlaying, app_kind, app_name, pick_session  # noqa: E402

app = QCoreApplication.instance() or QCoreApplication(sys.argv)

SET_ID = "01M3APXMJ6CTP8PF1A21RH1JW5"


# ---------------------------------------------------------------- Emotes

def test_parse_7tv_link():
    assert parse_7tv_link(f"https://7tv.app/emote-sets/{SET_ID}") == ("set", SET_ID)
    assert parse_7tv_link(f"7tv.app/users/{SET_ID}?x=1") == ("user", SET_ID)
    assert parse_7tv_link(f"https://old.7tv.app/emotes/{SET_ID}") == ("emote", SET_ID)
    assert parse_7tv_link(SET_ID) == ("set", SET_ID)
    assert parse_7tv_link("https://youtube.com/watch?v=x") is None
    assert parse_7tv_link("") is None


def test_find_emotes_mixes_7tv_kick_and_native():
    lib = {"KEKW": {"url": "https://cdn.7tv.app/emote/a/2x.webp"}}
    native = {"Kappa": "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0"}
    found = find_emotes("KEKW jaja [emote:123:peepoHey] Kappa kekw", lib, native)
    assert [n for n, _ in found] == ["peepoHey", "KEKW", "Kappa"]
    assert find_emotes("[emote:1:x] Kappa", lib, native, use_native=False) == []


def make_tracker(tmp_path, clock, **over):
    cfg = copy.deepcopy(DEFAULTS["emotes"])
    cfg.update(over)
    lib = EmoteLibrary(cfg, cache_path=str(tmp_path / "cache.json"))
    lib.emotes = {"KEKW": {"url": "https://cdn.7tv.app/emote/a/2x.webp"},
                  "LUL": {"url": "https://cdn.7tv.app/emote/b/2x.webp"}}
    tracker = EmoteTracker(cfg, lib, clock=lambda: clock[0])
    combos, rains = [], []
    tracker.combo.connect(combos.append)
    tracker.rain.connect(rains.append)
    return tracker, combos, rains


def chat(tracker, user, msg, platform="kick"):
    tracker.handle_chat({"platform": platform, "username": user, "message": msg})


def test_combo_counts_distinct_users_and_ends(tmp_path):
    clock = [0.0]
    tracker, combos, _ = make_tracker(tmp_path, clock, rain_enabled=False)
    chat(tracker, "ana", "KEKW")
    chat(tracker, "ana", "KEKW KEKW")       # el mismo usuario no suma
    chat(tracker, "beto", "jaja KEKW")
    assert combos == []
    chat(tracker, "caro", "KEKW")
    assert combos[-1]["phase"] == "update" and combos[-1]["count"] == 3
    clock[0] = 20
    tracker.tick()
    assert combos[-1]["phase"] == "end" and combos[-1]["count"] == 3


def test_rain_needs_distinct_users_and_respects_cooldown(tmp_path):
    clock = [0.0]
    tracker, _, rains = make_tracker(tmp_path, clock, combo_enabled=False, rain_threshold=3, rain_window=10,
                                     rain_cooldown=30)
    for _ in range(5):
        chat(tracker, "spammer", "LUL")
    assert rains == []
    chat(tracker, "a", "LUL")
    chat(tracker, "b", "LUL")
    assert len(rains) == 1 and rains[0]["name"] == "LUL"
    clock[0] = 10
    for u in ("c", "d", "e"):
        chat(tracker, u, "LUL")
    assert len(rains) == 1                  # cooldown de 30 s
    clock[0] = 40
    for u in ("f", "g", "h"):
        chat(tracker, u, "LUL")
    assert len(rains) == 2


def test_blocked_and_disabled_platform(tmp_path):
    clock = [0.0]
    tracker, combos, _ = make_tracker(tmp_path, clock, blocked=["kekw"], combo_min=2)
    for u in ("a", "b", "c"):
        chat(tracker, u, "KEKW")
    assert combos == []
    tracker.settings["platforms"]["twitch"] = False
    for u in ("a", "b", "c"):
        chat(tracker, u, "LUL", platform="twitch")
    assert combos == []


def test_library_add_source_validates(tmp_path):
    cfg = copy.deepcopy(DEFAULTS["emotes"])
    lib = EmoteLibrary(cfg, cache_path=str(tmp_path / "cache.json"))
    lib.refresh = lambda: None
    assert lib.add_source("hola") != ""
    assert lib.add_source(f"https://7tv.app/emote-sets/{SET_ID}") == ""
    assert lib.add_source(f"https://7tv.app/emote-sets/{SET_ID}") == "Ese link ya está cargado."
    assert lib.add_source("https://7tv.app/users/01M1J6RNT1HC4SHK4RGVXCJSD3") == ""
    assert cfg["sources"][-1]["kind"] == "user"


def test_library_merges_sources_in_order(tmp_path):
    cfg = copy.deepcopy(DEFAULTS["emotes"])
    cfg["sources"] = [{"kind": "set", "id": SET_ID, "label": "", "enabled": True},
                      {"kind": "emote", "id": "X" * 26, "label": "", "enabled": True}]
    lib = EmoteLibrary(cfg, cache_path=str(tmp_path / "cache.json"))
    gen = lib._generation
    lib._pending = 2
    lib._on_set(gen, f"set:{SET_ID}", cfg["sources"][0], {
        "name": "Set", "emotes": [{"id": "1", "name": "KEKW", "data": {"host": {"url": "//cdn.7tv.app/emote/1"}}}]})
    lib._on_emote(gen, "emote:" + "X" * 26, cfg["sources"][1],
                  {"id": "2", "name": "KEKW", "host": {"url": "//cdn.7tv.app/emote/2"}})
    assert lib.emotes["KEKW"]["url"] == "https://cdn.7tv.app/emote/2/2x.webp"   # gana la última
    assert cfg["sources"][0]["label"] == "Set"
    assert os.path.exists(tmp_path / "cache.json")


# ---------------------------------------------------------------- Ahora suena

SPOTIFY = {"app": "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "title": "Ghost Town", "artist": "Kanye West",
           "status": "Playing", "position": 60, "duration": 271, "current": False, "key": "sp|Ghost Town"}
KICK_TAB = {"app": "Chrome", "title": "Canal Stream - Watch Live on Kick", "artist": "", "status": "Playing",
            "position": 1800, "duration": 0, "current": True, "key": "chrome|kick"}
YT_TAB = {"app": "Chrome", "title": "Video", "artist": "Canal", "status": "Playing", "position": 5,
          "duration": 200, "current": True, "key": "chrome|yt"}


def test_app_names_and_kinds():
    assert app_kind(SPOTIFY["app"]) == "spotify" and app_name(SPOTIFY["app"]) == "Spotify"
    assert app_kind("MSEdge") == "browser" and app_name("MSEdge") == "Edge"
    assert app_kind("vlc.exe") == "other"


def test_pick_session_rules():
    cfg = copy.deepcopy(DEFAULTS["nowplaying"])
    assert pick_session([KICK_TAB, SPOTIFY], cfg) is SPOTIFY          # el directo no tiene artista
    assert pick_session([SPOTIFY, YT_TAB], cfg) is YT_TAB             # la actual de Windows primero
    cfg["sources"]["browser"] = False
    assert pick_session([SPOTIFY, YT_TAB], cfg) is SPOTIFY
    assert pick_session([dict(SPOTIFY, status="Paused")], cfg) is None


class FakeWatcher(QObject):
    sessions_changed = Signal(list)
    log = Signal(str, bool)

    def __init__(self):
        super().__init__()
        self.sessions, self.thumbs, self.clock_offset = [], {}, 0.0

    def start(self):
        pass

    def stop(self):
        pass


def test_nowplaying_modes_and_command():
    cfg = copy.deepcopy(DEFAULTS["nowplaying"])
    watcher = FakeWatcher()
    sent = []
    np = NowPlaying(cfg, watcher, lambda ev, d: sent.append(d))
    watcher.sessions = [SPOTIFY]
    watcher.sessions_changed.emit(watcher.sessions)
    assert sent[-1]["visible"] and sent[-1]["track"]["title"] == "Ghost Town"   # modo "al cambiar"
    np.hide()
    assert not sent[-1]["visible"]
    np.handle_chat({"message": "!cancion", "username": "ana", "badges": []})
    assert sent[-1]["visible"]
    np.hide()
    np.handle_chat({"message": "!cancion", "username": "beto", "badges": []})   # cooldown
    assert not sent[-1]["visible"]
    cfg["mode"] = "always"
    np.resend()                              # como hace la pantalla al cambiar de modo
    assert sent[-1]["visible"]
    np.hide()                                # en modo fijo no se oculta
    assert sent[-1]["visible"]


def test_nowplaying_prefers_videoshare():
    cfg = copy.deepcopy(DEFAULTS["nowplaying"])
    watcher = FakeWatcher()
    watcher.sessions = [SPOTIFY]

    class FakeVS(QObject):
        now_playing = Signal(str)
        current = {"id": "dQw4w9WgXcQ", "type": "youtube", "user": "ana", "playId": 1, "title": "Rick"}
        paused = False

    vs = FakeVS()
    np = NowPlaying(cfg, watcher, lambda ev, d: None, videoshare=vs)
    track = np.current_track()
    assert track["app"] == "VideoShare" and "ana" in track["artist"]
    assert track["thumb"].startswith("https://i.ytimg.com/")
