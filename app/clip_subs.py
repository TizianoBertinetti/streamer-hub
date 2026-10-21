"""Subtítulos y título de los clips.

La transcripción es en la compu con faster-whisper (sin internet una vez bajado el modelo): da cada
palabra con su tiempo. Las palabras se juntan en líneas cortas (como en TikTok) y se dibujan con un
archivo .ass que ffmpeg quema en el video al exportar; en el estilo "karaoke" se resalta la palabra
que se está diciendo.
"""
from __future__ import annotations

import importlib.util
import threading

MODELS = (("small", "Rápido (small, ~500 MB)"), ("medium", "Más preciso (medium, ~1.5 GB)"))
LANGUAGES = (("", "Detectar solo"), ("es", "Español"), ("en", "Inglés"), ("pt", "Portugués"))
STYLES = (("karaoke", "Palabra resaltada"), ("classic", "Blanco con borde"), ("box", "Caja oscura"))
STYLE_NAMES = dict(STYLES)
HIGHLIGHT = "&H0000E1FF&"       # amarillo (en .ass los colores van al revés: BGR)
TEXT_KEYS = ("sub_size", "sub_pos", "title_size", "title_pos")
SUB_POS = {True: 24, False: 7}  # altura normal de los subtítulos (% del alto, desde abajo): vertical / horizontal
TITLE_POS = 5                   # altura normal del título (% del alto, desde arriba)

_models = {}
_lock = threading.Lock()


def available() -> bool:
    return importlib.util.find_spec("faster_whisper") is not None


def load_audio(path, start=0.0, end=None):
    """Audio del clip en 16 kHz mono (lo que espera Whisper), decodificado con ffmpeg."""
    import subprocess

    import numpy as np

    import clip_render
    args = [clip_render.ffmpeg_bin(), "-v", "error", "-ss", f"{max(0.0, start):.3f}", "-i", path]
    if end:
        args += ["-t", f"{max(0.1, end - start):.3f}"]
    args += ["-map", "0:a:0", "-ac", "1", "-ar", "16000", "-f", "f32le", "-"]
    p = subprocess.run(args, capture_output=True, timeout=300, creationflags=clip_render.NO_WINDOW)
    if p.returncode != 0:
        raise RuntimeError(p.stderr.decode("utf-8", "replace").strip()[-200:] or "el clip no tiene audio")
    return np.frombuffer(p.stdout, dtype=np.float32)


def whisper_model(model="small"):
    """Modelo de faster-whisper cargado una sola vez (lo comparten el Clipper y el micrófono
    de los Personajes IA). La primera vez lo baja: tarda."""
    from faster_whisper import WhisperModel
    with _lock:
        if model not in _models:
            _models[model] = WhisperModel(model, device="cpu", compute_type="int8")
        return _models[model]


def transcribe(path, model="small", language="es", start=0.0, end=None):
    """Palabras [{s, e, w}] del audio del clip (tiempos del archivo). Tarda: correr en un hilo.
    `language` vacío o None: lo detecta solo."""
    wm = whisper_model(model)
    audio = load_audio(path, start, end)
    if not len(audio):
        return []
    segments, _info = wm.transcribe(audio, language=language or None, word_timestamps=True, vad_filter=True,
                                    beam_size=5, condition_on_previous_text=False)
    words = []
    for seg in segments:
        for w in seg.words or []:
            text = str(w.word or "").strip()
            if text:
                words.append({"s": round(float(w.start) + start, 2), "e": round(float(w.end) + start, 2),
                              "w": text})
    return words


def group_words(words, max_chars=18, max_words=4, max_gap=0.8, max_dur=2.8):
    """Junta palabras en líneas cortas: corta por largo, por pausa o en fin de oración."""
    groups = []
    cur = []
    for w in words:
        if cur:
            text_len = sum(len(x["w"]) + 1 for x in cur) + len(w["w"])
            gap = w["s"] - cur[-1]["e"]
            ends = cur[-1]["w"][-1:] in ".?!…"
            if (text_len > max_chars or len(cur) >= max_words or gap > max_gap or ends
                    or w["e"] - cur[0]["s"] > max_dur):
                groups.append({"s": cur[0]["s"], "e": cur[-1]["e"], "words": cur})
                cur = []
        cur.append(dict(w))
    if cur:
        groups.append({"s": cur[0]["s"], "e": cur[-1]["e"], "words": cur})
    # Cada línea queda en pantalla hasta que empieza la siguiente (si la pausa es corta)
    for a, b in zip(groups, groups[1:]):
        if 0 < b["s"] - a["e"] < 0.6:
            a["e"] = b["s"]
    return groups


def groups_text(groups) -> str:
    return "\n".join(" ".join(w["w"] for w in g["words"]) for g in groups)


def apply_text(groups, text):
    """Aplica el texto corregido a mano (una línea por subtítulo) sin perder los tiempos."""
    lines = [l.strip() for l in str(text).splitlines()]
    out = []
    for i, g in enumerate(groups):
        line = lines[i] if i < len(lines) else ""
        new = line.split()
        if not new:
            continue
        old = g["words"]
        if len(new) == len(old):
            words = [dict(o, w=n) for o, n in zip(old, new)]
        else:
            step = (g["e"] - g["s"]) / len(new)
            words = [{"s": round(g["s"] + i * step, 2), "e": round(g["s"] + (i + 1) * step, 2), "w": n}
                     for i, n in enumerate(new)]
        out.append({"s": g["s"], "e": g["e"], "words": words})
    return out


