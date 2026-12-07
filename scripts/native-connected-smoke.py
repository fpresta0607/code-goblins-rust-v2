#!/usr/bin/env python3
"""Linux installed native WebView and real Herdr continuity qualification."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

SPEC = importlib.util.spec_from_file_location("herdr_smoke", Path(__file__).with_name("live-herdr-smoke.py"))
HERDR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(HERDR)


def window_for(client):
    result = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--all", "--pid", str(client.pid),
         "--name", "^(Code Goblins|Goblins . Home)$"],
        capture_output=True, text=True, timeout=5,
    )
    windows = result.stdout.split()
    return windows[-1] if result.returncode == 0 and windows else None


def capture(client, output):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        if client.poll() is not None:
            raise RuntimeError("native client exited before connected Home appeared")
        window = window_for(client)
        if window:
            subprocess.run(["xdotool", "windowactivate", "--sync", window], check=True, timeout=5)
            time.sleep(2)
            subprocess.run(["import", "-window", window, str(output)], check=True, timeout=10)
            colors = int(subprocess.check_output(["identify", "-format", "%k", str(output)], text=True, timeout=5))
            info = subprocess.check_output(["xwininfo", "-id", window], text=True, timeout=5)
            if colors > 48 and "Map State: IsViewable" in info:
                return window
        time.sleep(0.5)
    raise RuntimeError("no mapped nonblank connected native window")


def close_view(client, window):
    subprocess.run(["xdotool", "windowactivate", "--sync", window], check=True, timeout=5)
    subprocess.run(["xdotool", "key", "--clearmodifiers", "alt+F4"], check=True, timeout=5)
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if client.poll() is not None or not window_for(client):
            return
        time.sleep(0.2)
    raise RuntimeError("native client did not close its view")


def verify_identity(state, project, cli, terminal, expected):
    assert json.loads((state / "connection.json").read_text()) == expected, "native client changed controller identity"
    record = cli("session", "status", "live-terminal")
    session = record.get("session", record)
    assert session["address"] == terminal["address"], "native client changed terminal identity"
    assert session["launch_state"] == "running", "native close interrupted the real terminal"
    assert (project / "launches").read_text().splitlines() == ["started"], "native client duplicated terminal launch"
    assert "herdr-ready" in json.dumps(cli("session", "read", "live-terminal"))


def exercise(shell, state, project, cli, terminal, screenshot):
    expected = json.loads((state / "connection.json").read_text())
    env = dict(os.environ, GOBLINS_STATE_DIR=str(state),
               WEBKIT_DISABLE_COMPOSITING_MODE="1", LIBGL_ALWAYS_SOFTWARE="1")
    for attempt in range(2):
        with (state / f"native-client-{attempt}.log").open("w") as log:
            client = subprocess.Popen([shell], env=env, stdout=log, stderr=log)
            try:
                output = screenshot if attempt == 0 else screenshot.with_name("goblins-native-reconnected.png")
                window = capture(client, output)
                verify_identity(state, project, cli, terminal, expected)
                close_view(client, window)
                verify_identity(state, project, cli, terminal, expected)
            finally:
                if client.poll() is None:
                    client.terminate()
                    client.wait(timeout=10)
        print(f"Native window {attempt+1}: visible capture, closed view, same live engine and terminal.", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("shell", "goblinsd", "herdr", "ui-dist", "screenshot"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    for path in (args.shell, args.goblinsd, args.herdr):
        assert path.is_absolute() and path.is_file() and os.access(path, os.X_OK), "installed executable required"
    assert (args.ui_dist / "index.html").is_file()
    args.screenshot.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="goblins-native-connected-") as directory:
        root = Path(directory).resolve()
        with (root / "window-manager.log").open("w") as log:
            wm = subprocess.Popen(["openbox", "--sm-disable"], stdout=log, stderr=log)
            try:
                HERDR.smoke(args.goblinsd, args.herdr, root, ui_dist=args.ui_dist,
                            observe=lambda state, project, cli, terminal:
                            exercise(args.shell, state, project, cli, terminal, args.screenshot))
            finally:
                wm.terminate()
                wm.wait(timeout=10)


if __name__ == "__main__":
    main()
