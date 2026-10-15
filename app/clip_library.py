"""Biblioteca del Clipper: los clips cortados y lo que se sabe de cada uno.

Todo vive en una carpeta (por defecto Videos\\Streamer Hub\\Clips): los .mp4, sus miniaturas
(.jpg) y `clips.json` con los datos (de qué canal, por qué se cortó, qué decía el chat, cómo se
editó y qué se exportó). Las exportaciones van en la subcarpeta `exportados`.
"""
from __future__ import annotations

import json
import os
import time

from clipper import REASON_NAMES, default_folder

INDEX = "clips.json"
EXPORTS = "exportados"


class ClipLibrary:
    def __init__(self, folder=None):
        self.folder = ""
        self.clips: list[dict] = []
        self.set_folder(folder)

    def set_folder(self, folder):
        self.folder = os.path.abspath(folder or default_folder())
        self.clips = []
        self.load()

    def ensure(self):
        os.makedirs(self.folder, exist_ok=True)

    def path_for(self, name):
        self.ensure()
        return os.path.join(self.folder, name)

    def exports_dir(self):
        path = os.path.join(self.folder, EXPORTS)
        os.makedirs(path, exist_ok=True)
        return path

    # --- Índice ---
    def load(self):
        path = os.path.join(self.folder, INDEX)
        try:
            with open(path, encoding="utf-8") as f:
                data = json.load(f)
            self.clips = [c for c in data.get("clips", []) if isinstance(c, dict) and c.get("id")]
        except (OSError, ValueError):
            self.clips = []
        # Los clips cuyo video se borró a mano dejan de aparecer
        self.clips = [c for c in self.clips if os.path.exists(self.file(c))]

    def save(self):
        self.ensure()
        path = os.path.join(self.folder, INDEX)
        tmp = path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump({"version": 1, "clips": self.clips}, f, ensure_ascii=False, indent=1)
        os.replace(tmp, path)

    def file(self, clip) -> str:
        return os.path.join(self.folder, clip.get("file", ""))

    def thumb(self, clip) -> str:
        return os.path.join(self.folder, clip.get("thumb", "")) if clip.get("thumb") else ""

    def get(self, clip_id):
        return next((c for c in self.clips if c["id"] == clip_id), None)

    # --- Cambios ---
    def add_clip(self, path, source="", source_name="", moment=None, duration=None):
        base = os.path.splitext(os.path.basename(path))[0]
        thumb = base + ".jpg"
        if moment is not None:
            reasons = list(moment.reasons)
            what = ", ".join(REASON_NAMES.get(r, r) for r in reasons)
            entry = {
                "id": base, "file": os.path.basename(path), "thumb": thumb if os.path.exists(self.path_for(thumb)) else "",
                "source": source, "source_name": source_name, "created": time.time(), "t": moment.t,
                "duration": round(duration if duration is not None else moment.end - moment.start, 1),
                "reasons": reasons, "label": moment.label, "score": moment.score,
                "chat": [{"t": round(t - moment.start, 1), "user": u, "text": x} for t, u, x in moment.chat],
                "name": f"{source_name} · {time.strftime('%H:%M', time.localtime(moment.t))} · {what}",
            }
        else:
            entry = {"id": base, "file": os.path.basename(path), "thumb": "", "source": source,
                     "source_name": source_name, "created": time.time(), "t": time.time(),
                     "duration": round(duration or 0, 1), "reasons": ["manual"], "label": "", "score": 0,
                     "chat": [], "name": f"{source_name} · {time.strftime('%H:%M')}"}
        entry.update({"title": "", "favorite": False, "edit": {}, "exports": []})
        self.clips.insert(0, entry)
        self.save()
        return entry

    def update(self, clip_id, **fields):
        clip = self.get(clip_id)
        if clip is None:
            return None
        clip.update(fields)
        self.save()
        return clip

    def add_export(self, clip_id, path, kind):
        clip = self.get(clip_id)
        if clip is None:
            return
        exports = [e for e in clip.get("exports") or [] if e.get("file") != path]   # reexportar pisa el archivo
        clip["exports"] = [{"file": path, "kind": kind, "at": time.time()}] + exports
        self.save()

    def add_upload(self, clip_id, path, video_id):
        """Una exportación que se subió a YouTube."""
        clip = self.get(clip_id)
        if clip is None:
            return
        clip.setdefault("uploads", []).insert(0, {"id": video_id, "file": path, "at": time.time()})
        self.save()

    def prune(self, days, now=None):
        """Borra los clips de más de `days` días que no son favoritos ni se exportaron. Devuelve cuántos."""
        if not days or days <= 0:
            return 0
        limit = (now or time.time()) - days * 86400
        old = [c["id"] for c in self.clips
               if (c.get("created") or 0) < limit and not c.get("favorite") and not c.get("exports")]
        for cid in old:
            self.remove(cid)
        return len(old)

    def sorted_clips(self, order="new"):
        """"new": los más nuevos primero; "best": los de pico de chat más fuerte primero."""
        if order == "best":
            return sorted(self.clips, key=lambda c: (float(c.get("score") or 0), c.get("created") or 0),
                          reverse=True)
        return list(self.clips)

    def remove(self, clip_id, delete_files=True):
        clip = self.get(clip_id)
        if clip is None:
            return False
        self.clips.remove(clip)
        if delete_files:
            for path in (self.file(clip), self.thumb(clip)):
                try:
                    if path and os.path.isfile(path):
                        os.remove(path)
                except OSError:
                    pass
        self.save()
        return True
