"""Tests de VODs (links, muestras del chat, picos), exportación en cola y subida a YouTube.

La subida a YouTube se prueba contra un servidor falso local (token, subida reanudable en pedazos
y la vuelta del navegador al conectar): no hace falta una cuenta de verdad.
"""
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import pytest  # noqa: E402
from PySide6.QtCore import QCoreApplication  # noqa: E402

import clip_export  # noqa: E402
import clip_render as render  # noqa: E402
import clip_vod  # noqa: E402
import youtube_upload as yt  # noqa: E402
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
    # En el recorte vertical se usa la zona de recorte del canal
    cfg["regions"]["kick:canal"]["crop"] = [0.4, 0.2, 0.2, 0.6]
    lib.update(clip["id"], edit={"layout": "crop"})
    job, _ = clip_export.plan(lib.get(clip["id"]), lib, cfg, tmp)
    assert job["layout"] == "crop" and job["crop"] == [0.4, 0.2, 0.2, 0.6]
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
def test_export_queue_exports_and_uploads():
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
    q.add([clip], upload=True)
    assert wait_for(lambda: got["idle"] is not None, 60)
    assert got["failed"] == [] and got["idle"] == (1, 0)
    cid, dest, layout = got["exported"][0]
    assert layout == "original" and render.probe(dest)["width"] == 640
    assert got["uploaded"] == ["abc123"] and tube.calls[0][2] == "unlisted"


# --- YouTube contra un servidor falso ---
class FakeGoogle(BaseHTTPRequestHandler):
    state = {}

    def log_message(self, *_):
        pass

    def _json(self, code, data, headers=None):
        body = json.dumps(data).encode()
        self.send_response(code)
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):  # noqa: N802
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode()
        if self.path.startswith("/token"):
            self.state.setdefault("token_calls", []).append(body)
            return self._json(200, {"access_token": "AT", "expires_in": 3600, "refresh_token": "RT"})
        if self.path.startswith("/upload/"):
            assert self.headers["Authorization"] == "Bearer AT"
            self.state["meta"] = json.loads(body)
            self.state["size"] = int(self.headers["X-Upload-Content-Length"])
            self.state["data"] = b""
            return self._json(200, {}, {"Location": f"http://127.0.0.1:{self.server.server_port}/session"})
        self._json(404, {})

    def do_PUT(self):  # noqa: N802
        n = int(self.headers.get("Content-Length") or 0)
        chunk = self.rfile.read(n)
        st = self.state
        st["data"] += chunk
        st.setdefault("chunks", []).append(self.headers["Content-Range"])
        if len(st["data"]) >= st["size"]:
            return self._json(201, {"id": "vid42"})
        self.send_response(308)
        self.send_header("Range", f"bytes=0-{len(st['data']) - 1}")
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self):  # noqa: N802
        if self.path.startswith("/youtube/v3/channels"):
            return self._json(200, {"items": [{"snippet": {"title": "Mi Canal"}}]})
        self._json(404, {})


@pytest.fixture
def google(monkeypatch):
    FakeGoogle.state = {}
    server = HTTPServer(("127.0.0.1", 0), FakeGoogle)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    monkeypatch.setattr(yt, "TOKEN_URL", base + "/token")
    monkeypatch.setattr(yt, "REVOKE_URL", base + "/revoke")
    monkeypatch.setattr(yt, "API", base)
    monkeypatch.setattr(yt, "CHUNK", 256 * 1024)
    yield FakeGoogle.state
    server.shutdown()


def client_file(kind="installed"):
    path = os.path.join(tempfile.mkdtemp(), "client_secret.json")
    with open(path, "w") as f:
        json.dump({kind: {"client_id": "id.apps.googleusercontent.com", "client_secret": "s"}}, f)
    return path


def test_read_client_file_rejects_web_clients():
    assert yt.read_client_file(client_file())["client_id"].startswith("id.")
    with pytest.raises(yt.YouTubeError, match="App de escritorio"):
        yt.read_client_file(client_file("web"))


