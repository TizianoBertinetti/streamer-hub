"""Tests de VODs: links, muestras del chat y picos."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import pytest  # noqa: E402

import clip_vod  # noqa: E402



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
