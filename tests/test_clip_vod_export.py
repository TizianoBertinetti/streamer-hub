"""Tests de VODs (links, muestras del chat, picos) y exportación en cola."""
import os
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import pytest  # noqa: E402
from PySide6.QtCore import QCoreApplication  # noqa: E402

import clip_export  # noqa: E402
import clip_render as render  # noqa: E402
import clip_vod  # noqa: E402
from clip_library import ClipLibrary  # noqa: E402
from clipper import Moment  # noqa: E402

app = QCoreApplication.instance() or QCoreApplication(sys.argv)
needs_ffmpeg = pytest.mark.skipif(not render.ffmpeg_bin(), reason="falta ffmpeg")


def wait_for(cond, secs=20.0):
    end = time.time() + secs
    while time.time() < end and not cond():
        app.processEvents()
        time.sleep(0.01)
    return cond()


# --- VODs ---
def test_parse_vod_link():
    uuid = "dba82554-ebca-4007-b310-867798e63e00"
    assert clip_vod.parse_vod_link(f"https://kick.com/spreen/videos/{uuid}") == ("spreen", uuid)
    assert clip_vod.parse_vod_link(f"kick.com/video/{uuid}") == ("", uuid)
    assert clip_vod.parse_vod_link("https://kick.com/Spreen") == ("spreen", "")
    assert clip_vod.parse_vod_link("no es un link !!") == ("", "")


def test_iso_and_start_times():
    t = clip_vod._start("2026-10-07 20:12:52")
    assert t == clip_vod._start("2026-10-07T20:12:52+00:00")
    assert clip_vod.iso(t + 0.25) == "2026-10-07T20:12:52.250Z"


def test_measure_uses_cursor_when_page_is_full():
    t = 1000.0
    few = [(t + i, f"u{i}", "hola") for i in range(5)]
    rate, people = clip_vod.measure(few, t, None)
    assert rate == pytest.approx(1.0) and people == 5          # 5 mensajes en los 5 s de la ventana
    full = [(t + 0.1 * i, f"u{i % 10}", "hola") for i in range(25)]
    rate, people = clip_vod.measure(full, t, t + 2.5)
    assert rate == pytest.approx(10.0) and people == 10        # los 25 entraron en 2,5 s


