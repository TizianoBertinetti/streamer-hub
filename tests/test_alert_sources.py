"""alert_sources.py: lectura de los eventos y las conexiones, contra sockets simulados."""
import json
import os
import queue
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import websocket  # noqa: E402

import alert_sources as src  # noqa: E402
import secret_store  # noqa: E402


def test_parse_streamlabs():
    payload = {"type": "donation", "event_id": "evt1", "message": [
        {"id": 96164121, "name": "test", "amount": "13.37", "formatted_amount": "$13.37", "message": " hola ",
         "currency": "USD", "from": "test"}]}
    ev, = src.parse_streamlabs(payload)
    assert ev == {"type": "donation", "platform": "streamlabs", "username": "test", "amount": 13.37,
                  "amountText": "$13.37", "title": "¡Donó $13.37!", "message": "hola", "id": "streamlabs:96164121"}
    assert src.parse_streamlabs({"type": "follow", "for": "twitch_account", "message": [{"name": "x"}]}) == []
    assert src.parse_streamlabs(None) == [] and src.parse_streamlabs({"type": "donation"}) == []


def test_parse_streamelements():
    msg = {"type": "message", "topic": "channel.tips", "id": "m1", "data": {
        "_id": "67b5", "status": "success", "provider": "paypal",
        "donation": {"user": {"username": "Styler"}, "message": "", "amount": 4.2, "currency": "USD"}}}
    ev, = src.parse_streamelements(msg)
    assert (ev["username"], ev["amount"], ev["amountText"], ev["id"]) == ("Styler", 4.2, "USD 4.20", "streamelements:67b5")
    assert src.parse_streamelements(dict(msg, topic="channel.activities")) == []
    failed = json.loads(json.dumps(msg))
    failed["data"]["status"] = "failed"
    assert src.parse_streamelements(failed) == []                # una propina que no se cobró no es alerta
    assert src.money(5, "ARS") == "ARS 5" and src.money(5.5, "") == "5.50"


class FakeSocket:
    """Un WebSocket de mentira: entrega los mensajes de `incoming` y anota lo que se le manda."""

    def __init__(self, incoming):
        self.incoming = queue.Queue()
        for m in incoming:
            self.incoming.put(m)
        self.sent = []
        self.closed = False

    def settimeout(self, _t):
        pass

    def send(self, data):
        self.sent.append(data)

    def recv(self):
        while not self.closed:
            try:
                item = self.incoming.get(timeout=0.02)
            except queue.Empty:
                raise websocket.WebSocketTimeoutException() from None
            if isinstance(item, Exception):
                raise item
            return item
        raise ConnectionError("cerrado")

    def close(self):
        self.closed = True


def run_worker(source, sockets, wait_for, token="tok en/1"):
    """Corre una conexión hasta que `wait_for(eventos, estados)` da True (o pasan 3 s)."""
    events, states, urls = [], [], []
    pending = list(sockets)

    def connect(url):
        urls.append(url)
        if not pending:
            raise OSError("sin red")
        return pending.pop(0)
    w = src._Worker(source, token, events.append, lambda s, t: states.append((s, t)), connect=connect,
                    sleep=lambda _d: time.sleep(0.01))
    w.start()
    limit = time.time() + 3
    while time.time() < limit and not wait_for(events, states):
        time.sleep(0.01)
    w.stop()
    w.join(2)
    return events, states, urls


def test_streamlabs_connection_pings_and_reconnects():
    don = '42["event",{"type":"donation","message":[{"id":1,"name":"ana","amount":2,"formatted_amount":"$2.00"}]}]'
    first = FakeSocket(['0{"sid":"x","pingInterval":5000}', "40", don, ConnectionError("se cayó")])
    second = FakeSocket(["40", don.replace('"id":1', '"id":2')])
    events, states, urls = run_worker("streamlabs", [first, second], lambda ev, st: len(ev) == 2)
    assert [e["id"] for e in events] == ["streamlabs:1", "streamlabs:2"]      # tras cortarse, reconectó solo
    assert urls[0].endswith("EIO=3&transport=websocket&token=tok%20en%2F1")    # el token va escapado
    assert ("ok", "Conectado") in states and any(s == "warn" and "Reintenta" in t for s, t in states)
    assert states[-1] == ("idle", "Desconectado")


def test_streamlabs_ping_and_bad_token(monkeypatch):
    clock = [1000.0]
    monkeypatch.setattr(src.time, "time", lambda: clock.__setitem__(0, clock[0] + 3) or clock[0])
    sock = FakeSocket(['0{"pingInterval":5000}', "40"])
    _ev, _st, _urls = run_worker("streamlabs", [sock], lambda ev, st: "2" in sock.sent)
    assert "2" in sock.sent                                      # el cliente es el que manda el ping
    monkeypatch.undo()
    _ev, states, urls = run_worker("streamlabs", [FakeSocket(['44"Invalid token"'])],
                                   lambda ev, st: any(s == "error" for s, _ in st))
    assert states[-1][0] == "error" and "token" in states[-1][1] and len(urls) == 1   # no insiste con un token malo


def test_streamelements_subscribes_and_reads_tips():
    tip = json.dumps({"type": "message", "topic": "channel.tips", "data": {
        "_id": "t1", "status": "success", "donation": {"user": {"username": "beto"}, "amount": 10, "currency": "EUR"}}})
    sock = FakeSocket([json.dumps({"type": "response", "nonce": "tips", "data": {"topic": "channel.tips"}}), tip])
    events, states, _urls = run_worker("streamelements", [sock], lambda ev, st: len(ev) == 1, token="jwt123")
    sub = json.loads(sock.sent[0])
    assert sub["type"] == "subscribe" and sub["data"] == {"topic": "channel.tips", "token": "jwt123", "token_type": "jwt"}
    assert events[0]["amountText"] == "EUR 10" and ("ok", "Conectado") in states
    bad = FakeSocket([json.dumps({"type": "response", "error": "err_unauthorized"})])
    _ev, states, _u = run_worker("streamelements", [bad], lambda ev, st: any(s == "error" for s, _ in st))
    assert states[-1][0] == "error"


def test_external_alerts_store_and_dedupe():
    path = os.path.join(tempfile.mkdtemp(), "alert_sources.json")
    ext = src.ExternalAlerts(path, connect=lambda url: FakeSocket([]))
    got = []
    ext.event.connect(got.append)
    ext.set_token("streamlabs", "  abc\n")
    assert secret_store.load_json(path) == {"streamlabs": "abc"} and "streamlabs" in ext.workers
    ev = src.donation("streamlabs", "ana", 1, "USD", event_id="9")
    ext._on_event(ev)
    ext._on_event(dict(ev))                                      # repetida al reconectar: una sola alerta
    ext._on_event(src.donation("streamlabs", "ana", 1, "USD"))  # las de prueba (sin id) pasan siempre
    assert len(got) == 2
    ext.set_token("streamlabs", "")
    assert secret_store.load_json(path) == {} and not ext.workers
    assert src.ExternalAlerts(path).tokens == {}
    ext.shutdown()
