"""Tests del Clipper: detector de picos, momentos, HLS, buffer, recortes, subtítulos y biblioteca."""
import os
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from PySide6.QtCore import QCoreApplication  # noqa: E402

import clip_render as render  # noqa: E402
import clip_subs as subs  # noqa: E402
from clip_library import ClipLibrary  # noqa: E402
from clipper import ChatDetector, ClipperEngine, Moment, message_weight  # noqa: E402
from clipper_sources import (SegmentBuffer, clean_slug, parse_master, parse_media, parse_pdt,  # noqa: E402
                             pick_variant)

app = QCoreApplication.instance() or QCoreApplication(sys.argv)


def wait_for(cond, secs=5.0):
    end = time.time() + secs
    while time.time() < end and not cond():
        app.processEvents()
        time.sleep(0.01)
    return cond()


# --- Detector ---
def test_message_weight():
    assert message_weight("hola") == 1.0
    assert message_weight("JAJAJAJA") > 1.5 and message_weight("KEKW") > 1.5
    assert message_weight("CLIP IT") >= 3.0
    assert message_weight("!tts hola") == 0 and message_weight("") == 0


def feed(det, t0, seconds, per_second, text="hola"):
    for s in range(seconds):
        for i in range(per_second):
            det.add(text, t0 + s + i / (per_second + 1))
        det.tick(t0 + s + 1)
    return t0 + seconds


def test_detector_finds_spike_after_warmup_and_respects_cooldown():
    det = ChatDetector("normal", cooldown=40)
    t = feed(det, 1000, 60, 1)                       # chat tranquilo: 1 por segundo
    assert det.baseline and 4 < det.baseline < 8
    spikes = []
    for s in range(20):                              # explota: 6 risas por segundo
        for i in range(6):
            det.add("JAJAJAJA", t + s + i / 7)
        sp = det.tick(t + s + 1)
        if sp:
            spikes.append(sp)
    t += 20
    for s in range(30):                              # vuelve a la calma
        det.add("hola", t + s)
        sp = det.tick(t + s + 1)
        if sp:
            spikes.append(sp)
    assert len(spikes) == 1
    sp = spikes[0]
    assert sp.score > 2.5
    assert 1055 <= sp.start <= 1062, sp.start      # empezó a subir cuando arrancaron las risas
    # Durante el cooldown otro pico no cuenta
    t += 5                                           # todavía dentro del cooldown (40 s)
    got = []
    for s in range(8):
        for i in range(8):
            det.add("JAJAJA", t + s + i / 9)
        got.append(det.tick(t + s + 1))
    assert not any(got)


def test_detector_waits_warmup():
    det = ChatDetector("alta")
    hits = []
    for s in range(15):
        for i in range(10):
            det.add("JAJAJA", 50 + s + i / 11)
        hits.append(det.tick(50 + s + 1))
    assert not any(hits)


# --- Motor con una fuente de mentira ---
class FakeSource:
    def __init__(self, sid="kick:test", delay=5.0):
        self.id, self.name, self.live, self.delay = sid, "Test", True, delay
        self.until = None
        self.cuts = []

    def available_until(self):
        return self.until

    def cut(self, start, end, dest):
        self.cuts.append((start, end))
        with open(dest, "wb") as f:
            f.write(b"x")
        return True, ""


def make_engine(tmp, **over):
    cfg = {"duration": 40, "after": 10, "sensitivity": "normal", "cooldown": 45, "auto": True,
           "own": {"command": "!clip", "permission": "mods", "cooldown": 30, "alerts": True, "min_gift": 5,
                   "min_donation": 0, "raid": True, "delay": 5}}
    cfg.update(over)
    eng = ClipperEngine(cfg, ClipLibrary(tmp))
    return eng


