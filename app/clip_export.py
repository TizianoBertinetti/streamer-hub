"""Exportar clips (uno desde el editor o varios de una vez) y, si se pide, subirlos a YouTube.

`plan()` arma la exportación de un clip con lo que tenga guardado (recorte, formato, zonas, título y
subtítulos) y, lo que no tenga, con los valores por defecto del editor y las zonas de su canal: un
clip que nunca se abrió en el editor sale igual que si se exportara con todo por defecto.

`ExportQueue` hace la cola en un hilo: transcribe si hace falta, exporta con el codificador de la
placa (si falla, con el siguiente) y sube a YouTube. Avisa por señales (llegan al hilo principal).
"""
from __future__ import annotations

import copy
import os
import re
import subprocess
import threading
import time
from collections import deque

from PySide6.QtCore import QObject, Signal

import clip_render as render
import clip_subs as subs


def export_path(clip, layout, folder):
    """Archivo de la exportación: con el nombre del clip y sin pisar una anterior (suma « (2)», « (3)»…)."""
    edit = clip.get("edit") or {}
    name = (clip.get("title") or edit.get("title") or clip.get("name") or clip.get("id") or "clip").strip()
    name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', " ", name)
    name = re.sub(r"\s+", " ", name).strip(" .")[:80] or "clip"
    base = f"{name} - {'horizontal' if layout == 'original' else 'vertical'}"
    path = os.path.join(folder, base + ".mp4")
    n = 2
    while os.path.exists(path):
        path = os.path.join(folder, f"{base} ({n}).mp4")
        n += 1
    return path


def write_ass(edit, start, end, w, h, folder, style="karaoke", upper=False, text=None, opts=None, cuts=None):
    """Escribe el .ass (subtítulos y título) del tramo [start, end] en `folder` y devuelve su nombre
    (None si no hay textos). `text`: el texto corregido a mano, una línea por subtítulo.
    `opts`: tamaño y altura de los textos (ver clip_subs.text_layout)."""
    groups = []
    words = edit.get("words")
    if edit.get("subs") and words:
        groups = subs.group_words(words)
        if text is not None:
            groups = subs.apply_text(groups, text)
    title = edit.get("title", "")
    if not groups and not title:
        return None
    content = subs.build_ass(groups, w, h, start=start, end=end, style=style, title=title, upper=upper,
                             opts=opts, cuts=cuts)
    name = f"subs_{time.time_ns() % 10**9}.ass"
    with open(os.path.join(folder, name), "w", encoding="utf-8") as f:
        f.write(content)
    return name


def settings_for(clip, cfg):
    """Formato, zonas y subtítulos de un clip: lo editado, o lo de por defecto."""
    ed = cfg.get("editor") or {}
    edit = clip.get("edit") or {}
    regions = (cfg.get("regions") or {}).get(clip.get("source", ""), {})
    cam = edit.get("cam", regions.get("cam"))
    game = edit.get("game", regions.get("game"))
    layout = edit.get("layout") or ed.get("layout", "cam_top")
    crop = edit.get("crop", regions.get("crop"))
    if layout == "cam_top" and not cam:
        layout, crop = "crop", None     # sin cámara marcada no hay qué poner arriba: se ve el juego
    texts = {k: edit.get(k, ed.get(k)) for k in subs.TEXT_KEYS}
    return {"layout": layout, "cam": cam, "game": game, "crop": crop, "texts": texts, "subs": bool(edit.get("subs", ed.get("subs", True)))}


