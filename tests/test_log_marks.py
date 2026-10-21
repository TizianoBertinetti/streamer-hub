"""Los registros usan las marcas ○ △ × ＋ ※, nunca emojis (regla de diseño)."""
import ast
import os
import re

APP = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "app")
EMOJI = re.compile("[\U0001F000-\U0001FAFF☀-➿⬀-⯿️ℹ⏩-⏺]")
LOG_CALLS = {"_log", "log", "emit", "append_log", "log_line"}


def _strings(node):
    for sub in ast.walk(node):
        if isinstance(sub, ast.Constant) and isinstance(sub.value, str):
            yield sub.value


def test_no_emoji_in_log_messages():
    found = []
    for name in sorted(os.listdir(APP)):
        if not name.endswith(".py") or name in ("ui_kit.py", "ui_theme.py"):
            continue
        path = os.path.join(APP, name)
        tree = ast.parse(open(path, encoding="utf-8").read(), path)
        for node in ast.walk(tree):
            if not isinstance(node, ast.Call):
                continue
            func = node.func
            called = func.attr if isinstance(func, ast.Attribute) else getattr(func, "id", "")
            if called not in LOG_CALLS:
                continue
            for arg in node.args:
                for text in _strings(arg):
                    if EMOJI.search(text):
                        found.append(f"{name}:{node.lineno}: {text[:60]}")
    assert not found, "Emojis en registros (usar ○ △ × ＋ ※):\n" + "\n".join(found)