def test_manual_moment_is_cut_when_video_arrives():
    with tempfile.TemporaryDirectory() as tmp:
        eng = make_engine(tmp)
        src = FakeSource()
        eng.add_source(src)
        eng.add_chat(src.id, "ana", "qué pasó", t=2000)
        m = eng.mark(src.id, "manual", t=2000)
        # Lo vio alguien mirando el stream: se corre por el retraso de la fuente
        assert abs(m.t - (2000 - 5 - 1)) < 0.01 and abs(m.end - m.start - 40) < 0.01
        src.until = m.end - 1
        eng.tick(2005)
        assert not src.cuts and eng.pending
        src.until = m.end + 1
        ready = []
        eng.clip_ready.connect(ready.append)
        eng.tick(2020)
        assert wait_for(lambda: ready)
        assert src.cuts == [(m.start, m.end)]
        clip = ready[0]
        assert clip["reasons"] == ["manual"] and os.path.exists(eng.library.file(clip))
        assert clip["chat"] and clip["chat"][0]["user"] == "ana"
        eng.shutdown()


def test_overlapping_moments_merge():
    with tempfile.TemporaryDirectory() as tmp:
        eng = make_engine(tmp)
        src = FakeSource()
        eng.add_source(src)
        a = eng.mark(src.id, "manual", t=3000)
        b = eng.mark(src.id, "gift", label="x regaló 10", t=3012)
        assert a is b and len(eng.pending) == 1
        assert a.reasons == ["manual", "gift"] and a.end - a.start <= 120
        eng.shutdown()


def test_own_stream_command_permissions_and_alerts():
    with tempfile.TemporaryDirectory() as tmp:
        eng = make_engine(tmp)
        src = FakeSource("obs", delay=5)
        eng.add_source(src)
        eng.handle_own_chat({"platform": "kick", "username": "pepe", "message": "!clip", "badges": []})
        assert not eng.pending
        eng.handle_own_chat({"platform": "kick", "username": "mod", "message": "!clip qué jugada",
                             "badges": [{"type": "moderator"}]})
        assert len(eng.pending) == 1 and eng.pending[0].label == "qué jugada"
        eng.pending.clear()
        eng.handle_own_chat({"platform": "kick", "username": "mod", "message": "!clip", "badges": ["moderator"]})
        assert not eng.pending                       # cooldown
        eng.handle_own_alert({"type": "gift", "username": "rico", "amount": 2})
        assert not eng.pending                       # menos que el mínimo
        eng.handle_own_alert({"type": "gift", "username": "rico", "amount": 10})
        assert len(eng.pending) == 1 and eng.pending[0].reasons == ["gift"]
        eng.shutdown()


def test_moment_dropped_when_video_never_arrives():
    with tempfile.TemporaryDirectory() as tmp:
        eng = make_engine(tmp)
        src = FakeSource()
        eng.add_source(src)
        eng.mark(src.id, "manual", t=100)
        eng.tick(100 + 400)
        assert not eng.pending
        eng.shutdown()


# --- HLS de Kick ---
MASTER = """#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=630000,RESOLUTION=640x360,CODECS="avc1",VIDEO="360p30",FRAME-RATE=30.000
https://x.net/360.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=9030771,RESOLUTION=1920x1080,CODECS="avc1",VIDEO="chunked",FRAME-RATE=60.000
https://x.net/src.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=3422999,RESOLUTION=1280x720,CODECS="avc1",VIDEO="720p60",FRAME-RATE=60.000
720.m3u8
"""

MEDIA = """#EXTM3U
#EXT-X-TARGETDURATION:6
#EXT-X-MEDIA-SEQUENCE:500
#EXT-X-PROGRAM-DATE-TIME:2026-10-09T02:26:07.901Z
#EXTINF:2.000,live
seg500.ts
#EXTINF:2.000,live
seg501.ts
#EXT-X-PROGRAM-DATE-TIME:2026-10-09T02:26:11.901Z
#EXTINF:2.000,live
https://cdn/seg502.ts
"""


def test_parse_master_and_pick():
    v = parse_master(MASTER, "https://x.net/master.m3u8")
    assert [x["height"] for x in v] == [1080, 720, 360]
    assert v[1]["url"] == "https://x.net/720.m3u8" and v[0]["fps"] == 60
    assert pick_variant(v, "best")["height"] == 1080
    assert pick_variant(v, "720")["height"] == 720 and pick_variant(v, "480")["height"] == 360
    assert pick_variant([], "best") is None


