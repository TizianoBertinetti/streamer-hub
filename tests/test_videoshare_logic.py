import copy
import json
import os
import unittest
from unittest.mock import MagicMock

os.environ["QT_QPA_PLATFORM"] = "offscreen"

from PySide6.QtCore import QCoreApplication
app = QCoreApplication.instance() or QCoreApplication([])

from hub_settings import DEFAULTS
from videoshare import (VideoShareManager, classify, format_duration, parse_start,
                        parse_youtube_page, play_limit)

MOD = [{"type": "moderator"}]


def yt_page(**over):
    data = {
        "videoDetails": {"title": "Tema", "author": "Banda", "lengthSeconds": "213",
                         "isLiveContent": False},
        "microformat": {"playerMicroformatRenderer": {"category": "Music", "isShortsEligible": False}},
        "playabilityStatus": {"status": "OK", "playableInEmbed": True},
    }
    for key, value in over.items():
        section, field = key.split("__")
        target = data[section]
        if section == "microformat":
            target = target["playerMicroformatRenderer"]
        target[field] = value
    return "<script>var ytInitialPlayerResponse = " + json.dumps(data) + ";var meta = {};</script>"


class TestHelpers(unittest.TestCase):
    def test_parse_start(self):
        self.assertEqual(parse_start("https://youtu.be/dQw4w9WgXcQ?t=90"), 90)
        self.assertEqual(parse_start("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m30s"), 90)
        self.assertEqual(parse_start("youtube.com/watch?v=dQw4w9WgXcQ&start=5"), 5)
        self.assertEqual(parse_start("https://youtu.be/dQw4w9WgXcQ?t=1h2m3s"), 3723)
        self.assertEqual(parse_start("https://youtu.be/dQw4w9WgXcQ"), 0)
        self.assertEqual(parse_start("https://youtu.be/dQw4w9WgXcQ?t=basura"), 0)

    def test_parse_youtube_page(self):
        meta = parse_youtube_page(yt_page())
        self.assertEqual((meta["title"], meta["duration"], meta["category"]), ("Tema", 213, "Music"))
        self.assertTrue(meta["embeddable"] and meta["playable"])
        self.assertFalse(meta["live"])
        self.assertIsNone(parse_youtube_page("<html>nada</html>"))
        blocked = parse_youtube_page(yt_page(playabilityStatus__playableInEmbed=False))
        self.assertFalse(blocked["embeddable"])

    def test_classify(self):
        self.assertEqual(classify({"type": "tiktok"}), "short")
        self.assertEqual(classify({"type": "youtube", "short": True, "category": "Music"}), "short")
        self.assertEqual(classify({"type": "youtube", "url": "youtube.com/shorts/abc"}), "short")
        self.assertEqual(classify({"type": "youtube", "category": "Music"}), "music")
        self.assertEqual(classify({"type": "youtube", "author": "Soda Stereo - Topic"}), "music")
        self.assertEqual(classify({"type": "youtube", "category": "Gaming"}), "video")

    def test_play_limit(self):
        cfg = {"limits": {"video": {"mode": "limit", "seconds": 60}, "music": {"mode": "full", "seconds": 30}}}
        self.assertEqual(play_limit(cfg, {"kind": "video", "duration": 600}), 60)
        self.assertEqual(play_limit(cfg, {"kind": "video", "duration": 50}), 0)   # dura menos que el corte
        self.assertEqual(play_limit(cfg, {"kind": "video", "duration": None}), 60)
        self.assertEqual(play_limit(cfg, {"kind": "video", "duration": 100, "start": 70}), 0)
        self.assertEqual(play_limit(cfg, {"kind": "music", "duration": 300}), 0)

    def test_format_duration(self):
        self.assertEqual(format_duration(213), "3:33")
        self.assertEqual(format_duration(3723), "1:02:03")
        self.assertEqual(format_duration(None), "?")


