import json
import os
import subprocess
import sys
import time
from http.client import HTTPConnection
from pathlib import Path
from uuid import UUID

import dbus
import dbus.service
import pyatspi
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

DRAFT = "Keep this native draft"
IDLE = "0 turns, 0 messages waiting, 0 jobs running and 0 queued"
STOP = "Stop engine"
RESTART = "Restart controller"

PROVIDER = """#!/usr/bin/python3
import json
import os
import select
from pathlib import Path

print(json.dumps({"type": "thread.started", "thread_id": "native-thread"}), flush=True)
if Path("release-turn").exists():
    gate = os.open("release-turn", os.O_RDWR)
    Path("turn-running").touch()
    if not select.select([gate], [], [], 90)[0]:
        raise TimeoutError("fixture turn was not released")
    os.read(gate, 1)
print(json.dumps({"type": "item.completed", "item": {"type": "agent_message", "text": "Fixture finished"}}))
print(json.dumps({"type": "turn.completed", "usage": {"input_tokens": 1, "output_tokens": 1}}))
"""


def wait_for(description, observe):
    deadline = time.monotonic() + 45
    context = GLib.MainContext.default()
    timer = GLib.timeout_add(100, lambda: True)
    try:
        while time.monotonic() < deadline:
            if value := observe():
                return value
            context.iteration(True)
        raise TimeoutError(description)
    finally:
        GLib.source_remove(timer)


def request(engine, path, body=None):
    host, port = engine["address"].rsplit(":", 1)
    assert host == "127.0.0.1"
    connection = HTTPConnection(host, int(port), timeout=10)
    try:
        headers = {"X-Goblins-Token": engine["instance"], "Content-Type": "application/json",
                   "Origin": f"http://{host}:{port}"}
        connection.request("GET" if body is None else "POST", "/v2/" + path,
                           None if body is None else json.dumps(body), headers)
        response = connection.getresponse()
        assert 200 <= response.status < 300, f"{path} returned {response.status}"
        return json.load(response)
    finally:
        connection.close()


def prepare_chat(engine, project):
    provider = project / "provider"
    provider.write_text(PROVIDER)
    provider.chmod(0o700)
    request(engine, "projects", {"id": "native", "name": "Native", "cwd": str(project)})
    catalog = request(engine, "catalog")
    document = catalog["document"]
    profile = next(item for item in document["harnesses"] if item["id"] == "codex")
    profile.update(executable=str(provider), project_roots=[str(project)])
    login = next(item for item in document["auth_profiles"] if item["id"] == "codex-login")
    login["readiness"] = "declared_ready"
    request(engine, "catalog", {"expected_revision": catalog["revision"], "document": document})
    request(engine, "chats", {"id": "native-chat", "project_id": "native",
                              "selection": {"mode": "explicit", "profile_id": "codex"},
                              "resources": {"memory_bytes": 16777216, "disk_bytes": 1048576}})
    request(engine, "portfolio/ceo", {"project_id": "native", "chat_id": "native-chat"})
    request(engine, "chats/native-chat/turns", {"id": "first", "text": "Open Home"})
    wait_for("first fixture turn to finish", lambda: completed(engine, "first"))


def completed(engine, turn):
    latest = request(engine, "chats/native-chat")["chat"]["turns"][-1]
    assert latest["id"] == turn and latest["state"] in ("queued", "running", "completed"), latest["state"]
    return latest["state"] == "completed"


class Tray(dbus.service.Object):
    def __init__(self, bus):
        self.menu = None
        self.bus = bus
        name = dbus.service.BusName("org.kde.StatusNotifierWatcher", bus=bus, do_not_queue=True)
        super().__init__(name, "/StatusNotifierWatcher")

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {"IsStatusNotifierHostRegistered": True, "ProtocolVersion": dbus.Int32(0)}

    @dbus.service.method("org.kde.StatusNotifierWatcher", in_signature="s", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, path, sender):
        item = self.bus.get_object(sender, path)
        menu_path = item.Get("org.kde.StatusNotifierItem", "Menu", dbus_interface=dbus.PROPERTIES_IFACE)
        self.menu = dbus.Interface(self.bus.get_object(sender, menu_path), "com.canonical.dbusmenu")

    def items(self):
        _, (_, _, children) = self.menu.GetLayout(0, 1, ["label", "enabled"])
        return {props["label"].replace("_", ""): key for key, props, _ in children
                if "label" in props and props.get("enabled", True)}

    def click(self, label):
        items = self.items()
        assert label in items, f"Missing {label} in tray: {list(items)}"
        self.menu.Event(items[label], "clicked", dbus.Int32(0), dbus.UInt32(0))


def home(app, previous=None):
    def is_composer(node):
        return node.name == "Tell the CEO what to build" and node.getState().contains(pyatspi.STATE_EDITABLE)

    def current():
        field = pyatspi.findDescendant(app, lambda node: is_composer(node)
                                       or (node.name == "What's new" and node.getRole() == pyatspi.ROLE_DIALOG))
        if field:
            document = pyatspi.findAncestor(field, lambda node: node.getRole() == pyatspi.ROLE_DOCUMENT_WEB)
            if document and document != previous:
                return document, field
        return None

    document, field = wait_for("a new Home document with composer or release notes", current)
    if field.getRole() == pyatspi.ROLE_DIALOG:
        press(field, "Close")
        field = wait_for("Home composer", lambda: pyatspi.findDescendant(app, is_composer))
    if previous is not None:
        wait_for("restored draft", lambda: field.queryText().getText(0, -1) == DRAFT)
    return document, field