def test_parse_media_inherits_times():
    segs, target, ended = parse_media(MEDIA, "https://x.net/720.m3u8")
    assert target == 6 and not ended and [s["seq"] for s in segs] == [500, 501, 502]
    t0 = parse_pdt("2026-10-09T02:26:07.901Z")
    assert segs[0]["pdt"] == t0 and segs[1]["pdt"] == t0 + 2 and segs[2]["pdt"] == t0 + 4
    assert segs[0]["uri"] == "https://x.net/seg500.ts" and segs[2]["uri"] == "https://cdn/seg502.ts"
    assert parse_media(MEDIA + "#EXT-X-ENDLIST\n")[2]


def test_clean_slug():
    assert clean_slug("https://kick.com/Spreen") == "spreen"
    assert clean_slug(" coscu ") == "coscu" and clean_slug("kick.com/el_mariana/") == "el_mariana"
    assert clean_slug("no es un canal!") == ""


def test_segment_buffer_keeps_last_minutes():
    with tempfile.TemporaryDirectory() as tmp:
        buf = SegmentBuffer(os.path.join(tmp, "c"), keep=10)
        buf.reset()
        for i in range(10):
            buf.add(i, 100 + 2 * i, 2.0, b"ts")
        assert buf.span() == (110, 120)               # 10 s
        assert len(os.listdir(buf.folder)) == 5
        assert [it[0] for it in buf.covering(113, 116)] == [6, 7]
        buf.add(0, 500, 2.0, b"ts")                   # otra transmisión: arranca de cero
        assert buf.span() == (500, 502)


# --- Recortes ---
def test_rects_and_filters():
    assert render.rect_px([0, 0.24, 0.21, 0.28], 1280, 720) == (0, 172, 268, 202)
    x, y, w, h = render.fit_crop(None, 1280, 720, 1080 / 1920)
    assert h == 720 and abs(w / h - 1080 / 1920) < 0.01 and x == (1280 - w) // 2 - ((1280 - w) // 2) % 2
    x, _, w, _ = render.fit_crop([0.9, 0, 0.1, 1], 1280, 720, 9 / 16)
    assert x + w <= 1280                              # no se sale del cuadro
    # Una zona marcada acerca: el recorte más chico de esa proporción que la contiene entera
    x, y, w, h = render.fit_crop([0.5, 0.25, 0.1, 0.5], 1280, 720, 9 / 16)
    assert h == 360 and abs(w / h - 9 / 16) < 0.02 and x <= 640 and x + w >= 768 and y == 180
    assert render.main_crop("crop", 1280, 720, crop=[0.5, 0.25, 0.1, 0.5]) == (x, y, w, h)
    assert f"crop={w}:{h}:{x}:{y}" in render.video_filter("crop", 1280, 720, crop=[0.5, 0.25, 0.1, 0.5])
    assert render.main_crop("blur", 1280, 720) is None
    top = render.cam_height([0, 0.24, 0.21, 0.28], 1280, 720)
    assert 480 <= top <= 960 and top % 2 == 0
    f = render.video_filter("cam_top", 1280, 720, cam=[0, 0.24, 0.21, 0.28], ass="subs.ass")
    assert "vstack" in f and f.endswith("ass=subs.ass[v]")
    assert "boxblur" in render.video_filter("blur", 1280, 720)
    assert render.video_filter("original", 1280, 720) == "[0:v]format=yuv420p[v]"
    assert render.output_size("crop", 1280, 720) == (1080, 1920)
    assert render.parse_progress("out_time_us=5000000", 10) == 0.5
    assert render.parse_progress("progress=end", 10) == 1.0 and render.parse_progress("fps=30", 10) is None


# --- Subtítulos ---
WORDS = [{"s": 0.0, "e": 0.3, "w": "no"}, {"s": 0.35, "e": 0.6, "w": "puede"}, {"s": 0.65, "e": 0.9, "w": "ser."},
         {"s": 2.5, "e": 2.8, "w": "qué"}, {"s": 2.85, "e": 3.2, "w": "locura"}]


def test_group_words_and_edit():
    groups = subs.group_words(WORDS)
    assert [len(g["words"]) for g in groups] == [3, 2]       # corta en el punto y en la pausa
    assert subs.groups_text(groups) == "no puede ser.\nqué locura"
    edited = subs.apply_text(groups, "No puede ser\nQué locura total")
    assert edited[0]["words"][0]["w"] == "No" and edited[0]["words"][0]["s"] == 0.0
    assert len(edited[1]["words"]) == 3 and edited[1]["words"][-1]["e"] == groups[1]["e"]
    assert len(subs.apply_text(groups, "solo una")) == 1