def plan(clip, library, cfg, folder, info=None):
    """Todo lo que hace falta para exportar un clip -> (trabajo, "") o (None, motivo)."""
    src = library.file(clip)
    info = info or render.probe(src)
    if not info.get("width"):
        return None, "no se pudo leer el video"
    ed = cfg.get("editor") or {}
    edit = dict(clip.get("edit") or {})
    s = settings_for(clip, cfg)
    edit["subs"] = s["subs"]
    dur = float(info.get("duration") or clip.get("duration") or 0)
    start = min(max(0.0, float(edit.get("in", 0) or 0)), max(0.0, dur - 0.5))
    end = float(edit.get("out") or dur)
    end = min(dur, end) if dur else end
    if end <= start:
        start, end = 0.0, dur
    w, h = info["width"], info["height"]
    ow, oh = render.output_size(s["layout"], w, h)
    cuts = render.clean_cuts(edit.get("cuts"), start, end)
    ass = write_ass(edit, start, end, ow, oh, folder, ed.get("style", "karaoke"), bool(ed.get("upper", False)),
                    text=edit.get("subs_text"), opts=s["texts"], cuts=cuts)
    dest = export_path(clip, s["layout"], library.exports_dir())
    return {"clip": clip["id"], "src": src, "dest": dest, "start": start, "end": end, "layout": s["layout"],
            "w": w, "h": h, "cam": s["cam"], "game": s["game"], "crop": s["crop"], "ass": ass,
            "cuts": cuts, "audio": bool(info.get("audio")), "norm": bool(ed.get("norm", True)),
            "fade": bool(ed.get("fade", False))}, ""


def youtube_text(clip, yt_cfg):
    """Título y descripción para YouTube."""
    edit = clip.get("edit") or {}
    title = (clip.get("title") or edit.get("title") or clip.get("name") or "Clip").strip()
    desc = str(yt_cfg.get("description") or "").strip()
    source = clip.get("source_name") or ""
    if source and clip.get("source", "").startswith("kick:"):
        desc = (desc + "\n\n" if desc else "") + f"Stream de {source} en kick.com/{clip['source'][5:]}"
    if yt_cfg.get("shorts_tag", True) and "#shorts" not in (title + desc).lower():
        desc = (desc + "\n\n" if desc else "") + "#Shorts"
    return title[:100], desc


