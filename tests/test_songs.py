"""Pedidos de canciones: búsqueda por nombre y la cola del canal de música (sin red)."""
import copy
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication

from hub_settings import DEFAULTS
from videoshare import VideoShareManager, parse_clock, parse_youtube_search, pick_result

app = QCoreApplication.instance() or QCoreApplication([])


class FakeSio:
    connected = True

    def __init__(self):
        self.sent = []

    def emit(self, event, data=None):
        self.sent.append((event, data))


def search_page(*videos):
    items = [{"videoRenderer": {"videoId": vid, "title": {"runs": [{"text": title}]},
                                **({"lengthText": {"simpleText": length}} if length else {})}}
             for vid, title, length in videos]
    data = {"contents": {"twoColumnSearchResultsRenderer": {"primaryContents": {"sectionListRenderer": {
        "contents": [{"itemSectionRenderer": {"contents": [{"adSlotRenderer": {}}] + items}}]}}}}}
    return "<script>var ytInitialData = " + json.dumps(data) + ";</script>"


def manager(**changes):
    cfg = copy.deepcopy(DEFAULTS["songs"])
    cfg.update(enabled=True, **changes)
    m = VideoShareManager(cfg, FakeSio(), channel="music")
    m.logs = []
    m.log.connect(m.logs.append)
    return m


def test_parse_clock():
    assert [parse_clock(t) for t in ("3:45", "1:02:03", "59", "", None, "EN VIVO")] == [225, 3723, 59, 0, 0, 0]


def test_search_results_keep_order_and_mark_lives():
    html = search_page(("aaaaaaaaaaa", "En vivo", ""), ("bbbbbbbbbbb", "Tema (Video Oficial)", "3:45"),
                       ("corto", "Roto", "1:00"))
    assert parse_youtube_search(html) == [{"id": "aaaaaaaaaaa", "title": "En vivo", "duration": 0},
                                          {"id": "bbbbbbbbbbb", "title": "Tema (Video Oficial)", "duration": 225}]
    assert parse_youtube_search("<html>sin datos</html>") == []


def test_pick_result_skips_lives_and_long_versions():
    results = [{"id": "a", "title": "", "duration": 0}, {"id": "b", "title": "", "duration": 3600},
               {"id": "c", "title": "", "duration": 200}]
    assert pick_result(results, 480)["id"] == "c"
    assert pick_result(results)["id"] == "b"
    assert pick_result(results[:1]) is None


def test_request_by_name_searches_and_by_link_does_not():
    m = manager()
    searched, requested = [], []
    m._search = lambda query, user, privileged: searched.append(query)
    m._request = lambda vtype, vid, user, privileged, url: requested.append(vid)
    m.handle_chat({"platform": "kick", "username": "pepe", "message": "!sr duki givenchy", "badges": []})
    assert searched == ["duki givenchy"] and requested == []
    m.handle_chat({"platform": "kick", "username": "ana", "message": "!sr https://youtu.be/bbbbbbbbbbb", "badges": []})
    assert searched == ["duki givenchy"] and requested == ["bbbbbbbbbbb"]


def test_without_search_a_name_is_not_a_request():
    m = manager(search=False)
    m._search = lambda *a: (_ for _ in ()).throw(AssertionError("no tenía que buscar"))
    m.handle_chat({"platform": "kick", "username": "pepe", "message": "!sr duki givenchy", "badges": []})
    assert any("Link no reconocido" in line for line in m.logs)


def test_search_result_respects_max_length():
    m = manager(max_length=8)
    requested = []
    m._request = lambda vtype, vid, user, privileged, url: requested.append(vid)
    results = parse_youtube_search(search_page(("aaaaaaaaaaa", "Una hora", "1:00:00"), ("bbbbbbbbbbb", "Tema", "3:45")))
    m._on_search("tema", results, "pepe", False)
    assert requested == ["bbbbbbbbbbb"]
    m._on_search("nada", [], "pepe", False)
    assert any("No se encontró nada" in line for line in m.logs)


def test_music_channel_marks_its_events_and_ignores_the_video_ones():
    m = manager(gap=0)
    video = {"type": "youtube", "id": "bbbbbbbbbbb", "user": "pepe", "url": "", "privileged": False, "start": 0,
             "title": "Tema", "author": "", "duration": 200}
    m._on_meta(dict(video), {"title": "Tema", "duration": 200, "category": "Music"})
    event, payload = m.sio.sent[-1]
    assert event == "videoshare_play" and payload["channel"] == "music" and payload["limit"] == 0
    m.on_video_ended({"playId": payload["playId"], "channel": "video"})        # terminó un video, no la canción
    assert m.current is not None
    m.on_video_ended({"playId": payload["playId"], "channel": "music"})
    assert m.current is None
    m.toggle_pause()        # sin nada sonando no manda nada
    m._on_meta(dict(video, id="ccccccccccc"), {"title": "Otro", "duration": 100, "category": "Music"})
    m.toggle_pause()
    assert m.sio.sent[-1] == ("videoshare_pause", {"channel": "music"})


def test_only_music_rejects_other_videos():
    m = manager(only_music=True)
    video = {"type": "youtube", "id": "bbbbbbbbbbb", "user": "pepe", "url": "", "privileged": False, "start": 0,
             "title": "Gameplay", "author": "", "duration": 200}
    m._on_meta(dict(video), {"title": "Gameplay", "duration": 200, "category": "Gaming"})
    assert m.current is None and not m.queue and any("no es música" in line for line in m.logs)