def test_build_ass():
    groups = subs.group_words(WORDS)
    ass = subs.build_ass(groups, 1080, 1920, start=0.5, end=3.0, style="karaoke", title="¿QUÉ?")
    lines = [l for l in ass.splitlines() if l.startswith("Dialogue")]
    assert lines[0].startswith("Dialogue: 1,0:00:00.00,0:00:02.50,Title")
    assert sum("\\1c" in l for l in lines) == 4          # una línea por palabra dicha dentro del tramo
    assert "ser." in lines[1] and "locura" in lines[-1]
    classic = subs.build_ass(groups, 1920, 1080, style="classic")
    assert classic.count("Dialogue") == 2 and "PlayResX: 1920" in classic
    assert subs.ass_time(3725.456) == "1:02:05.46"
    # Tamaño y altura de los textos: sin tocar, lo normal del formato
    assert subs.text_layout(1080, 1920)["margin_v"] == round(1920 * 0.24)
    assert subs.text_layout(1080, 1920, {"sub_pos": None, "sub_size": 100}) == subs.text_layout(1080, 1920)
    m = subs.text_layout(1080, 1920, {"sub_size": 150, "sub_pos": 50, "title_pos": 20})
    assert m["size"] == round(1080 * 0.072 * 1.5) and m["margin_v"] == 960 and m["title_margin"] == 384
    moved = subs.build_ass(groups, 1080, 1920, title="T", opts={"sub_size": 150, "sub_pos": 50, "title_pos": 20})
    assert f"Style: Sub,Arial Black,{m['size']}," in moved and ",2,60,60,960,1" in moved and ",8,60,60,384,1" in moved


def test_layout_parts():
    assert render.layout_parts("original", 1280, 720) == (1280, 720, [((0, 0, 1280, 720), (0, 0, 1280, 720))], False)
    w, h, parts, blur = render.layout_parts("blur", 1280, 720)
    assert (w, h, blur) == (1080, 1920, True) and parts[0][1] == (0, (1920 - 607.5) / 2, 1080, 607.5)
    cam = [0, 0.24, 0.21, 0.28]
    w, h, parts, blur = render.layout_parts("cam_top", 1280, 720, cam=cam)
    top = render.cam_height(cam, 1280, 720)
    (csrc, cdst), (gsrc, gdst) = parts
    assert cdst == (0, 0, 1080, top) and gdst == (0, top, 1080, 1920 - top) and not blur
    assert abs(csrc[2] / csrc[3] - 1080 / top) < 0.01               # la cámara llena su franja sin deformarse
    assert gsrc == render.main_crop("cam_top", 1280, 720, cam=cam)
    assert render.layout_parts("crop", 1280, 720, crop=[0.5, 0.25, 0.1, 0.5])[2][0][0] == \
        render.main_crop("crop", 1280, 720, crop=[0.5, 0.25, 0.1, 0.5])


# --- Biblioteca ---
def test_library_add_update_remove():
    with tempfile.TemporaryDirectory() as tmp:
        lib = ClipLibrary(tmp)
        path = lib.path_for("20261009-010203-abcd.mp4")
        open(path, "wb").write(b"x")
        m = Moment("kick:x", 1000.0, ["chat"], 3.2, "3.2× lo normal", before=30, after=10)
        m.chat = [(985.0, "ana", "JAJA")]
        clip = lib.add_clip(path, "kick:x", "X", m)
        assert clip["chat"] == [{"t": 15.0, "user": "ana", "text": "JAJA"}] and clip["duration"] == 40
        lib.update(clip["id"], title="Golazo")
        assert ClipLibrary(tmp).get(clip["id"])["title"] == "Golazo"
        os.remove(path)
        assert ClipLibrary(tmp).clips == []            # si se borró el video, deja de aparecer
        open(path, "wb").write(b"x")
        assert lib.remove(clip["id"]) and not os.path.exists(path)


# --- Fuentes con video de verdad (ffmpeg) ---
import shutil  # noqa: E402
import subprocess  # noqa: E402

import pytest  # noqa: E402

