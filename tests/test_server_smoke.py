"""Prueba de humo de backend/server.js: arranca el servidor Node de verdad (sin cuentas, así no
sale a internet) sobre una copia del backend y revisa cada puerto, la API y Socket.IO."""
import http.client
import json
import os
import shutil
import socket
import subprocess
import threading
import time
import urllib.error
import urllib.request

import pytest
import socketio

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BACKEND = os.path.join(ROOT, "backend")

pytestmark = [
    pytest.mark.skipif(shutil.which("node") is None, reason="hace falta node"),
    pytest.mark.skipif(not os.path.isdir(os.path.join(BACKEND, "node_modules")),
                       reason="hace falta npm install en backend/"),
]

with open(os.path.join(BACKEND, "tools.json"), encoding="utf-8") as f:
    TOOLS = json.load(f)

TOKEN = "token-de-prueba"

EMPTY_ACCOUNTS = {"kickUsername": "", "tiktokUsername": "", "twitchUsername": "", "youtubeId": "",
                  "mentionKeyword": ""}


def free_ports(n):
    socks, ports = [], []
    for _ in range(n):
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        socks.append(s)
        ports.append(s.getsockname()[1])
    for s in socks:
        s.close()
    return ports


def copy_backend(dest):
    # Una copia propia: el servidor reescribe config.json y no tiene que tocar el del repo
    # (las dependencias se toman de backend/node_modules con NODE_PATH: un symlink pide permisos en Windows)
    shutil.copytree(BACKEND, dest, ignore=shutil.ignore_patterns("node_modules", "config.json", ".server.pid"))


def start(backend_dir, config, extra_env=None):
    (backend_dir / "config.json").write_text(json.dumps(config), encoding="utf-8")
    env = {**os.environ, "NODE_PATH": os.path.join(BACKEND, "node_modules"), "HUB_TOKEN": TOKEN, **(extra_env or {})}
    return subprocess.Popen(["node", "server.js"], cwd=backend_dir, env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True, encoding="utf-8")


def wait_for_line(proc, text, timeout=30):
    lines, found = [], threading.Event()

    def read():
        for line in proc.stdout:
            lines.append(line)
            if text in line:
                found.set()

    threading.Thread(target=read, daemon=True).start()
    deadline = time.time() + timeout
    while time.time() < deadline and not found.is_set() and proc.poll() is None:
        time.sleep(0.05)
    found.wait(0.5)
    return found.is_set(), lines


def get(port, path):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}{path}", timeout=5) as res:
        return res.status, res.headers.get("Content-Type", ""), res.read()


@pytest.fixture(scope="module")
def server(tmp_path_factory):
    backend_dir = tmp_path_factory.mktemp("srv") / "backend"
    copy_backend(backend_dir)
    ports = dict(zip(TOOLS, free_ports(len(TOOLS))))
    proc = start(backend_dir, {**EMPTY_ACCOUNTS, "ports": ports})
    ok, lines = wait_for_line(proc, "Servidor corriendo")
    if not ok:
        proc.kill()
        pytest.fail("el servidor no arrancó:\n" + "".join(lines))
    yield {"ports": ports, "dir": backend_dir, "log": lines}
    proc.terminate()
    try:
        proc.wait(5)
    except subprocess.TimeoutExpired:
        proc.kill()


def test_every_tool_serves_its_page_and_the_shared_style(server):
    for tool_id, port in server["ports"].items():
        status, ctype, body = get(port, "/")
        assert status == 200 and "text/html" in ctype, tool_id
        status, ctype, _ = get(port, "/shared/overlay.css")
        assert status == 200 and "text/css" in ctype, tool_id
    log = "".join(server["log"])
    for tool in TOOLS.values():
        assert f"{tool['name']} en http://127.0.0.1:" in log


def test_status_api_starts_disconnected(server):
    _, ctype, body = get(server["ports"]["multichat"], "/api/status")
    status = json.loads(body)
    assert "application/json" in ctype
    for platform in ("kick", "tiktok", "twitch", "youtube"):
        assert status[platform] is False


def test_every_port_exposes_alerts_config_and_emotes(server):
    for port in server["ports"].values():
        assert isinstance(json.loads(get(port, "/api/alerts-config")[2]), dict)
        assert isinstance(json.loads(get(port, "/api/emotes")[2]), dict)


