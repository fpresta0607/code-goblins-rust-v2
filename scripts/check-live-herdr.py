#!/usr/bin/env python3
"""Exercise the actual pinned Herdr binary and compiled Goblins controller.

No model, subscription account, cloud sandbox or provider credentials are used.
Run only with a trusted hc binary and a compiled goblinsd from this checkout.
All state, project files and commands are disposable, and the Herdr socket is
derived from the private test installation. Never run hc server stop against
an inherited or default session.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

VERSION = "0.1.23"
SESSION = "goblins-live-smoke"
JOB = "live-restart-test"

def until(description, check, seconds=90):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.25)
    raise AssertionError(f"Timed out: {description}")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--goblinsd", required=True, type=Path)
    parser.add_argument("--hc", required=True, type=Path)
    parser.add_argument("--ui-dist", required=True, type=Path)
    args = parser.parse_args()
    daemon = args.goblinsd.resolve(strict=True)
    hc = args.hc.resolve(strict=True)
    ui = args.ui_dist.resolve(strict=True)
    if not (ui / "index.html").is_file():
        raise ValueError("UI build is missing")
    version = subprocess.check_output([str(hc), "--version"], text=True, timeout=10).strip()
    if version != f"hc {VERSION}":
        raise ValueError(f"Expected hc {VERSION}, got {version!r}")

    with tempfile.TemporaryDirectory(prefix="goblins-live-herdr-") as temp:
        root = Path(temp).resolve()
        state = root / "state"
        project = root / "project"
        for directory in (state, project, root / "home", root / "config", root / "runtime"):
            directory.mkdir(mode=0o700)
        policy = root / "policy.json"
        policy.write_text(json.dumps({
            "host_memory_reserve_bytes": 0, "host_memory_reserve_percent": 0,
            "disk_floor_bytes": 0, "max_concurrent_jobs": 1,
        }))
        resources = root / "resources.json"
        resources.write_text(json.dumps({
            "memory_bytes": 64 * 1024**2, "cpu_slots": 1,
            "disk_bytes": 16 * 1024**2, "max_processes": 16,
            "enforcement": "admission_only",
        }))
        worker = project / "worker.py"
        worker.write_text(
            "import os,time\nfrom pathlib import Path\n"
            "with Path('invocations').open('a') as f: f.write(str(os.getpid())+'\\n')\n"
            "print('GOBLINS_REAL_PTY_STARTED',flush=True)\n"
            "deadline=time.monotonic()+180\n"
            "while not Path('release').exists():\n"
            "    if time.monotonic()>deadline: raise SystemExit(73)\n"
            "    time.sleep(.1)\n"
            "print('GOBLINS_REAL_PTY_FINISHED',flush=True)\n"
        )
        # Construct a minimal child environment, excluding ambient login tokens.
        env = {
            "PATH": os.defpath + ":/usr/local/bin",
            "HOME": str(root / "home"),
            "USER": os.environ.get("USER", "runner"),
            "LOGNAME": os.environ.get("LOGNAME", "runner"),
            "LANG": "C.UTF-8", "SHELL": "/bin/sh", "TERM": "xterm-256color",
            "XDG_CONFIG_HOME": str(root / "config"),
            "XDG_RUNTIME_DIR": str(root / "runtime"),
            "XDG_STATE_HOME": str(state / "herdr"),
            "HC_SESSION": SESSION,
        }
        digest = hashlib.sha256(os.fsencode(state) + b"\0" + SESSION.encode()).hexdigest()[:32]
        socket = Path(f"/tmp/goblins-hc-{os.geteuid()}") / f"{digest}.sock"
        connection_file = state / "connection.json"
        proc = None
        connection = None

        def cli(*words):
            result = subprocess.run(
                [str(daemon), "--state-dir", str(state), *words],
                env=env, capture_output=True, text=True, timeout=25,
            )
            if result.returncode:
                raise RuntimeError(f"CLI {' '.join(words[:2])}: {result.stderr.strip()}")
            return json.loads(result.stdout)

        def request(route, authenticated=True):
            headers = {}
            if authenticated:
                headers["X-Goblins-Token"] = connection["instance"]
            req = urllib.request.Request(f"http://{connection['address']}{route}", headers=headers)
            with urllib.request.urlopen(req, timeout=8) as response:
                return response.read()

        def start():
            nonlocal proc, connection
            assert proc is None
            with (root / "daemon.log").open("ab") as log:
                proc = subprocess.Popen(
                    [str(daemon), "--state-dir", str(state), "serve",
                     "--hc", str(hc), "--hc-session", SESSION,
                     "--policy", str(policy), "--ui-dist", str(ui)],
                    env=env, stdout=log, stderr=log, stdin=subprocess.DEVNULL,
                )
            def ready():
                if proc.poll() is not None:
                    raise RuntimeError(f"Controller exited early: {proc.returncode}")
                if not connection_file.is_file():
                    return None
                try:
                    data = json.loads(connection_file.read_text())
                    if data["pid"] == proc.pid and data["address"].startswith("127.0.0.1:"):
                        return data
                except (OSError, json.JSONDecodeError):
                    pass
                return None
            connection = until("controller connection", ready, 30)
            assert json.loads(request("/v2/health", False))["status"] == "ready"
            assert b"goblins-instance" in request("/", False)
            # Check the protected resource endpoint actually rejects missing token.
            try:
                request("/v2/resources", False)
            except urllib.error.HTTPError as exc:
                assert exc.code == 403
            else:
                raise AssertionError("unauthenticated resource API was accepted")

        def stop():
            nonlocal proc
            if proc is not None:
                proc.terminate()
                try:
                    proc.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=5)
                    raise AssertionError("controller did not stop gracefully")
                finally:
                    proc = None

        start_words = [
            "session", "start", "--id", JOB, "--cwd", str(project),
            "--resources", str(resources), "--", sys.executable, str(worker),
        ]

        def running():
            s = cli("session", "status", JOB)["session"]
            if s["launch_state"] == "running" and s["terminal"]["pid"]:
                return s
            if s["launch_state"] in {"finished", "uncertain"}:
                raise AssertionError(f"unexpected session state: {s['launch_state']}")
            return None

        def snapshot():
            return cli("session", "read", JOB, "--lines", "50")["text"]

        try:
            start()
            cli("project", "add", "--id", "smoke", "--name", "Live Herdr smoke", "--cwd", str(project))
            cli(*start_words)
            first = until("real Herdr process starts", running)
            until("real terminal output", lambda: "GOBLINS_REAL_PTY_STARTED" in snapshot())
            before = json.loads(request("/v2/resources"))
            assert before["active_jobs"] == 1
            assert before["budget"]["memory_reserved_bytes"] >= 64 * 1024**2
            assert before["snapshot"]["total_memory_bytes"] > 0
            old_instance = connection["instance"]
            identity = (first["core_id"], first["address"], first["terminal"]["pid"])
            assert all(identity), "incomplete Herdr identity"
            stop()
            assert not connection_file.exists(), "stale connection after shutdown"
            start()
            assert connection["instance"] != old_instance
            second = until("same Herdr process after controller restart", running)
            assert (second["core_id"], second["address"], second["terminal"]["pid"]) == identity
            cli(*start_words)
            assert len((project / "invocations").read_text().splitlines()) == 1
            assert "GOBLINS_REAL_PTY_STARTED" in snapshot()
            (project / "release").touch()
            def retired():
                s = cli("session", "status", JOB)["session"]
                return s if s["launch_state"] == "finished" else None
            finished = until("job exit and resource release", retired)
            assert finished["terminal"]["exit_code"] == 0
            assert finished["verification"] == "not_run"
            assert not finished["reservation_held"]
            assert json.loads(request("/v2/resources"))["active_jobs"] == 0
            print("PASS: real Herdr 0.1.23, compiled Goblins controller and UI bootstrap")
            print("PASS: protected resource API, real resource reservation and PTY output")
            print("PASS: same core/address/PID and exactly one launch across restart")
            print("PASS: process exit releases reservation without claiming verification")
        except Exception:
            print((root / "daemon.log").read_text(errors="replace")[-8000:], file=sys.stderr)
            raise
        finally:
            (project / "release").touch()
            try:
                stop()
            finally:
                # Only use the exact socket derived from this temporary state.
                if socket.exists():
                    subprocess.run(
                        [str(hc), "server", "stop"],
                        env={**env, "HC_SOCKET": str(socket)},
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                        timeout=15, check=False,
                    )

if __name__ == "__main__":
    main()