needs_ffmpeg = pytest.mark.skipif(not render.ffmpeg_bin(), reason="falta ffmpeg")


def make_video(path, secs, fmt=None):
    args = [render.ffmpeg_bin(), "-y", "-v", "error", "-f", "lavfi", "-i", f"testsrc=size=320x180:rate=30:d={secs}",
            "-f", "lavfi", "-i", f"sine=frequency=440:duration={secs}", "-c:v", "libx264", "-g", "15",
            "-c:a", "aac", "-shortest"]
    if fmt:
        args += ["-f", fmt]
    subprocess.run(args + [path], check=True, creationflags=render.NO_WINDOW)


class FakeObs:
    is_connected = True

    def __init__(self, video, folder):
        self.video, self.folder, self.last, self.n = video, folder, "", 0

    def save_replay_buffer(self):
        self.n += 1
        path = os.path.join(self.folder, f"Replay {self.n}.mp4")
        shutil.copy(self.video, path)
        self.last = path
        return True, ""

    def last_replay_path(self):
        return self.last

    def replay_buffer_active(self):
        return True


@needs_ffmpeg
def test_obs_source_cuts_the_moment_from_the_replay():
    from clipper_sources import ObsSource
    with tempfile.TemporaryDirectory() as tmp:
        video = os.path.join(tmp, "replay_src.mp4")
        make_video(video, 12)
        obs = FakeObs(video, tmp)
        src = ObsSource(obs, {"delay": 5, "delete_replay": True})
        now = time.time()
        dest = os.path.join(tmp, "clip.mp4")
        ok, msg = src.cut(now - 9, now - 3, dest)      # el replay (12 s) termina "ahora"
        assert ok, msg
        dur = render.probe(dest)["duration"]
        assert 5.0 <= dur <= 7.0, dur
        assert not os.path.exists(obs.last)           # el replay de OBS se borra después de cortar


@needs_ffmpeg
def test_kick_source_cuts_across_segments():
    from clipper_sources import KickChannelSource
    with tempfile.TemporaryDirectory() as tmp:
        whole = os.path.join(tmp, "whole.ts")
        make_video(whole, 8, "mpegts")
        src = KickChannelSource("prueba", cache_dir=tmp)
        src.buffer.reset()
        for i in range(4):          # cuatro pedazos de 2 s
            part = os.path.join(tmp, f"p{i}.ts")
            subprocess.run([render.ffmpeg_bin(), "-y", "-v", "error", "-ss", str(2 * i), "-t", "2", "-i", whole,
                            "-c", "copy", part], check=True, creationflags=render.NO_WINDOW)
            src.buffer.add(100 + i, 5000.0 + 2 * i, 2.0, open(part, "rb").read())
        assert src.available_until() == 5008.0 and src.buffered() == 8.0
        dest = os.path.join(tmp, "clip.mp4")
        ok, msg = src.cut(5002.0, 5007.0, dest)
        assert ok, msg
        assert 4.5 <= render.probe(dest)["duration"] <= 5.6
        assert src.cut(4000, 4010, dest)[0] is False  # ya no está en el buffer
        src.stop()


def test_library_prune_and_order():
    with tempfile.TemporaryDirectory() as tmp:
        lib = ClipLibrary(tmp)
        made = []
        for i, (score, fav, exported) in enumerate(((1.0, False, False), (5.0, True, False), (3.0, False, True),
                                                     (2.0, False, False))):
            path = lib.path_for(f"c{i}.mp4")
            open(path, "wb").write(b"x")
            m = Moment("kick:x", 1000.0 + i, ["chat"], score)
            clip = lib.add_clip(path, "kick:x", "X", m)
            clip["created"] = 1000.0 if i < 3 else 10 ** 10      # el último es nuevo
            clip["favorite"] = fav
            if exported:
                clip["exports"] = [{"file": "x", "kind": "crop", "at": 0}]
            made.append(clip["id"])
        assert [c["score"] for c in lib.sorted_clips("best")] == [5.0, 3.0, 2.0, 1.0]
        assert lib.prune(0) == 0
        assert lib.prune(30, now=1000.0 + 31 * 86400) == 1           # solo el viejo sin favorito ni exportar
        assert lib.get(made[0]) is None and len(lib.clips) == 3
