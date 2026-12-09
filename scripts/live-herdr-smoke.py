#!/usr/bin/env python3
"""Verify restart and output recovery using a real, isolated Herdr Core."""
import argparse
import hashlib
import http.client
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def wait_for(description, read, timeout=30):
    deadline = time.monotonic() + timeout
    last_error = ""
    while time.monotonic() < deadline:
        try:
            value = read()
            if value:
                print(f"Confirmed {description}", flush=True)
                return value
        except RuntimeError as error:
            last_error = str(error)
        time.sleep(0.2)
    raise RuntimeError(f"Timed out waiting for {description}. {last_error}")


def smoke(binary, herdr, root, install_root=None):
    state, project = root / "state", root / "project"
    project.mkdir()
    session = "v2-qualification"
    endpoint = hashlib.sha256(os.fsencode(state) + b"\0" + session.encode()).hexdigest()[:32]
    socket_path = Path(f"/tmp/goblins-hc-{os.getuid()}/{endpoint}.sock")
    policy = root / "policy.json"
    policy.write_text(json.dumps({
        "host_memory_reserve_bytes": 0, "host_memory_reserve_percent": 0,
        "memory_budget_bytes": 64 * 1024 * 1024, "cpu_slot_budget": 1,
        "max_concurrent_jobs": 1, "disk_floor_bytes": 0, "max_snapshot_age_ms": 5000,
    }))
    resources = root / "request.json"
    resources.write_text(json.dumps({
        "memory_bytes": 1024 * 1024, "cpu_slots": 1, "disk_bytes": 0,
        "max_processes": 8, "enforcement": "admission_only",
    }))
    base = [binary, "--state-dir", state]
    daemon = None
    log = root / "daemon.log"

    def cli(*args):
        result = subprocess.run([*base, *args], capture_output=True, text=True, timeout=10)
        if result.returncode:
            raise RuntimeError(result.stderr.strip())
        return json.loads(result.stdout)

    def boot():
        nonlocal daemon
        if install_root is None:
            argv = [*base, "serve", "--hc", herdr, "--hc-session", session, "--policy", policy]
        else:
            argv = [sys.executable, Path(__file__).with_name("install-development.py"),
                    "--root", install_root, "launch", "--state-dir", state,
                    "--hc", herdr, "--hc-session", session, "--policy", policy]
        with log.open("a") as output:
            daemon = subprocess.Popen(argv, stdout=output, stderr=output)
        wait_for("the controller API", lambda: cli("resources"))
        if install_root is not None:
            record = json.loads((state / "connection.json").read_text())
            host, port = record["address"].rsplit(":", 1)
            assert host == "127.0.0.1", "installed Home must bind only to loopback"
            connection = http.client.HTTPConnection(host, int(port), timeout=10)
            try:
                connection.request("GET", "/")
                response = connection.getresponse()
                assert response.status == 200, "installed Home was not served"
                page = response.read(262144)
                assert b'id="root"' in page, "installed Home was not the web app"
                assert record["instance"].encode() not in page, "installed Home carries the instance token"
            finally:
                connection.close()
            print("Verified installed Home served by selected runtime.", flush=True)

    def stop_controller():
        if daemon is not None and daemon.poll() is None:
            daemon.terminate()
            daemon.wait(timeout=15)

    def status():
        response = cli("session", "status", "live-terminal")
        return response.get("session", response)

    def running():
        record = status()
        if record["launch_state"] == "running" and (project / "launches").exists():
            return record
        if record.get("last_error"):
            raise RuntimeError(record["last_error"])
        return None

    try:
        boot()
        cli("session", "start", "--id", "live-terminal", "--cwd", project, "--resources", resources,
            "--", "/bin/sh", "-c",
            "echo started >> launches; echo herdr-ready; "
            "while [ ! -f release ]; do sleep 0.1; done; echo herdr-finished")
        previous = wait_for("dispatch to real Herdr", running)
        assert previous["address"], "Herdr did not assign a terminal address"
        assert "herdr-ready" in json.dumps(cli("session", "read", "live-terminal"))
        stop_controller()
        boot()
        restored = wait_for("the terminal after controller restart", running)
        assert restored["address"] == previous["address"], "controller changed terminal identity"
        (project / "release").touch()
        wait_for("normal session termination", lambda: status()["launch_state"] == "finished")
        assert (project / "launches").read_text().splitlines() == ["started"], "terminal was launched again"
        assert "herdr-finished" in json.dumps(cli("session", "read", "live-terminal"))
        print("Verified one launch, stable Herdr terminal identity, restart recovery, and retained output.")

        source = project / "source.txt"
        source.write_text("verified fixture\n", encoding="utf-8")
        git = ["git", "-C", project, "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false",
               "-c", "user.name=Goblins qualification", "-c", "user.email=qualification@example.invalid"]
        subprocess.run([*git, "init", "--quiet"], check=True, timeout=10)
        subprocess.run([*git, "add", "--", "source.txt"], check=True, timeout=10)
        subprocess.run([*git, "commit", "--quiet", "-m", "add qualification input"], check=True, timeout=10)
        head = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True, timeout=10).strip()
        cli("project", "add", "--id", "gate-smoke", "--name", "Gate smoke", "--cwd", project)

        gate_file = root / "gate.json"
        environment = "herdr-sha256:" + hashlib.sha256(herdr.read_bytes()).hexdigest()
        gate = {"environment_digest": environment, "resources": json.loads(resources.read_text()),
                "id": "fresh-check", "argv": ["/usr/bin/test", "-s", "source.txt"]}
        gate_file.write_text(json.dumps(gate), encoding="utf-8")
        cli("gate", "run", "gate-smoke", "--file", gate_file)
        wait_for("a fresh gate receipt", lambda: cli("gate", "status", "gate-smoke", "fresh-check")["gate"]["status"] == "passed")
        receipt = cli("gate", "status", "gate-smoke", "fresh-check")["gate"]
        assert receipt["head"] == head and receipt["verified_fingerprint"] == receipt["input"]["digest"]
        assert receipt["environment_digest"] == environment and receipt["command"] == gate["argv"]

        gate_home = state / "gates" / "gate-smoke" / "home"
        started, finish = gate_home / "gate-started", gate_home / "gate-finish"
        gate.update(id="stale-check", argv=["/bin/sh", "-c",
                    'touch "$HOME/gate-started"; while [ ! -f "$HOME/gate-finish" ]; do sleep 0.1; done; test -s source.txt'])
        gate_file.write_text(json.dumps(gate), encoding="utf-8")
        cli("gate", "run", "gate-smoke", "--file", gate_file)
        wait_for("the verification command to start", started.exists)

        other_project = root / "other-project"
        subprocess.run(["git", "clone", "--quiet", "--no-hardlinks", project, other_project], check=True, timeout=10)
        cli("project", "add", "--id", "queued-gate-smoke", "--name", "Queued gate smoke", "--cwd", other_project)
        ran = state / "gates" / "queued-gate-smoke" / "home" / "queued-gate-ran"
        queued_gate = {**gate, "id": "queued-check", "argv": ["/bin/sh", "-c", 'touch "$HOME/queued-gate-ran"']}
        gate_file.write_text(json.dumps(queued_gate), encoding="utf-8")
        queued_session = cli("gate", "run", "queued-gate-smoke", "--file", gate_file)["gate"]["session_id"]

        def blocked_by_capacity():
            record = cli("session", "status", queued_session)["session"]
            return record["launch_state"] == "queued" and any(
                reason["code"] == "concurrency" and reason["available"] == 0
                for reason in record["queue_reasons"]
            )

        wait_for("the second gate to wait for capacity",
                 blocked_by_capacity)
        assert not ran.exists(), "the second gate ran before the first released capacity"

        source.write_text("changed during verification\n", encoding="utf-8")
        finish.touch()
        wait_for("a changed verification input to be rejected",
                 lambda: cli("gate", "status", "gate-smoke", "stale-check")["gate"]["status"] == "stale")
        stale = cli("gate", "status", "gate-smoke", "stale-check")["gate"]
        assert stale["verified_fingerprint"] is None
        print("Verified live gate receipts bind the command, environment and Git HEAD, and reject changed content.")
        wait_for("the queued gate to pass after capacity was released",
                 lambda: cli("gate", "status", "queued-gate-smoke", "queued-check")["gate"]["status"] == "passed")
        assert ran.exists()
        print("Verified two projects share one verification slot and the queued command starts after capacity is released.")

        stop_controller()
        os.chmod(root, 0o700)
        snapshot = root / "private-recovery-snapshot"
        tool = Path(__file__).with_name("state-snapshot.py")
        subprocess.run([sys.executable, tool, "create", "--state-dir", state,
                        "--output", snapshot], check=True, timeout=30)
        subprocess.run([sys.executable, tool, "verify", "--snapshot", snapshot],
                       check=True, timeout=30)

    except Exception:
        for diagnostic in (log, *state.glob("herdr/herdr-core/*/core.log")):
            if diagnostic.is_file():
                print(diagnostic.read_text(), flush=True)
        raise
    finally:
        try:
            stop_controller()
        finally:
            if socket_path.is_socket():
                env = dict(os.environ, HC_SOCKET=str(socket_path), XDG_STATE_HOME=str(state / "herdr"))
                subprocess.run([herdr, "server", "stop"], env=env, check=True, timeout=15)
                wait_for("isolated Herdr shutdown", lambda: not socket_path.is_socket(), timeout=15)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--goblinsd", type=Path, required=True)
    parser.add_argument("--herdr", type=Path, required=True)
    parser.add_argument("--install-root", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="goblins-real-herdr-") as directory:
        smoke(args.goblinsd.resolve(), args.herdr.resolve(), Path(directory).resolve(),
              args.install_root.resolve() if args.install_root else None)
