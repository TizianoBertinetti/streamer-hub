"""Prueba de humo de backend/server.js: arranca el servidor Node de verdad (sin cuentas, así no
sale a internet) sobre una copia del backend y revisa cada puerto, la API y Socket.IO."""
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


def start(backend_dir, config):
    (backend_dir / "config.json").write_text(json.dumps(config), encoding="utf-8")
    env = {**os.environ, "NODE_PATH": os.path.join(BACKEND, "node_modules")}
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
                                 headers={"Content-Type": "application/json"})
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


def post_config(port, data, origin=None):
    headers = {"Content-Type": "application/json"}
    if origin:
        headers["Origin"] = origin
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
    # Los overlays del propio servidor sí pueden
    own = f"http://127.0.0.1:{server['ports']['alerts']}"
    assert post_config(port, {"mentionKeyword": "overlay"}, origin=own) == 200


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
