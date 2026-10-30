#!/usr/bin/env python3
"""End-to-end tests against the real Rust binary. Standard library only.

Run: python3 tests/integration.py
Optional real npm cache test: python3 tests/integration.py --npm
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]


def run(command, cwd=None, check=True):
    result = subprocess.run(command, cwd=cwd, text=True, capture_output=True)
    if check and result.returncode:
        raise AssertionError(f"{command}: {result.stdout}\n{result.stderr}")
    return result.stdout.strip()


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class Hub:
    def __init__(self, binary, data, port, preview_port, log):
        self.binary, self.data, self.port, self.preview_port = binary, data, port, preview_port
        self.log = open(log, "ab")
        self.process = None
        self.session = None
        self.start()

    def start(self):
        self.process = subprocess.Popen([str(self.binary), "--host", "127.0.0.1", "--port", str(self.port), "--preview-port", str(self.preview_port), "--data", str(self.data), "--no-browser"], stdout=self.log, stderr=subprocess.STDOUT)
        deadline = time.time() + 15
        while time.time() < deadline:
            try:
                status, body, _ = self.request("/api/health")
                if status == 200:
                    status, body, _ = self.request("/")
                    match = re.search(rb"window.__LABS_BOOT__ = (.*?);</script>", body)
                    assert match, "bootstrap missing"
                    self.session = json.loads(match.group(1))["session"]
                    return
            except (OSError, urllib.error.URLError):
                pass
            if self.process.poll() is not None:
                raise AssertionError(f"hub exited: {self.process.returncode}")
            time.sleep(.08)
        raise AssertionError("hub did not start")

    def request(self, path, body=None, method=None, auth=True, port=None, headers=None):
        headers = dict(headers or {})
        if auth and self.session:
            headers["X-Labs-Session"] = self.session
        data = None
        if body is not None:
            data = json.dumps(body).encode()
            headers["Content-Type"] = "application/json"
        request = urllib.request.Request(f"http://127.0.0.1:{port or self.port}{path}", data=data, method=method, headers=headers)
        try:
            with urllib.request.urlopen(request, timeout=15) as response:
                return response.status, response.read(), dict(response.headers)
        except urllib.error.HTTPError as error:
            return error.code, error.read(), dict(error.headers)

    def api(self, path, body=None, method=None, ok=True):
        status, raw, _ = self.request(path, body, method)
        value = json.loads(raw)
        if ok:
            assert status == 200, (path, status, value)
        else:
            assert status >= 400, (path, status, value)
        return value

    def state(self):
        return self.api("/api/state")

    def instance(self, instance_id):
        for project in self.state()["projects"]:
            for instance in project["instances"]:
                if instance["id"] == instance_id:
                    return instance
        raise AssertionError("instance missing")

    def wait_status(self, instance_id, status, timeout=45):
        deadline = time.time() + timeout
        while time.time() < timeout + deadline:
            value = self.instance(instance_id)
            if value["runtime"]["status"] == status:
                return value
            if value["runtime"]["status"] == "error" and status != "error":
                raise AssertionError(value["runtime"])
            time.sleep(.1)
        raise AssertionError(f"timeout waiting for {status}: {self.instance(instance_id)}")

    def add_local(self, path):
        result = self.api("/api/projects/local", {"path": str(path)})
        project = result["project"]
        return project["id"], next(i["id"] for p in self.state()["projects"] if p["id"] == project["id"] for i in p["instances"] if i["primary"])

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
            try:
                self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        self.process = None

    def close(self):
        self.stop()
        self.log.close()


def preview(hub, instance_id, path="/", **kwargs):
    return hub.request(f"/preview/{instance_id}{path}", port=hub.preview_port, auth=False, **kwargs)


def write(path, content):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def git_fixture(root):
    bare, seed, work = root / "origin.git", root / "seed", root / "work"
    run(["git", "init", "--bare", "--initial-branch=main", str(bare)])
    run(["git", "init", "--initial-branch=main", str(seed)])
    for key, value in [("user.name", "Labs Test"), ("user.email", "labs@example.invalid")]:
        run(["git", "config", key, value], cwd=seed)
    write(seed / "index.html", "<h1>version one</h1>")
    run(["git", "add", "."], cwd=seed)
    run(["git", "commit", "-qm", "first version"], cwd=seed)
    run(["git", "remote", "add", "origin", str(bare)], cwd=seed)
    run(["git", "push", "-qu", "origin", "main"], cwd=seed)
    run(["git", "checkout", "-qb", "feature"], cwd=seed)
    write(seed / "index.html", "<h1>version two</h1>")
    run(["git", "commit", "-qam", "second version"], cwd=seed)
    run(["git", "push", "-qu", "origin", "feature"], cwd=seed)
    run(["git", "checkout", "-q", "main"], cwd=seed)
    run(["git", "clone", "-q", str(bare), str(work)])
    return work


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=os.environ.get("LABS_BIN", str(ROOT / "target/debug/labs-hub")))
    parser.add_argument("--npm", action="store_true", help="also test real shared npm installation (needs registry access)")
    args = parser.parse_args()
    binary = Path(args.binary).resolve()
    assert binary.exists(), f"Build the binary first: {binary}"
    workspace = ROOT / ".test-work"
    workspace.mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="run-", dir=workspace))
    port, preview_port = free_port(), free_port()
    hub = Hub(binary, root / "data", port, preview_port, root / "hub.log")
    passed = []
    try:
        assert hub.request("/api/state", auth=False)[0] == 401
        assert hub.request("/", headers={"Host": "evil.example"})[0] == 403
        assert hub.request("/api/settings", {}, headers={"Origin": "https://evil.example"})[0] == 403
        settings = hub.state()["settings"]
        settings.update(autoPreview=False, maxRunning=4, autoImport=False)
        hub.api("/api/settings", {"settings": settings})
        assert "token" not in json.dumps(hub.state()).lower() or not hub.state()["tokenSet"]
        passed.append("session authentication, Host/Origin checks, settings")

        # The UI is embedded at compile time. Compare its fingerprint with the
        # checkout so this test also catches accidentally testing a stale exe.
        state = hub.state()
        payload = f'{state["version"]}\nlabs-hub\n'.encode()
        for name in ["index.html", "style.css", "app.js", "icons.js", "assets/favicon.svg"]:
            payload += (ROOT / "ui" / name).read_bytes() + b"\n"
        build = hashlib.sha256(payload).hexdigest()[:12]
        assert state["build"] == build, "Stale executable: rebuild before testing the embedded UI"
        health = json.loads(hub.request("/api/health", auth=False)[1])
        assert health["version"] == state["version"] and health["build"] == build
        status, body, headers = hub.request("/")
        assert status == 200 and b"__BUILD__" not in body
        assert headers["Cache-Control"] == "no-store" and headers["X-Labs-Build"] == build
        for path in ["/assets/style.css", "/assets/app.js", "/assets/icons.js", "/favicon.svg"]:
            status, body, headers = hub.request(f"{path}?v={build}")
            assert status == 200 and body
            assert headers["Cache-Control"] == "no-store, must-revalidate"
            assert headers["X-Labs-Build"] == build
            assert f'{path}?v={build}'.encode() in hub.request("/")[1]
            status, empty, head_headers = hub.request(path, method="HEAD")
            assert status == 200 and not empty and head_headers["X-Labs-Build"] == build
            if path == "/assets/style.css":
                assert b"color-scheme:dark" in body and b"--bg:#0b0d0f" in body
        app_js = hub.request("/assets/app.js")[1]
        styles = hub.request("/assets/style.css")[1]
        assert all(marker in app_js for marker in [b"preview-loading", b"preview-fallback", b"data-card-logs", b"pane-retry", b"if (!logs)", b"syncError", b"data-sync-project", b"syncProject"])
        assert b".card-preview iframe.loaded" in styles and b".preview-pane iframe.loaded" in styles and b".sync-warning" in styles
        passed.append("embedded UI freshness, preview loading, project/sync recovery, build identity and cache busting")

        static = root / "static"
        write(static / "index.html", '<html><head><script src="/app.js"></script></head><body><h1>static works</h1></body></html>')
        write(static / "app.js", "document.body.dataset.ready = 'yes';")
        static_project, static_id = hub.add_local(static)
        hub.api(f"/api/instances/{static_id}/start", {})
        hub.wait_status(static_id, "running")
        status, body, headers = preview(hub, static_id)
        assert status == 200 and b"static works" in body and b'src="/preview/' in body
        assert "allow-same-origin" in headers["Content-Security-Policy"]
        assert preview(hub, static_id, "/..%2Fdata%2Fconfig.json")[0] == 404
        opener = urllib.request.build_opener(NoRedirect)
        try:
            opener.open(f"http://127.0.0.1:{port}/preview/{static_id}/", timeout=5)
            raise AssertionError("hub preview must redirect to isolated origin")
        except urllib.error.HTTPError as error:
            assert error.code == 302 and f":{preview_port}/preview/" in error.headers["Location"]
        assert hub.request("/api/state", auth=False, port=preview_port)[0] == 404
        hub.api(f"/api/instances/{static_id}/stop", {})
        hub.wait_status(static_id, "stopped")
        assert preview(hub, static_id)[0] == 503
        passed.append("built-in static server, path isolation, cross-origin preview, stop")

        node = root / "node"
        write(node / "package.json", json.dumps({"name": "node-test", "version": "1.0.0", "scripts": {"dev": "node server.js"}}))
        write(node / "server.js", r'''
const http = require('node:http'), fs = require('node:fs'), cp = require('node:child_process'), crypto = require('node:crypto');
const child = cp.spawn(process.execPath, ['-e', 'setInterval(()=>{},1000)'], {stdio:'ignore'});
fs.writeFileSync('child.pid', String(child.pid));
const server = http.createServer((req,res)=>{
  const url = new URL(req.url,'http://local');
  if(url.pathname==='/chunked') { res.setHeader('Content-Type','text/html'); res.write('<html><head><script src="/app.js"></script></head><body>'); res.end('chunked works</body></html>'); }
  else if(url.pathname==='/redirect') { res.writeHead(302,{Location:'/destination'}); res.end(); }
  else if(url.pathname==='/cookie') { res.setHeader('Set-Cookie','test=1; Path=/; HttpOnly'); res.end('ok'); }
  else if(url.pathname==='/api') { res.setHeader('Content-Type','application/json'); res.end(JSON.stringify({query:url.searchParams.get('q'),method:req.method})); }
  else { res.setHeader('Content-Type','text/html'); res.end('<html><head></head><body>node works</body></html>'); }
});
server.on('upgrade',(req,socket)=>{
  if(new URL(req.url,'http://local').pathname!=='/ws') return socket.destroy();
  const accept=crypto.createHash('sha1').update(req.headers['sec-websocket-key']+'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
  socket.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: '+accept+'\r\n\r\n');
  socket.on('data',buffer=>{ const length=buffer[1]&127, mask=buffer.subarray(2,6), payload=Buffer.from(buffer.subarray(6,6+length)); for(let i=0;i<payload.length;i++) payload[i]^=mask[i%4]; socket.write(Buffer.concat([Buffer.from([129,payload.length]),payload])); });
});
server.listen(Number(process.env.PORT),'0.0.0.0');
''')
        node_project, node_id = hub.add_local(node)
        hub.api(f"/api/instances/{node_id}/start", {})
        running = hub.wait_status(node_id, "running")
        child_pid = int((node / "child.pid").read_text())
        assert b"node works" in preview(hub, node_id)[1]
        assert b"chunked works" in preview(hub, node_id, "/chunked")[1]
        assert b'src="/preview/' in preview(hub, node_id, "/chunked")[1]
        assert json.loads(preview(hub, node_id, "/api?q=hello")[1])["query"] == "hello"
        assert json.loads(preview(hub, node_id, "/api", body={"x": 1})[1])["method"] == "POST"
        try:
            opener.open(f"http://127.0.0.1:{preview_port}/preview/{node_id}/redirect", timeout=5)
            raise AssertionError("proxy redirect expected")
        except urllib.error.HTTPError as error:
            assert error.code == 302 and error.headers["Location"] == f"/preview/{node_id}/destination"
        assert f"Path=/preview/{node_id}/;" in preview(hub, node_id, "/cookie")[2]["Set-Cookie"]
        key = base64.b64encode(b"1234567890123456").decode()
        with socket.create_connection(("127.0.0.1", preview_port), timeout=5) as ws:
            ws.sendall((f"GET /preview/{node_id}/ws HTTP/1.1\r\nHost: 127.0.0.1:{preview_port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nOrigin: http://127.0.0.1:{preview_port}\r\n\r\n").encode())
            response = b""
            while b"\r\n\r\n" not in response:
                response += ws.recv(1)
            assert b"101" in response.split(b"\r\n")[0]
            expected = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            assert expected.encode() in response
            mask = b"\x01\x02\x03\x04"; payload = b"ping"
            ws.sendall(bytes([129, 128 | len(payload)]) + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))
            assert ws.recv(2) == bytes([129, 4]) and ws.recv(4) == payload
        hub.api(f"/api/instances/{node_id}/restart", {})
        hub.wait_status(node_id, "running")
        hub.api(f"/api/instances/{node_id}/stop", {})
        hub.wait_status(node_id, "stopped")
        time.sleep(.2)
        with socket.socket() as sock:
            assert sock.connect_ex(("127.0.0.1", running["runtime"]["port"])) != 0
        if os.name != "nt":
            with pytest_raises_process():
                os.kill(child_pid, 0)
        passed.append("Node.js, PORT, proxy query/body/chunked/redirect/cookies, restart, process-tree cleanup, WebSocket")

        work = git_fixture(root)
        git_project, main_id = hub.add_local(work)
        branches = hub.api(f"/api/projects/{git_project}/branches")
        assert "feature" in branches["branches"] and len(branches["commits"]) >= 1
        copy = hub.api(f"/api/projects/{git_project}/instances", {"branch": "feature", "name": "Feature comparison"})["instance"]
        hub.api(f"/api/instances/{main_id}/start", {})
        hub.api(f"/api/instances/{copy['id']}/start", {})
        hub.wait_status(main_id, "running"); hub.wait_status(copy["id"], "running")
        assert b"version one" in preview(hub, main_id)[1]
        assert b"version two" in preview(hub, copy["id"])[1]
        write(work / "unsaved.txt", "keep me")
        error = hub.api(f"/api/projects/{git_project}/checkout", {"branch": "feature"}, ok=False)
        assert "изменения" in error["error"]
        assert (work / "unsaved.txt").read_text() == "keep me"
        (work / "unsaved.txt").unlink()
        hub.api(f"/api/projects/{git_project}/checkout", {"branch": "feature"})
        hub.wait_status(main_id, "stopped")
        hub.api(f"/api/instances/{main_id}/start", {}); hub.wait_status(main_id, "running")
        assert b"version two" in preview(hub, main_id)[1]
        hub.api(f"/api/instances/{copy['id']}", method="DELETE")
        assert not (root / "data/projects" / git_project / copy["id"]).exists()
        passed.append("real Git worktrees, independent servers, branch checkout, dirty-work protection")

        hub.stop()
        for project_id, instance_id in [(static_project, static_id), (node_project, node_id), (git_project, main_id)]:
            with socket.socket() as sock:
                assert sock.connect_ex(("127.0.0.1", port)) != 0
        hub.start()
        assert len(hub.state()["projects"]) == 3
        assert hub.instance(main_id)["branch"] == "feature"
        passed.append("configuration persistence and clean hub shutdown/restart")

        if args.npm:
            base = root / "npm-base"
            write(base / "package.json", json.dumps({"name": "shared-test", "version": "1.0.0", "scripts": {"dev": "node server.js"}, "dependencies": {"is-number": "7.0.0"}}))
            run(["npm", "install", "--package-lock-only", "--ignore-scripts", "--no-audit", "--no-fund"], cwd=base)
            write(base / "server.js", "require('node:http').createServer((q,s)=>s.end('shared:'+require('is-number')(7))).listen(Number(process.env.PORT),'0.0.0.0')")
            ids = []
            for name in ["npm-a", "npm-b"]:
                directory = root / name
                shutil.copytree(base, directory)
                project_id, instance_id = hub.add_local(directory)
                ids.append((directory, instance_id))
            for directory, instance_id in ids:
                hub.api(f"/api/instances/{instance_id}/start", {})
            for directory, instance_id in ids:
                hub.wait_status(instance_id, "running", timeout=120)
                assert b"shared:true" in preview(hub, instance_id)[1]
                assert hub.instance(instance_id)["runtime"]["shared"]
            assert (ids[0][0] / "node_modules").resolve() == (ids[1][0] / "node_modules").resolve()
            assert len(list((root / "data/shared/node").iterdir())) == 1
            for directory, instance_id in ids:
                hub.api(f"/api/instances/{instance_id}/stop", {}); hub.wait_status(instance_id, "stopped")
            passed.append("real npm install, identical node_modules reused across two projects")

        hub.api(f"/api/projects/{static_project}", method="DELETE")
        assert (static / "index.html").exists()
        assert static_project not in [p["id"] for p in hub.state()["projects"]]
        passed.append("project removal preserves all source files")
        print(f"PASS: {len(passed)} integration groups")
        for item in passed:
            print(f"  ✓ {item}")
    except Exception:
        print(f"FAILED. Logs: {root / 'hub.log'}", file=sys.stderr)
        print((root / "hub.log").read_text(errors="replace")[-5000:], file=sys.stderr)
        raise
    finally:
        hub.close()
        if sys.exc_info()[0] is None:
            shutil.rmtree(root, ignore_errors=True)


class pytest_raises_process:
    def __enter__(self): return self
    def __exit__(self, kind, value, traceback):
        assert kind is ProcessLookupError, f"child process still alive: {kind}"
        return True


if __name__ == "__main__":
    main()