def test_config_api_reads_and_persists(server):
    port = server["ports"]["multichat"]
    assert json.loads(get(port, "/api/config")[2])["ports"] == server["ports"]
    req = urllib.request.Request(f"http://127.0.0.1:{port}/api/config", method="POST",
                                 data=json.dumps({"mentionKeyword": "probando"}).encode(),
                                 headers={"Content-Type": "application/json", "X-Hub-Token": TOKEN})
    with urllib.request.urlopen(req, timeout=5) as res:
        assert json.loads(res.read()) == {"success": True}
    saved = json.loads((server["dir"] / "config.json").read_text(encoding="utf-8"))
    assert saved["mentionKeyword"] == "probando"
    assert saved["ports"] == server["ports"]


def test_socketio_client_gets_status_on_connect(server):
    got = threading.Event()
    received = {}
    sio = socketio.Client(reconnection=False)

    @sio.on("platform_status")
    def on_status(data):
        received.update(data)
        got.set()

    sio.connect(f"http://127.0.0.1:{server['ports']['videoshare']}", wait_timeout=10)
    try:
        assert got.wait(10)
        assert received["kick"] is False
    finally:
        sio.disconnect()


def post_config(port, data, origin=None, token=TOKEN):
    headers = {"Content-Type": "application/json"}
    if origin:
        headers["Origin"] = origin
    if token:
        headers["X-Hub-Token"] = token
    req = urllib.request.Request(f"http://127.0.0.1:{port}/api/config", method="POST",
                                 data=json.dumps(data).encode(), headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=5) as res:
            return res.status
    except urllib.error.HTTPError as e:
        return e.code


def test_other_websites_cannot_change_the_config(server):
    # Cualquier página abierta en el navegador del streamer podría intentarlo (C-01)
    port = server["ports"]["multichat"]
    assert post_config(port, {"mentionKeyword": "hackeado"}, origin="https://sitio-cualquiera.com") == 403
    assert post_config(port, {"mentionKeyword": "hackeado"}, origin="null") == 403
    saved = json.loads((server["dir"] / "config.json").read_text(encoding="utf-8"))
    assert saved["mentionKeyword"] != "hackeado"
    # Sin el token de la app tampoco: ni un overlay ni otro programa de la PC
    own = f"http://127.0.0.1:{server['ports']['alerts']}"
    assert post_config(port, {"mentionKeyword": "hackeado"}, origin=own, token=None) == 403
    assert post_config(port, {"mentionKeyword": "hackeado"}, token="otro") == 403
    assert post_config(port, {"mentionKeyword": "app"}) == 200


def raw(port, method, path, host, body=None, origin=None):
    # urllib no deja cambiar el Host: así se ve un pedido de una web que hizo DNS rebinding
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    headers = {"Host": host, "Content-Type": "text/plain;charset=UTF-8"}
    if origin:
        headers["Origin"] = origin
    conn.request(method, path, body=body, headers=headers)
    res = conn.getresponse()
    status, data = res.status, res.read()
    conn.close()
    return status, data


def test_dns_rebinding_cannot_read_the_config_nor_open_a_socket(server):
    port = server["ports"]["multichat"]
    evil = f"rebind.example:{port}"
    assert raw(port, "GET", "/api/config", evil)[0] == 403
    assert raw(port, "GET", "/socket.io/?EIO=4&transport=polling", evil)[0] == 403
    # Con el Host bueno sí: es la página propia
    assert raw(port, "GET", "/api/config", f"127.0.0.1:{port}")[0] == 200


def test_a_polling_session_cannot_be_used_from_another_origin(server):
    # Un handshake válido y después un POST con Origin ajeno: antes pasaba (allowRequest es solo del handshake)
    port = server["ports"]["multichat"]
    host = f"127.0.0.1:{port}"
    status, data = raw(port, "GET", "/socket.io/?EIO=4&transport=polling", host)
    assert status == 200
    sid = json.loads(data[data.index(b"{"):])["sid"]
    status, _ = raw(port, "POST", f"/socket.io/?EIO=4&transport=polling&sid={sid}", host,
                    body="40", origin="http://rebind.example")
    assert status == 403


def listen_alerts(port):
    sio, got = socketio.Client(reconnection=False), []
    sio.on("stream_event", lambda data: got.append(data))
    sio.connect(f"http://127.0.0.1:{port}", wait_timeout=10)
    return sio, got