def test_authorize_and_upload_in_chunks(google):
    tube = yt.YouTube(os.path.join(tempfile.mkdtemp(), "youtube.json"))
    tube.set_client(client_file())
    assert tube.has_client and not tube.connected

    def browser(url):
        # Lo que haría Google después de que la persona da permiso: volver al servidor local
        from urllib.parse import parse_qs, urlsplit
        q = parse_qs(urlsplit(url).query)
        assert q["code_challenge_method"] == ["S256"] and "youtube.upload" in q["scope"][0]
        back = f"{q['redirect_uri'][0]}/?state={q['state'][0]}&code=CODE"
        threading.Thread(target=lambda: urllib.request.urlopen(back, timeout=5).read(), daemon=True).start()

    assert tube.authorize(open_browser=browser, timeout=10) == "Mi Canal"
    assert tube.connected and "code=CODE" in google["token_calls"][0] and "code_verifier=" in google["token_calls"][0]
    again = yt.YouTube(tube.path)                     # quedó guardado
    assert again.connected and again.channel == "Mi Canal"

    video = os.path.join(tempfile.mkdtemp(), "clip.mp4")
    data = os.urandom(700 * 1024)
    with open(video, "wb") as f:
        f.write(data)
    seen = []
    vid = tube.upload(video, "Mi clip", "#Shorts", "private", progress=seen.append)
    assert vid == "vid42" and google["data"] == data
    assert len(google["chunks"]) == 3 and google["chunks"][0] == f"bytes 0-{256 * 1024 - 1}/{len(data)}"
    assert google["meta"]["status"]["privacyStatus"] == "private" and google["meta"]["snippet"]["title"] == "Mi clip"
    assert seen[-1] == 1.0


def test_authorize_denied(google):
    tube = yt.YouTube(os.path.join(tempfile.mkdtemp(), "youtube.json"))
    tube.set_client(client_file())

    def browser(url):
        from urllib.parse import parse_qs, urlsplit
        q = parse_qs(urlsplit(url).query)
        back = f"{q['redirect_uri'][0]}/?state={q['state'][0]}&error=access_denied"
        threading.Thread(target=lambda: urllib.request.urlopen(back, timeout=5).read(), daemon=True).start()

    with pytest.raises(yt.YouTubeError, match="access_denied"):
        tube.authorize(open_browser=browser, timeout=10)
    assert not tube.connected


# --- Tramos quitados, sonido y nombre del archivo ---
def test_clean_cuts_and_kept_time():
    assert render.clean_cuts([[5, 6], [1, 2], [1.5, 3], [9, 20], [4, 4.05]], 0, 10) == [(1, 3), (5, 6), (9, 10)]
    assert render.clean_cuts([[0, 9.8]], 0, 10) == []            # no puede quedar un video vacío
    cuts = [(1, 3), (5, 6)]
    assert [render.kept_time(t, cuts) for t in (0.5, 2, 4, 5.5, 8)] == [0.5, 1, 2, 3, 5]


def test_build_ass_follows_cuts():
    from clip_subs import build_ass, group_words
    words = [{"s": 0.5, "e": 0.9, "w": "antes"}, {"s": 2.0, "e": 2.5, "w": "quitado"}, {"s": 4.0, "e": 4.5, "w": "después"}]
    groups = group_words(words, max_gap=0.1)
    ass = build_ass(groups, 1080, 1920, start=0, end=6, style="classic", cuts=[(1, 3)])
    lines = [l for l in ass.splitlines() if l.startswith("Dialogue")]
    assert len(lines) == 2 and "quitado" not in ass                # lo dicho en el tramo quitado no sale
    assert "0:00:02.00" in lines[1]                                # «después» (4 s) pasa a los 2 s


def test_export_path_uses_title_and_never_overwrites():
    tmp = tempfile.mkdtemp()
    clip = {"id": "c1", "title": 'Qué: "locura"? / 10', "edit": {}}
    first = clip_export.export_path(clip, "crop", tmp)
    assert os.path.basename(first) == "Qué locura 10 - vertical.mp4"
    open(first, "wb").close()
    assert os.path.basename(clip_export.export_path(clip, "crop", tmp)) == "Qué locura 10 - vertical (2).mp4"
    assert os.path.basename(clip_export.export_path({"id": "c2"}, "original", tmp)) == "c2 - horizontal.mp4"


@needs_ffmpeg
def test_export_with_cuts_norm_and_fade():
    lib, clip = library_with_clip(secs=6, edit={"layout": "crop", "in": 0.5, "out": 5.5, "cuts": [[2, 4]]})
    tmp = tempfile.mkdtemp()
    cfg = {"editor": {"subs": False, "norm": True, "fade": True}, "regions": {}}
    job, why = clip_export.plan(clip, lib, cfg, tmp)
    assert job and job["cuts"] == [(2, 4)] and job["norm"] and job["fade"] and job["audio"]
    args = render.export_args(job["src"], job["dest"], job["start"], job["end"], job["layout"], job["w"], job["h"],
                              ass=job["ass"], cuts=job["cuts"], audio=job["audio"], norm=job["norm"], fade=job["fade"])
    p = subprocess.run(args, capture_output=True, cwd=tmp, creationflags=render.NO_WINDOW)
    assert p.returncode == 0, p.stderr.decode("utf-8", "replace")[-400:]
    info = render.probe(job["dest"])
    assert info["duration"] == pytest.approx(3.0, abs=0.25) and info.get("audio") and info["height"] == 1920