def dialog(app, title, counts):
    window = subprocess.check_output(["xdotool", "search", "--sync", "--onlyvisible", "--name",
                                      f"^{title}$", "getwindowpid"], timeout=15)
    assert int(window) == app.get_process_id()
    prompt = wait_for(title, lambda: next((window for window in app if window.getRole() == pyatspi.ROLE_ALERT), None))
    wait_for(counts, lambda: pyatspi.findDescendant(prompt, lambda node: counts in node.name))
    return prompt


def press(prompt, label):
    button = pyatspi.findDescendant(prompt, lambda node: node.name == label and node.getRole() == pyatspi.ROLE_PUSH_BUTTON)
    assert button, f"No {label} button"
    assert button.queryAction().doAction(0)


def unchanged_work(work):
    return {**work, "waiting_for": [entry.split(" is ")[0] for entry in work["waiting_for"]]}


def check_draft(engine, document):
    assert document.queryDocument().getAttributeValue("URI").startswith(f"http://{engine['address']}/")
    entries = request(engine, "ui-state")["entries"]
    assert json.loads(entries["draft.native-chat"])["entries"] == [["native-chat", DRAFT]]


def exercise(state, project, tray, shell, engine):
    desktop = pyatspi.Registry.getDesktop(0)
    wait_for("a registered tray", lambda: tray.menu)
    app = wait_for("the native app", lambda: next((item for item in desktop if item.get_process_id() == shell.pid), None))
    document, field = home(app)
    assert field.queryComponent().grabFocus()
    subprocess.run(["xdotool", "type", "--delay", "0", DRAFT], check=True, timeout=5)
    wait_for("typed draft", lambda: field.queryText().getText(0, -1) == DRAFT)

    record = state / "connection.json"
    receipt = state / "stopped.json"
    tray.click("Restart UI")
    document, _ = home(app, document)
    assert json.loads(record.read_text()) == engine
    os.kill(engine["pid"], 0)
    check_draft(engine, document)
    print("Restart UI replaced the composer and kept the engine instance, process and draft.", flush=True)

    tray.click(RESTART)
    press(dialog(app, RESTART, IDLE), RESTART)
    document, _ = home(app, document)
    restarted = json.loads(record.read_text())
    assert restarted["instance"] != engine["instance"] and restarted["pid"] != engine["pid"]
    assert not Path(f"/proc/{engine['pid']}").exists()
    restart_receipt = UUID(json.loads(receipt.read_text()))
    check_draft(restarted, document)
    print("Restart controller drained the old process and Home reconnected with its draft.", flush=True)

    tray.click(STOP)
    prompt = dialog(app, STOP, IDLE)
    gate = project / "release-turn"
    os.mkfifo(gate)
    request(restarted, "chats/native-chat/turns", {"id": "busy", "text": "Wait for release"})
    wait_for("the fixture provider to run", (project / "turn-running").exists)
    press(prompt, "Cancel")
    wait_for("Stop cancelled", lambda: any(window.name == "Code Goblins | Not stopped: cancelled" for window in app))
    work = request(restarted, "engine/work")
    assert work["turns"] == 1 and work["queued_messages"] == work["queued_jobs"] == 0
    jobs = work["active_jobs"]
    counts = f"1 turn, 0 messages waiting, {jobs} {'job' if jobs == 1 else 'jobs'} running and 0 queued"
    tray.click(STOP)
    prompt = dialog(app, STOP, counts)
    assert not pyatspi.findDescendant(prompt, lambda node: node.name == STOP and node.getRole() == pyatspi.ROLE_PUSH_BUTTON)
    press(prompt, "OK")
    wait_for("busy refusal", lambda: any(window.name.endswith(counts) for window in app))
    after = request(restarted, "engine/work")
    assert unchanged_work(after) == unchanged_work(work), f"{work} became {after}"
    assert json.loads(record.read_text()) == restarted
    with open(os.open(gate, os.O_WRONLY | os.O_NONBLOCK), "wb") as release:
        release.write(b"1")
    wait_for("the fixture turn to finish", lambda: completed(restarted, "busy"))
    wait_for("idle engine", lambda: not any(request(restarted, "engine/work").values()))
    print("Cancel kept the turn running. Busy Stop engine reported " + counts + " and refused.", flush=True)

    tray.click(STOP)
    press(dialog(app, STOP, IDLE), STOP)
    wait_for("the offline page", lambda: pyatspi.findDescendant(app, lambda node: node.name == "Start the engine"))
    assert any(window.name == "Code Goblins | The engine is stopped" for window in app)
    assert not record.exists() and not Path(f"/proc/{restarted['pid']}").exists()
    assert UUID(json.loads(receipt.read_text())) != restart_receipt
    assert shell.poll() is None and "Show / reconnect" in tray.items()
    print("Stop engine drained the idle process and left the shell offline with a live tray.", flush=True)


def main(state, project):
    DBusGMainLoop(set_as_default=True)
    tray = Tray(dbus.SessionBus())
    engine = json.loads((state / "connection.json").read_text())
    prepare_chat(engine, project)
    with subprocess.Popen(["goblins-desktop"], env={**os.environ, "GOBLINS_STATE_DIR": str(state)}) as shell:
        try:
            exercise(state, project, tray, shell, engine)
        finally:
            shell.terminate()
            shell.wait(timeout=10)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