def test_only_the_app_can_send_things_to_the_stream(server):
    overlay, got = listen_alerts(server["ports"]["alerts"])
    intruder = socketio.Client(reconnection=False)
    app = socketio.Client(reconnection=False)
    try:
        intruder.connect(f"http://127.0.0.1:{server['ports']['multichat']}", wait_timeout=10)
        intruder.emit("test_stream_event", {"type": "donation", "username": "intruso", "amount": 999})
        time.sleep(1)
        assert not any(e.get("username") == "intruso" for e in got)
        app.connect(f"http://127.0.0.1:{server['ports']['multichat']}", auth={"token": TOKEN}, wait_timeout=10)
        app.emit("test_stream_event", {"type": "sub", "username": "laapp"})
        deadline = time.time() + 5
        while time.time() < deadline and not any(e.get("username") == "laapp" for e in got):
            time.sleep(0.05)
        assert any(e.get("username") == "laapp" for e in got)
    finally:
        for c in (overlay, intruder, app):
            c.disconnect()


def test_other_websites_cannot_open_a_socket(server):
    sio = socketio.Client(reconnection=False)
    with pytest.raises(socketio.exceptions.ConnectionError):
        sio.connect(f"http://127.0.0.1:{server['ports']['multichat']}", wait_timeout=5,
                    headers={"Origin": "https://sitio-cualquiera.com"}, transports=["websocket"])
    sio.disconnect()


def test_two_tools_on_the_same_port_stop_the_server(tmp_path):
    backend_dir = tmp_path / "backend"
    copy_backend(backend_dir)
    port = free_ports(1)[0]
    proc = start(backend_dir, {**EMPTY_ACCOUNTS, "ports": {"multichat": port, "alerts": port}})
    try:
        out, _ = proc.communicate(timeout=30)
    finally:
        proc.kill()
    assert proc.returncode == 1
    assert "tienen el mismo puerto" in out


def test_single_character_overlay_can_claim_its_character(server):
    # N-15: el overlay de un personaje (sin token) avisa que lo muestra él; el general lo escucha
    port = server["ports"]["aichar"]
    general, single, got = socketio.Client(reconnection=False), socketio.Client(reconnection=False), []
    general.on("aichar_claim", lambda data: got.append(data))
    try:
        general.connect(f"http://127.0.0.1:{port}", wait_timeout=10)
        single.connect(f"http://127.0.0.1:{port}", wait_timeout=10)
        single.emit("aichar_claim", {"char": "pato"})
        deadline = time.time() + 5
        while time.time() < deadline and not got:
            time.sleep(0.05)
        assert got and got[0]["char"] == "pato"
    finally:
        general.disconnect()
        single.disconnect()


def test_kick_by_the_official_relay_reaches_chat_and_alerts(tmp_path):
    # El relay falso manda un mensaje de chat y un follow con el formato de la API oficial de Kick
    relay = subprocess.Popen(["node", os.path.join(ROOT, "tests", "fixtures", "fake_relay.js")],
                             env={**os.environ, "WS_PATH": os.path.join(BACKEND, "node_modules", "ws")},
                             stdout=subprocess.PIPE, text=True)
    try:
        relay_port = int(relay.stdout.readline())
        backend_dir = tmp_path / "backend"
        copy_backend(backend_dir)
        ports = dict(zip(TOOLS, free_ports(len(TOOLS))))
        got = {"chat": [], "alerts": [], "status": []}
        sio = socketio.Client(reconnection=False)
        sio.on("chat_message", lambda d: got["chat"].append(d))
        sio.on("stream_event", lambda d: got["alerts"].append(d))
        sio.on("platform_status", lambda d: got["status"].append(d))
        proc = start(backend_dir, {**EMPTY_ACCOUNTS, "ports": ports}, {
            "KICK_RELAY_URL": f"http://127.0.0.1:{relay_port}", "KICK_RELAY_SESSION": "sesion-de-prueba-0123456789"})
        try:
            ok, lines = wait_for_line(proc, "Servidor corriendo")
            assert ok, "".join(lines)
            sio.connect(f"http://127.0.0.1:{ports['multichat']}", auth={"token": TOKEN}, wait_timeout=10)
            deadline = time.time() + 10
            while time.time() < deadline and not (got["chat"] and got["alerts"]):
                time.sleep(0.05)
            msg = next(m for m in got["chat"] if m.get("message") == "hola desde la API oficial")
            assert msg["username"] == "viewer_oficial" and msg["color"] == "#C8412B" and msg["platform"] == "kick"
            assert any(a.get("type") == "follow" and a.get("username") == "nuevo_seguidor" for a in got["alerts"])
            assert any(st.get("kick") is True and st.get("kickUserId") == 77 for st in got["status"])
            assert "Conectando por el relay oficial" in "".join(lines)
        finally:
            sio.disconnect()
            proc.terminate()
            proc.wait(5)
    finally:
        relay.kill()