class TestManager(unittest.TestCase):
    def setUp(self):
        self.settings = copy.deepcopy(DEFAULTS["videoshare"])
        self.settings["gap"] = 0
        self.sio = MagicMock()
        self.sio.connected = True
        self.vs = VideoShareManager(self.settings, self.sio)
        self.logs = []
        self.vs.log.connect(self.logs.append)
        self.meta = {}   # id -> meta que "devuelve" YouTube
        self.vs._fetch_meta = lambda video: self.vs._on_meta(video, self.meta.get(video["id"]))

    def chat(self, msg, user="ana", badges=None, platform="kick"):
        self.vs.handle_chat({"message": msg, "username": user, "platform": platform, "badges": badges or []})

    def emitted(self, event):
        return [c.args[1:] for c in self.sio.emit.call_args_list if c.args and c.args[0] == event]

    def test_payload_carries_music_mix(self):
        video = {"type": "youtube", "id": "aaaaaaaaaaa", "user": "ana", "playId": 1}
        self.assertEqual(self.vs._payload(video)["overlap"], True)       # sin sección de canciones: sus propios valores
        songs = {"overlap": False, "duck": 20}
        self.vs.mix_settings = songs
        payload = self.vs._payload(video)
        self.assertEqual((payload["overlap"], payload["duck"]), (False, 20))
        songs["overlap"] = True                                           # se lee en cada pedido, no al armar
        self.assertEqual(self.vs._payload(video)["overlap"], True)

    def test_play_with_limit_and_start(self):
        self.meta["aaaaaaaaaaa"] = parse_youtube_page(yt_page(
            videoDetails__lengthSeconds="900", microformat__category="Gaming"))
        self.chat("!play https://youtu.be/aaaaaaaaaaa?t=30")
        payload = self.emitted("videoshare_play")[0][0]
        self.assertEqual(payload["limit"], 120)
        self.assertEqual(payload["start"], 30)
        self.assertEqual(payload["title"], "Tema")

    def test_music_plays_full_and_short_too(self):
        self.meta["bbbbbbbbbbb"] = parse_youtube_page(yt_page())
        self.chat("!play https://youtu.be/bbbbbbbbbbb")
        self.assertEqual(self.emitted("videoshare_play")[0][0]["limit"], 0)
        self.settings["limits"]["short"] = {"mode": "limit", "seconds": 20}
        self.chat("!play https://www.tiktok.com/@x/video/123", user="beto")
        self.vs.play_next()
        self.assertEqual(self.emitted("videoshare_play")[1][0]["limit"], 20)

    def test_rejections(self):
        self.meta["ccccccccccc"] = parse_youtube_page(yt_page(videoDetails__lengthSeconds="3600"))
        self.chat("!play https://youtu.be/ccccccccccc")   # música entera de 1 h > 15 min
        self.meta["ddddddddddd"] = parse_youtube_page(yt_page(videoDetails__isLive=True))
        self.chat("!play https://youtu.be/ddddddddddd", user="b")
        self.meta["eeeeeeeeeee"] = parse_youtube_page(yt_page(playabilityStatus__playableInEmbed=False))
        self.chat("!play https://youtu.be/eeeeeeeeeee", user="c")
        self.settings["blocked_words"] = ["banda"]
        self.meta["fffffffffff"] = parse_youtube_page(yt_page(videoDetails__lengthSeconds="100"))
        self.chat("!play https://youtu.be/fffffffffff", user="d")
        self.settings["blocked_words"] = []
        self.settings["allowed_kinds"]["short"] = False
        self.chat("!play https://www.tiktok.com/@x/video/1", user="e")
        self.assertEqual(self.emitted("videoshare_play"), [])
        rejected = [l for l in self.logs if "Rechazado" in l]
        self.assertEqual(len(rejected), 5, rejected)

    def test_unknown_meta_still_plays(self):
        self.chat("!play https://youtu.be/ggggggggggg")
        self.assertEqual(len(self.emitted("videoshare_play")), 1)
        self.assertEqual(self.vs.current["kind"], "video")

    def test_permission_cooldown_and_blocked(self):
        self.settings["permission"] = "mods"
        self.chat("!play https://youtu.be/hhhhhhhhhhh")
        self.assertEqual(self.emitted("videoshare_play"), [])
        self.settings["permission"] = "all"
        self.settings["user_cooldown"] = 60
        self.settings["autoplay"] = False
        self.chat("!play https://youtu.be/hhhhhhhhhhh")
        self.chat("!play https://youtu.be/iiiiiiiiiii")
        self.assertEqual(len(self.vs.queue), 1)
        self.chat("!play https://youtu.be/iiiiiiiiiii", badges=MOD)   # los mods no tienen cooldown
        self.assertEqual(len(self.vs.queue), 2)
        self.settings["blocked_users"] = ["Troll"]
        self.chat("!play https://youtu.be/jjjjjjjjjjj", user="troll")
        self.assertEqual(len(self.vs.queue), 2)

    def test_skip_votes(self):
        self.settings["autoplay"] = False
        for vid, user in (("kkkkkkkkkkk", "ana"), ("lllllllllll", "beto")):
            self.chat(f"!play https://youtu.be/{vid}", user=user)
        self.vs.play_next()
        self.assertEqual(self.vs.current["id"], "kkkkkkkkkkk")
        self.chat("!skip", user="x")
        self.chat("!skip", user="x")     # el mismo usuario no vota dos veces
        self.chat("!skip", user="y")
        self.assertEqual(self.vs.current["id"], "kkkkkkkkkkk")
        self.chat("!skip", user="z")
        self.assertEqual(self.vs.current["id"], "lllllllllll")
        self.chat("!skip", user="beto")  # el que lo pidió
        self.assertIsNone(self.vs.current)

    def test_ended_with_gap_and_pause(self):
        self.settings["autoplay"] = False
        self.chat("!play https://youtu.be/mmmmmmmmmmm")
        self.chat("!play https://youtu.be/nnnnnnnnnnn", user="b")
        self.settings["autoplay"] = True
        self.settings["gap"] = 3
        self.vs.play_next()
        self.vs.toggle_pause()
        self.assertTrue(self.vs.paused)
        self.assertEqual(len(self.emitted("videoshare_pause")), 1)
        self.vs.on_video_ended({"playId": 999})                  # de otro video: se ignora
        self.assertIsNotNone(self.vs.current)
        self.vs.on_video_ended({"playId": self.vs.current["playId"], "reason": "limit"})
        self.assertIsNone(self.vs.current)
        self.assertFalse(self.vs.paused)
        self.assertTrue(self.vs._next_timer.isActive())
        self.vs._next_timer.timeout.emit()
        self.assertEqual(self.vs.current["id"], "nnnnnnnnnnn")

    def test_move_and_clear(self):
        self.settings["autoplay"] = False
        for i, vid in enumerate(("ooooooooooo", "ppppppppppp", "qqqqqqqqqqq")):
            self.chat(f"!play https://youtu.be/{vid}", user=f"u{i}")
        self.assertEqual(self.vs.move(2, -1), 1)
        self.assertEqual([v["id"][0] for v in self.vs.queue], ["o", "q", "p"])
        self.vs.clear()
        self.assertEqual(self.vs.queue, [])


if __name__ == "__main__":
    unittest.main()