class ExportQueue(QObject):
    """Cola de exportaciones (y subidas). `add()` desde el hilo principal; el trabajo va en un hilo."""

    progress = Signal(str, str, float)          # clip, texto, avance del clip (0 a 1)
    transcribed = Signal(str, object)           # clip, palabras
    exported = Signal(str, str, str)            # clip, archivo, formato
    uploaded = Signal(str, str, str)            # clip, archivo, id del video
    failed = Signal(str, str)                   # clip, motivo
    idle = Signal(int, int)                     # hechos, con error (se vació la cola)

    def __init__(self, library, cfg, folder, youtube=None, parent=None):
        super().__init__(parent)
        self.library = library
        self.cfg = cfg
        self.folder = folder
        self.youtube = youtube
        self.items = deque()
        self.current = None          # clip que se está haciendo
        self.total = 0
        self.done = 0
        self.errors = 0
        self._proc = None
        self._cancel = threading.Event()
        self._lock = threading.Lock()
        self._thread = None
        self._over = False

    @property
    def busy(self):
        return self._thread is not None and self._thread.is_alive() and not self._over

    def add(self, clips, transcribe=True, upload=False, export=True):
        """Suma clips a la cola. Se copian ahora: lo que cambie en el editor después no los afecta."""
        cfg = {k: copy.deepcopy(self.cfg.get(k)) for k in ("editor", "regions", "youtube")}
        with self._lock:
            for clip in clips:
                if any(it["clip"]["id"] == clip["id"] for it in self.items) or (
                        self.current == clip["id"]):
                    continue
                self.items.append({"clip": copy.deepcopy(clip), "cfg": cfg, "transcribe": transcribe,
                                   "upload": upload, "export": export})
                self.total += 1
        if not self.busy:
            self._cancel.clear()
            self._over = False
            self._thread = threading.Thread(target=self._run, daemon=True, name="clip-export")
            self._thread.start()

    def pending(self):
        with self._lock:
            return [it["clip"]["id"] for it in self.items]

    def cancel(self):
        with self._lock:
            self.items.clear()
        self._cancel.set()
        proc = self._proc
        if proc is not None and proc.poll() is None:
            proc.kill()

    def _run(self):
        while True:
            with self._lock:
                if not self.items or self._cancel.is_set():
                    self.items.clear()
                    done, errors = self.done, self.errors
                    self.total = self.done = self.errors = 0
                    self.current = None
                    self._over = True
                    break
                item = self.items.popleft()
                self.current = item["clip"]["id"]
            try:
                ok = self._one(item)
            except Exception as e:  # noqa: BLE001 - se muestra en la app
                self.failed.emit(item["clip"]["id"], f"{type(e).__name__}: {e}")
                ok = False
            with self._lock:
                self.done += 1
                self.errors += 0 if ok else 1
        self.idle.emit(done, errors)

    def position(self):
        """(número del que se está haciendo, total) para mostrar "2 de 5"."""
        with self._lock:
            return self.done + 1, self.total

    def _one(self, item):
        clip, cfg = item["clip"], item["cfg"]
        cid = clip["id"]
        edit = clip.setdefault("edit", {})
        dest = ""
        if item["export"]:
            ed = cfg.get("editor") or {}
            want_subs = settings_for(clip, cfg)["subs"]
            if item["transcribe"] and want_subs and not edit.get("words") and subs.available():
                self.progress.emit(cid, "Transcribiendo…", 0.0)
                words = subs.transcribe(self.library.file(clip), ed.get("model", "small"), ed.get("language", ""))
                edit["words"] = words
                self.transcribed.emit(cid, words)
            if self._cancel.is_set():
                return False
            job, why = plan(clip, self.library, cfg, self.folder)
            if job is None:
                self.failed.emit(cid, why)
                return False
            ok, err = self._encode(cid, job, ed.get("quality", "alta"))
            if not ok:
                if not self._cancel.is_set():
                    self.failed.emit(cid, err)
                return False
            dest = job["dest"]
            self.exported.emit(cid, dest, job["layout"])
        else:
            # Solo subir: lo último que se exportó de ese clip
            dest = next((e["file"] for e in clip.get("exports") or [] if os.path.exists(e["file"])), "")
        if item["upload"]:
            return self._upload(clip, dest, cfg.get("youtube") or {})
        return True

    def _encode(self, cid, job, quality):
        encoders = render.encoders()
        total = job["end"] - job["start"] - sum(b - a for a, b in job.get("cuts") or [])
        err = "ffmpeg no generó el archivo"
        for encoder in encoders:
            if self._cancel.is_set():
                return False, "Cancelado."
            args = render.export_args(job["src"], job["dest"], job["start"], job["end"], job["layout"], job["w"],
                                      job["h"], job["cam"], job["game"], job["ass"], encoder=encoder, quality=quality,
                                      crop=job.get("crop"), cuts=job.get("cuts"), audio=job.get("audio", True),
                                      norm=job.get("norm", False), fade=job.get("fade", False))
            name = render.ENCODER_NAMES.get(encoder, encoder)
            self.progress.emit(cid, f"Exportando con {name}…", 0.0)
            try:
                self._proc = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=self.folder,
                                              creationflags=render.NO_WINDOW)
            except OSError as e:
                return False, str(e)
            errs = []
            reader = threading.Thread(target=lambda p=self._proc: errs.append(p.stderr.read()), daemon=True)
            reader.start()
            for raw in self._proc.stdout:
                frac = render.parse_progress(raw.decode("utf-8", "replace"), total)
                if frac is not None:
                    self.progress.emit(cid, f"Exportando con {name}…", frac)
            code = self._proc.wait()
            reader.join(5)
            self._proc = None
            if code == 0 and os.path.exists(job["dest"]):
                return True, ""
            lines = b"".join(errs).decode("utf-8", "replace").strip().splitlines()
            err = lines[-1] if lines else f"ffmpeg terminó con {code}"
        return False, err

    def _upload(self, clip, path, yt_cfg):
        cid = clip["id"]
        if self.youtube is None or not self.youtube.connected:
            self.failed.emit(cid, "No hay una cuenta de YouTube conectada.")
            return False
        if not path or not os.path.exists(path):
            self.failed.emit(cid, "Primero hay que exportarlo.")
            return False
        from youtube_upload import YouTubeError
        title, desc = youtube_text(clip, yt_cfg)
        self.progress.emit(cid, "Subiendo a YouTube…", 0.0)
        try:
            vid = self.youtube.upload(path, title, desc, yt_cfg.get("privacy", "private"),
                                      progress=lambda f: self.progress.emit(cid, "Subiendo a YouTube…", f),
                                      cancel=self._cancel)
        except (YouTubeError, OSError, ValueError) as e:
            self.failed.emit(cid, str(e))
            return False
        self.uploaded.emit(cid, path, vid)
        return True