def samples_with_peaks(peaks, length=7200, step=10, base=2.0):
    out = []
    for t in range(0, length, step):
        rate = base * (1 + 0.1 * ((t // step) % 3))
        for at, height in peaks:
            if abs(t - at) <= 15:
                rate = base * height
        out.append((float(t), rate, 12))
    return out


def test_find_peaks_picks_strongest_and_keeps_them_apart():
    s = samples_with_peaks([(600, 4), (2000, 8), (2040, 6), (5000, 5)])
    peaks = clip_vod.find_peaks(s, count=10)
    times = [p[0] for p in peaks]
    assert len(peaks) == 3                                    # 2000 y 2040 son el mismo momento
    assert any(abs(t - 2000) <= 15 for t in times)
    assert all(b - a >= clip_vod.APART for a, b in zip(times, times[1:]))
    best = clip_vod.find_peaks(s, count=1)
    assert len(best) == 1 and abs(best[0][0] - 2000) <= 15    # el más fuerte
    assert clip_vod.find_peaks(samples_with_peaks([]), count=5) == []     # chat parejo: nada


def test_find_peaks_needs_people():
    s = [(t, r, 2) for t, r, _p in samples_with_peaks([(3000, 8)])]   # un par de personas spameando
    assert clip_vod.find_peaks(s, count=5) == []


def test_reaction_start_finds_the_rise():
    msgs = [(1000 + i, "u", "hola") for i in range(0, 60, 2)]             # 0,5 por segundo
    msgs += [(1040 + i / 8, f"u{i}", "JAJAJA") for i in range(80)]        # explota a los 40 s
    rise = clip_vod.reaction_start(msgs, 1045, base=0.5)
    assert 1036 <= rise <= 1041


# --- Exportar ---
def make_video(path, secs):
    subprocess.run([render.ffmpeg_bin(), "-y", "-v", "error", "-f", "lavfi", "-i",
                    f"testsrc=size=640x360:rate=30:d={secs}", "-f", "lavfi", "-i",
                    f"sine=frequency=440:duration={secs}", "-c:v", "libx264", "-g", "15", "-c:a", "aac",
                    "-shortest", path], check=True, creationflags=render.NO_WINDOW)


def library_with_clip(secs=4, edit=None, source="kick:canal"):
    lib = ClipLibrary(tempfile.mkdtemp(prefix="cliplib_"))
    path = lib.path_for("c1.mp4")
    make_video(path, secs)
    m = Moment(source, time.time(), ["vod", "chat"], 3.0, "3.0× lo normal", before=3, after=1)
    entry = lib.add_clip(path, source=source, source_name="canal", moment=m, duration=secs)
    if edit:
        lib.update(entry["id"], edit=edit)
    return lib, lib.get(entry["id"])


@needs_ffmpeg
def test_plan_uses_defaults_and_channel_regions():
    lib, clip = library_with_clip()
    tmp = tempfile.mkdtemp()
    cfg = {"editor": {"layout": "cam_top", "subs": True}, "regions": {}}
    job, why = clip_export.plan(clip, lib, cfg, tmp)
    assert job and not why
    assert job["layout"] == "crop"                   # sin cámara marcada, el vertical es un recorte
    assert job["start"] == 0 and job["end"] == pytest.approx(4, abs=0.2) and job["ass"] is None
    cfg["regions"] = {"kick:canal": {"cam": [0, 0, 0.3, 0.3]}}
    job, _ = clip_export.plan(clip, lib, cfg, tmp)
    assert job["layout"] == "cam_top" and job["cam"] == [0, 0, 0.3, 0.3]
    # Lo editado gana: recorte, título y subtítulos
    words = [{"s": 0.5, "e": 0.9, "w": "hola"}, {"s": 1.0, "e": 1.4, "w": "gente"}]
    lib.update(clip["id"], edit={"in": 1, "out": 3, "layout": "blur", "title": "Título", "words": words})
    job, _ = clip_export.plan(lib.get(clip["id"]), lib, cfg, tmp)
    assert (job["start"], job["end"], job["layout"]) == (1, 3, "blur")
    text = open(os.path.join(tmp, job["ass"]), encoding="utf-8").read()
    assert "Título" in text and "gente" in text


def test_youtube_text():
    clip = {"title": "", "name": "canal · 21:00 · VOD", "source": "kick:canal", "source_name": "Canal"}
    title, desc = clip_export.youtube_text(clip, {"description": "Mi canal", "shorts_tag": True})
    assert title == "canal · 21:00 · VOD"
    assert "Mi canal" in desc and "kick.com/canal" in desc and "#Shorts" in desc
    clip["title"] = "Qué jugada #shorts"
    title, desc = clip_export.youtube_text(clip, {"shorts_tag": True})
    assert title == "Qué jugada #shorts" and "#Shorts" not in desc


class FakeYouTube:
    connected = True

    def __init__(self):
        self.calls = []

    def upload(self, path, title, description, privacy, progress=None, cancel=None):
        self.calls.append((os.path.basename(path), title, privacy))
        progress(0.5)
        return "abc123"


@needs_ffmpeg
def test_export_queue_exports():
    lib, clip = library_with_clip(secs=3)
    tube = FakeYouTube()
    cfg = {"editor": {"layout": "original", "subs": False, "quality": "media"},
           "youtube": {"privacy": "unlisted"}}
    q = clip_export.ExportQueue(lib, cfg, tempfile.mkdtemp(), tube)
    got = {"exported": [], "uploaded": [], "failed": [], "idle": None}
    q.exported.connect(lambda cid, dest, layout: got["exported"].append((cid, dest, layout)))
    q.uploaded.connect(lambda cid, path, vid: got["uploaded"].append(vid))
    q.failed.connect(lambda cid, why: got["failed"].append(why))
    q.idle.connect(lambda done, errors: got.__setitem__("idle", (done, errors)))
    q.add([clip])
    assert wait_for(lambda: got["idle"] is not None, 60)
    assert got["failed"] == [] and got["idle"] == (1, 0)
    cid, dest, layout = got["exported"][0]
    assert layout == "original" and render.probe(dest)["width"] == 640
    assert got["uploaded"] == [] and tube.calls == []