def ass_time(t) -> str:
    t = max(0.0, t)
    cs = int(round(t * 100))
    h, cs = divmod(cs, 360000)
    m, cs = divmod(cs, 6000)
    s, cs = divmod(cs, 100)
    return f"{h}:{m:02d}:{s:02d}.{cs:02d}"


def _esc(text) -> str:
    return str(text).replace("\\", "\\\\").replace("{", "(").replace("}", ")").replace("\n", " ")


def text_layout(width, height, opts=None, style="karaoke"):
    """Tamaños y márgenes (en píxeles del video) de los subtítulos y del título. `opts`: sub_size y
    title_size en % (100 = normal); sub_pos = % del alto desde abajo y title_pos = % desde arriba
    (None = lo normal del formato). Lo usan el .ass y la vista en vivo del editor."""
    o = opts or {}

    def value(key, default, low, high):
        v = o.get(key)
        return default if v is None else min(max(float(v), low), high)
    vertical = height > width
    base = min(width, height) * (0.072 if vertical else 0.062)
    size = round(base * value("sub_size", 100, 40, 250) / 100)
    title_size = round(base * 0.85 * value("title_size", 100, 40, 250) / 100)
    return {"size": size, "title_size": title_size,
            "margin_v": round(height * value("sub_pos", SUB_POS[vertical], 0, 95) / 100),
            "title_margin": round(height * value("title_pos", TITLE_POS, 0, 95) / 100),
            "outline": 14 if style == "box" else max(3, size // 14),
            "title_outline": max(10, title_size // 4)}


def build_ass(groups, width, height, start=0.0, end=None, style="karaoke", title="", upper=False, opts=None,
              cuts=None):
    """Archivo .ass con los subtítulos (y el título arriba) para un video de `width`×`height`.
    `start`/`end`: el tramo exportado; los tiempos quedan relativos a `start`. `opts`: ver text_layout.
    `cuts`: tramos del medio que se quitan [(desde, hasta)]: los textos se corren para acompañar."""
    cuts = list(cuts or [])

    def at(t):
        """Hora del clip -> hora del video exportado (sin lo de antes de `start` ni los tramos quitados)."""
        return t - start - sum(min(t, b) - a for a, b in cuts if t > a)
    m = text_layout(width, height, opts, style)
    size, margin_v, title_size, outline = m["size"], m["margin_v"], m["title_size"], m["outline"]
    border, back = (3, "&H96000000") if style == "box" else (1, "&H00000000")
    head = [
        "[Script Info]", "ScriptType: v4.00+", f"PlayResX: {width}", f"PlayResY: {height}",
        "WrapStyle: 0", "ScaledBorderAndShadow: yes", "",
        "[V4+ Styles]",
        "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, "
        "Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, "
        "Alignment, MarginL, MarginR, MarginV, Encoding",
        f"Style: Sub,Arial Black,{size},&H00FFFFFF,&H00FFFFFF,&H00000000,{back},-1,0,0,0,100,100,0,0,"
        f"{border},{outline},0,2,60,60,{margin_v},1",
        f"Style: Title,Arial Black,{title_size},&H00FFFFFF,&H00FFFFFF,&H00000000,&HB4000000,-1,0,0,0,100,100,0,0,"
        f"3,{m['title_outline']},0,8,60,60,{m['title_margin']},1",
        "", "[Events]",
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text",
    ]
    events = []
    total = at(end) if end is not None else None
    if title:
        stop = total if total is not None else 3600
        events.append(f"Dialogue: 1,{ass_time(0)},{ass_time(stop)},Title,,0,0,0,,{_esc(title)}")
    for g in groups:
        gs, ge = at(g["s"]), at(g["e"])
        if ge <= 0 or ge <= gs or (total is not None and gs >= total):
            continue
        words = [dict(w, w=w["w"].upper() if upper else w["w"]) for w in g["words"]]
        if style != "karaoke":
            text = " ".join(_esc(w["w"]) for w in words)
            events.append(f"Dialogue: 0,{ass_time(gs)},{ass_time(ge)},Sub,,0,0,0,,{text}")
            continue
        for i, w in enumerate(words):
            ws = gs if i == 0 else at(w["s"])
            we = at(words[i + 1]["s"]) if i + 1 < len(words) else ge
            if total is not None:
                we = min(we, total)
            if we <= max(ws, 0):
                continue
            parts = [(f"{{\\1c{HIGHLIGHT}}}{_esc(x['w'])}{{\\1c&H00FFFFFF&}}" if j == i else _esc(x["w"]))
                     for j, x in enumerate(words)]
            events.append(f"Dialogue: 0,{ass_time(ws)},{ass_time(we)},Sub,,0,0,0,,{' '.join(parts)}")
    return "\n".join(head + events) + "\n"
