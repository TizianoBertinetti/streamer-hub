"""Tests de backend/kick_events.js (eventos de Kick -> alertas). Corre el módulo con node."""
import json
import os
import shutil
import subprocess

import pytest

BACKEND = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "backend")

pytestmark = pytest.mark.skipif(shutil.which("node") is None, reason="hace falta node")

# Recorre una lista de [nombre, datos, ms] con un reloj de mentira y devuelve las alertas de cada uno
RUNNER = """
const { createKickEvents } = require('./kick_events');
let t = 0;
const kick = createKickEvents({ now: () => t });
const steps = JSON.parse(process.argv[1]);
const out = steps.map(([name, data, ms]) => {
    t += ms || 0;
    return { alerts: kick.toAlerts(name, data), unknown: kick.unknown(name) };
});
console.log(JSON.stringify(out));
"""


def run(*steps):
    res = subprocess.run(["node", "-e", RUNNER, json.dumps(steps)], cwd=BACKEND,
                         capture_output=True, text=True, encoding="utf-8", timeout=30)
    assert res.returncode == 0, res.stderr
    return json.loads(res.stdout)


def test_subs_resubs_and_raids():
    sub, resub, raid = run(
        ["App\\Events\\SubscriptionEvent", {"chatroom_id": 1, "username": "ana", "months": 1}, 0],
        ["App\\Events\\SubscriptionEvent", {"chatroom_id": 1, "username": "beto", "months": 7}, 0],
        ["App\\Events\\StreamHostEvent", {"chatroom_id": 1, "optional_message": "a romper", "number_viewers": 77,
                                         "host_username": "amigo"}, 0],
    )
    assert sub["alerts"] == [{"ev": {"type": "sub", "platform": "kick", "username": "ana",
                                     "title": "¡Se suscribió en Kick!"}, "chat": True}]
    assert resub["alerts"][0]["ev"]["type"] == "resub" and resub["alerts"][0]["ev"]["amount"] == 7
    ev = raid["alerts"][0]["ev"]
    assert (ev["type"], ev["username"], ev["amount"], ev["message"]) == ("raid", "amigo", 77, "a romper")


def test_gift_bomb_is_one_alert_and_recipients_do_not_repeat():
    gift, recipient, later = run(
        ["App\\Events\\GiftedSubscriptionsEvent", {"chatroom_id": 1, "gifted_usernames": ["a", "b", "c"],
                                                  "gifter_username": "rico", "gifter_total": 10}, 0],
        ["App\\Events\\SubscriptionEvent", {"username": "B", "months": 1}, 1000],
        ["App\\Events\\SubscriptionEvent", {"username": "b", "months": 1}, 20000],
    )
    ev = gift["alerts"][0]["ev"]
    assert (ev["type"], ev["username"], ev["amount"]) == ("gift", "rico", 3)
    assert ev["title"] == "¡Regaló 3 suscripciones a la comunidad!"
    assert recipient["alerts"] == []          # el regalado no genera otra alerta
    assert len(later["alerts"]) == 1          # pasado el rato, un sub propio sí


def test_single_gift_names_the_recipient():
    (gift,) = run(["App\\Events\\GiftedSubscriptionsEvent",
                   json.dumps({"gifted_usernames": ["ana"], "gifter_username": "rico"}), 0])
    assert gift["alerts"][0]["ev"]["title"] == "¡Regaló una suscripción a ana!"


def test_follows_once_per_person_and_not_unfollows():
    first, again, unfollow, anon = run(
        ["App\\Events\\FollowersUpdated", {"followersCount": 10, "username": "Ana", "followed": True}, 0],
        ["App\\Events\\FollowersUpdated", {"followersCount": 11, "username": "ana", "followed": True}, 0],
        ["App\\Events\\FollowersUpdated", {"followersCount": 10, "username": "beto", "followed": False}, 0],
        ["App\\Events\\FollowersUpdated", {"followersCount": 10, "username": None}, 0],
    )
    assert first["alerts"][0]["ev"]["type"] == "follow" and first["alerts"][0]["chat"] is False
    assert again["alerts"] == [] and unfollow["alerts"] == [] and anon["alerts"] == []


def test_kicks_are_donations():
    (kicks,) = run(["KicksGifted", {"message": "vamos", "sender": {"username": "fan"},
                                    "gift": {"name": "Rage Quit", "amount": 100}}, 0])
    ev = kicks["alerts"][0]["ev"]
    assert (ev["type"], ev["username"], ev["amount"], ev["amountText"]) == ("donation", "fan", 100, "100 KICKs")
    assert ev["title"] == "¡Envió Rage Quit!" and ev["message"] == "vamos"


def test_unknown_events_are_reported():
    chat, odd, mine = run(["App\\Events\\ChatMessageEvent", {}, 0], ["App\\Events\\AlgoNuevo", {}, 0],
                          ["App\\Events\\SubscriptionEvent", {"username": "x"}, 0])
    assert not chat["unknown"] and odd["unknown"] and not mine["unknown"]
