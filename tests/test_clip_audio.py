"""Tests de los picos en la voz (clip_audio.py) y de cómo se juntan con los picos de chat en un VOD."""
import os
import random
import statistics
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import pytest  # noqa: E402

import clip_audio  # noqa: E402
import clip_render as render  # noqa: E402
import clip_vod  # noqa: E402

needs_ffmpeg = pytest.mark.skipif(not render.ffmpeg_bin(), reason="falta ffmpeg")


def test_parse_astats_handles_silence():
    text = ("frame:0    pts:0       pts_time:0\nlavfi.astats.Overall.RMS_level=-23.5\n"
            "frame:1    pts:4000    pts_time:0.5\nlavfi.astats.Overall.RMS_level=-inf\n")
    assert clip_audio.parse_astats(text) == [(0.0, -23.5), (0.5, clip_audio.FLOOR_DB)]


def test_energy_mean_weights_loud_parts():
    assert clip_audio.energy_mean([-20, -20]) == pytest.approx(-20)
    assert clip_audio.energy_mean([-10, -40]) > -14          # el grito pesa más que el silencio


def talk(seconds, level=-28.0, shouts=(), jitter=1.5, seed=1):
    """{segundo: dB}: alguien hablando parejo y gritos de unos segundos."""
    rnd = random.Random(seed)
    out = {}
    for s in range(seconds):
        out[1000 + s] = level + rnd.uniform(-jitter, jitter)
    for at, extra, length in shouts:
        for s in range(at, at + length):
            out[1000 + s] = level + extra
    return out


def test_find_voice_peaks_finds_the_loudest_of_the_stream():
    secs = talk(1800, shouts=((300, 15, 3), (900, 12.5, 2), (1500, 8, 3)))
    peaks = clip_audio.find_voice_peaks(secs, "normal")
    times = [p[0] - 1000 for p in peaks]
    assert len(peaks) == 2                                   # +8 dB es hablar fuerte, no un grito
    assert 300 <= times[0] <= 302 and 900 <= times[1] <= 901
    assert peaks[0][1] > peaks[1][1] >= clip_audio.EXCESS["normal"]
    assert clip_audio.voice_score(12) == 4 and clip_audio.voice_score(14) == 6
    assert clip_audio.find_voice_peaks(secs, "normal", count=1)[0][0] - 1000 in (300, 301, 302)
    assert len(clip_audio.find_voice_peaks(secs, "baja")) == 1


def test_find_voice_peaks_ignores_steady_loud_music_and_silence():
    secs = talk(1800, level=-14.0, jitter=1.0)               # música fuerte y pareja todo el rato
    assert clip_audio.find_voice_peaks(secs) == []
    quiet = talk(1800, level=-70.0, shouts=((600, 20, 3),))  # casi todo silencio: no hay con qué comparar
    assert clip_audio.find_voice_peaks(quiet) == []


def test_voice_detector_live():
    det = clip_audio.VoiceDetector("normal", cooldown=30)
    secs = talk(700, shouts=((150, 15, 3), (420, 14, 3), (430, 14, 3)))   # el primero, antes de saber qué es normal
    hits = []
    for s in range(1000, 1700):
        det.add([(float(s), secs[s]), (s + 0.5, secs[s])])
        hit = det.check()
        if hit:
            hits.append(hit)
    assert len(hits) == 1                                    # el de 430 cae en la espera
    peak, excess, first = hits[0]
    assert 1420 <= first <= peak <= 1422 and excess >= 12
    assert det.normal() == pytest.approx(-28, abs=1.5)


def test_combine_pairs_chat_with_voice_and_keeps_voice_only():
    d = clip_vod.VOD_DELAY + 2 - 3      # lo que se corre la reacción del chat hacia atrás (retraso + reacción - 3)
    chat = [(2000.0, 5.0, 1.0, 2000.0), (5000.0, 2.2, 1.0, 5000.0)]
    voice = [(2000.0 - d - 6, 13.0, 2000.0 - d - 7, -30.0),   # el grito que hizo explotar el chat
             (8000.0, 12.0, 7999.0, -30.0),                   # un grito sin reacción del chat
             (9000.0, 11.0, 8999.0, -30.0)]                   # fuerte pero no tanto
    picked = clip_vod.combine(chat, voice, "fuertes")
    assert len(picked) == 2
    both, solo = picked
    assert both["chat"] and both["voice"] and both["score"] > 7                # juntos valen más
    assert both["t"] == pytest.approx(2000.0 - d - 7 + 1)                     # la hora sale del grito
    assert solo["chat"] is None and solo["voice"][0] == 8000.0
    assert len(clip_vod.combine(chat, voice, 10)) == 4                        # los mejores: todos, por puntaje
    assert [c["voice"] for c in clip_vod.combine(chat, voice, "muy_fuertes")] == [both["voice"]]
    assert clip_vod.combine(chat, voice, 1) == [both]


@needs_ffmpeg
def test_loudness_with_ffmpeg(tmp_path):
    path = tmp_path / "audio.ts"
    # 4 s de voz suave (tono de 800 Hz bajito) y 2 s fuerte
    subprocess.run([render.ffmpeg_bin(), "-y", "-v", "error", "-f", "lavfi", "-i",
                    "sine=frequency=800:duration=6,volume='if(lt(t,4),0.03,0.6)':eval=frame",
                    "-ac", "2", "-c:a", "aac", "-f", "mpegts", str(path)], check=True, creationflags=render.NO_WINDOW)
    points = clip_audio.loudness(path.read_bytes())
    assert len(points) >= 10
    quiet = statistics.mean(db for t, db in points if t < 3.5)
    loud = statistics.mean(db for t, db in points if t >= 4.5)
    assert loud - quiet > 20
