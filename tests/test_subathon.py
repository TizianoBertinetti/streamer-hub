"""Tests de subathon.py: contador del extensible, tiempo por evento, follows que no se repiten y tope."""
import copy
import os
import sys

from hub_settings import DEFAULTS
from PySide6.QtCore import QCoreApplication
from subathon import SubathonEngine, fmt_amount, fmt_time

app = QCoreApplication.instance() or QCoreApplication(sys.argv)


class Clock:
    def __init__(self):
        self.now = 1_000_000.0

    def __call__(self):
        return self.now


def make(tmp_path, clock=None, **over):
    cfg = copy.deepcopy(DEFAULTS["subathon"])
    cfg.update(over)
    return SubathonEngine(cfg, path=os.path.join(tmp_path, "subathon.json"), clock=clock or Clock())


def alert(eng, kind, user="pepe", platform="kick", amount=1):
    eng.handle_alert({"type": kind, "platform": platform, "username": user, "amount": amount})


def test_formats():
    assert fmt_time(3725) == "1:02:05" and fmt_time(65) == "01:05" and fmt_time(0.2) == "00:01"
    assert fmt_time(-5) == "00:00"
    assert fmt_amount(90) == "1 min 30 s" and fmt_amount(3600) == "1 h" and fmt_amount(-30) == "-30 s"


def test_counts_down_pauses_and_ends(tmp_path):
    clock = Clock()
    eng = make(tmp_path, clock, base_minutes=1)
    eng.start()
    assert eng.state == "running" and eng.remaining() == 60
    clock.now += 20
    assert eng.remaining() == 40
    eng.pause()
    clock.now += 100
    assert eng.remaining() == 40
    eng.resume()
    clock.now += 40
    eng.tick()
    assert eng.state == "ended" and eng.remaining() == 0


def test_events_add_configured_time(tmp_path):
    eng = make(tmp_path, base_minutes=10, follow=30, sub=300, gift=200, raid=100, raid_viewer=2)
    alert(eng, "follow")           # antes de empezar no suma
    assert eng.added_total == 0
    eng.start()
    alert(eng, "sub")
    alert(eng, "resub", user="ana")
    alert(eng, "gift", amount=5)
    alert(eng, "raid", amount=10)
    assert eng.added_total == 300 + 300 + 5 * 200 + 100 + 10 * 2
    assert eng.remaining() == 600 + eng.added_total


def test_refollow_does_not_add_again(tmp_path):
    eng = make(tmp_path, follow=30)
    eng.start()
    alert(eng, "follow", user="Pepe")
    alert(eng, "follow", user="pepe")             # dejó de seguir y volvió: no suma
    alert(eng, "follow", user="pepe", platform="twitch")   # otra plataforma, otra persona
    alert(eng, "follow", user="Alguien")          # sin usuario no se puede controlar
    assert eng.added_total == 60
    # Se acuerda aunque se cierre la app
    again = SubathonEngine(eng.settings, path=eng.path, clock=eng.clock)
    alert(again, "follow", user="PEPE")
    assert again.added_total == 60
    # Un extensible nuevo empieza de cero
    again.start()
    alert(again, "follow", user="pepe")
    assert again.added_total == 30


def test_tiktok_gifts_are_not_subs(tmp_path):
    eng = make(tmp_path, gift=300)
    eng.start()
    alert(eng, "gift", platform="tiktok", amount=10)
    assert eng.added_total == 0


def test_kick_rewards_by_title(tmp_path):
    eng = make(tmp_path, rewards=[{"title": "Sumar 1 minuto", "seconds": 60}])
    eng.start()
    eng.handle_chat({"type": "reward", "platform": "kick", "username": "ana", "rewardTitle": "sumar 1 MINUTO"})
    eng.handle_chat({"type": "reward", "platform": "kick", "username": "ana", "rewardTitle": "Otro canje"})
    eng.handle_chat({"platform": "kick", "username": "ana", "message": "Sumar 1 minuto"})
    assert eng.added_total == 60


def test_cap_limits_events_but_not_manual(tmp_path):
    eng = make(tmp_path, base_minutes=50, cap_minutes=60, sub=300)
    eng.start()
    for _ in range(3):
        alert(eng, "sub")
    assert eng.remaining() == 3600          # 50 min + 15 min, recortado al tope de 60
    assert eng.add(600, manual=True) == 600
    assert eng.remaining() == 4200
    assert eng.add(-5000, manual=True) == -4200 and eng.remaining() == 0


def test_running_survives_restart_with_wall_clock(tmp_path):
    clock = Clock()
    eng = make(tmp_path, clock, base_minutes=10)
    eng.start()
    clock.now += 120                     # la app estuvo cerrada dos minutos
    again = SubathonEngine(eng.settings, path=eng.path, clock=clock)
    assert again.state == "running" and again.remaining() == 480
    state = again.overlay_state()
    assert state["running"] and state["remaining"] == 480
    assert state["ends_at"] == round((clock.now + 480) * 1000)
    again.pause()
    assert again.overlay_state()["ends_at"] == 0
