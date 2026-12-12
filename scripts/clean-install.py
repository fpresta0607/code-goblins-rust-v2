import contextlib
import hashlib
import json
import os
import platform
import re
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

IMAGE_SHA256 = "612b2c0cc1bc413a6cb8c38fd611794caf0f2b436c50013d8b3794db12ad7354"
IMAGE = "https://cloud-images.ubuntu.com/releases/noble/release-20260911/ubuntu-24.04-server-cloudimg-amd64.img"
RUNTIME = Path("/usr/lib/Code Goblins/runtime")
STATE = Path.home() / ".local/state/goblins-v2"
STAGES = ("boot", "clean", "installed", "desktop", "machine", "denied", "dependencies", "browser",
          "agents", "terminal", "reopened", "recovered", "stopped", "removed", "retained", "reinstalled", "restored")
VERSION = re.compile(r"v?\d{1,3}\.\d{1,3}\.\d{1,3}")
FINISH = re.compile(rb"(?:^|\n)(complete|failed)\r?\n\Z")
EVENT = re.compile(r"driver: (?:desktop exited -?\d{1,3}|(?:guest|desktop) "
                   r"(?:ValueError|CalledProcessError|TimeoutExpired|TimeoutError|FileNotFoundError|PermissionError|"
                   r"TypeError|AttributeError|RuntimeError|Error|OSError|NotImplementedError|Exception) at \d{1,4})")


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_digest(path, expected):
    require(digest(path) == expected, "file digest changed")


def browser_pin(source):
    if not source.exists():
        return "unavailable"
    match = re.search(r'const PINNED_CHROMIUM:[^{]+\{\s*version:\s*"(\d+(?:\.\d+){3})"', source.read_text())
    require(match, "cannot identify the managed browser version")
    return match[1]


def check_package(fields, version):
    require(fields == ["code-goblins", version, "amd64"], "wrong Debian package, version or architecture")


def check_engine(arguments):
    require(arguments.count("--hc") == 1 and
            arguments[arguments.index("--hc") + 1:arguments.index("--hc") + 2] == [str(RUNTIME / "herdr-core")],
            "the engine did not select packaged Herdr Core")


def measurements(lines):
    for index, stage in enumerate(STAGES):
        require(lines[index:index + 1] == [stage], f"guest did not confirm {stage}")
    versions = lines[len(STAGES):]
    require(len(versions) == 3 and all(VERSION.fullmatch(value) for value in versions)
            and versions[2] == "0.1.23", "invalid tool versions")
    return dict(zip(("node", "npm", "herdr"), versions, strict=True))


def run(*command, **options):
    return subprocess.run(command, capture_output=True, text=True, check=True, **options).stdout.strip()


def diagnostics(folder, data, console):
    lines = data.decode("ascii", "replace").splitlines()
    safe = [line if line in (*STAGES, "complete", "failed") or VERSION.fullmatch(line) or EVENT.fullmatch(line) else "[redacted]"
            for line in lines[:40]]
    status = "Guest status: " + (" ".join(safe) or "[empty]")
    print(status, flush=True)
    tail = []
    if console.exists():
        with console.open("rb") as stream:
            stream.seek(max(0, console.stat().st_size - 65536))
            for line in stream.read().decode("ascii", "replace").splitlines():
                cloud = re.search(r"Cloud-init .* running '(init-local|init|modules:config|modules:final)'", line)
                event = EVENT.search(line)
                if cloud:
                    tail.append("Cloud-init " + cloud[1])
                elif event:
                    tail.append(event[0])
                elif "Power down" in line:
                    tail.append("Power down")
                elif "error while loading shared libraries:" in line:
                    tail.append("Missing shared library")
                elif "bwrap:" in line or "Failed to fully launch dbus-proxy" in line:
                    tail.append("Sandbox startup error")
    (folder / "guest-tail.txt").write_text("\n".join([status, "Sanitized serial console tail", *tail[-40:]]) + "\n")


def receive(descriptor, data, timeout):
    deadline = time.monotonic() + timeout
    while not FINISH.search(data):
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([descriptor], [], [], remaining)[0]:
            raise TimeoutError("guest completion deadline exceeded")
        block = os.read(descriptor, 4096)
        require(block, "guest exited without a completion signal")
        data.extend(block)
        require(len(data) <= 4096, "excess guest output")


def completed(data):
    signal = FINISH.search(data)
    require(signal and signal[1] == b"complete", "guest did not signal success")
    return measurements(data.decode("ascii", "replace").splitlines()[:-1])


def host(package, output):
    data = bytearray()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        console = root / "console"
        try:
            boot(package, output, root, data, console)
        finally:
            diagnostics(output.parent, data, console)


def boot(package, output, root, data, console):
    require(os.access("/dev/kvm", os.R_OK | os.W_OK), "KVM unavailable")
    commit = run("git", "rev-parse", "HEAD")
    require(commit == os.environ["CANDIDATE_SHA"] and re.fullmatch("[0-9a-f]{40}", commit), "wrong checkout")
    version = json.loads(Path("apps/desktop/src-tauri/tauri.conf.json").read_text())["version"]
    require(re.fullmatch(r"\d+\.\d+\.\d+(-\d+)?", version), "invalid version")
    browser = browser_pin(Path("crates/goblins-core/src/browser/install.rs"))
    package_hash = digest(package)
    print(f"Candidate {commit}, Debian {version} {package_hash}, browser pin {browser}", flush=True)
    image = root / "ubuntu.img"
    run("curl", "--fail", "--silent", "--show-error", "--max-time", "300", IMAGE, "-o", image)
    check_digest(image, IMAGE_SHA256)
    run("qemu-img", "resize", "-f", "qcow2", image, "24G")
    seed = root / "seed"
    seed.mkdir()
    shutil.copyfile(package, seed / "candidate.deb")
    shutil.copyfile(__file__, seed / "driver.py")
    (seed / "meta-data").write_text("instance-id: clean-install\n")
    (seed / "user-data").write_text(
        "#cloud-config\nusers: []\nruncmd:\n  - |\n"
        "    exec >/dev/ttyS1 2>/dev/ttyS0\n"
        "    trap 'if [ \"$?\" = 0 ]; then echo complete; else echo failed; fi; systemctl poweroff --no-block' EXIT\n"
        "    set -e\n"
        "    mount -o ro /dev/disk/by-label/cidata /mnt\n"
        f"    python3 -I -u /mnt/driver.py guest {package_hash} {version} {browser}\n")
    iso = root / "seed.iso"
    run("genisoimage", "-output", iso, "-volid", "cidata", "-joliet", "-rock", seed)
    command = ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-smp", "3", "-m", "6144",
               "-display", "none", "-no-reboot", "-serial", f"file:{console}", "-serial", "stdio",
               "-drive", f"file={image},format=qcow2,if=virtio", "-cdrom", iso, "-nic", "user,model=virtio-net-pci"]
    with subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE) as machine:
        try:
            receive(machine.stdout.fileno(), data, 1800)
            require(machine.wait(timeout=45) == 0, "virtual machine failed")
        finally:
            if machine.poll() is None:
                machine.kill()
    tools = completed(data)
    report = {"commit": commit, "version": version, "deb_sha256": package_hash, "image_sha256": IMAGE_SHA256,
              "guest": "Ubuntu 24.04 amd64 KVM Openbox Xvfb", "browser": browser, "tools": tools,
              "checks": [name for name in STAGES if name != "browser" or browser != "unavailable"],
              "qualification": "unsigned, synthetic project, no sign-in, fixture polkit decision"}
    output.write_text(json.dumps(report, indent=2) + "\n")


def assert_absent(home):
    for name in ("goblins-desktop", "goblinsd", "herdr-core", "hc", "chromium", "google-chrome", "chrome-headless-shell"):
        require(not shutil.which(name), "unexpected preinstalled program")
    for path in (RUNTIME.parent, home / ".local/state/goblins-v2", home / ".local/share/code-goblins-v2",
                 home / ".local/share/com.codegoblins.desktop", home / ".config/com.codegoblins.desktop"):
        require(not os.path.lexists(path), "unexpected previous installation")
    packages = run("dpkg-query", "-W", "-f", "${Package}\n").splitlines()
    require(not {"code-goblins", "goblins-desktop", "herdr-core"}.intersection(packages), "already packaged")


def run_desktop(home, browser):
    command = ["runuser", "-u", "fixture", "--", "env", "HOME=/home/fixture", "LANG=C.UTF-8",
               "XDG_RUNTIME_DIR=/run/clean-desktop", "WEBKIT_DISABLE_COMPOSITING_MODE=1",
               "LIBGL_ALWAYS_SOFTWARE=1", "GDK_BACKEND=x11", "GTK_MODULES=gail:atk-bridge",
               "dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1440x1000x24",
               "python3", "-I", "-u", "/mnt/driver.py", "desktop", browser]
    try:
        subprocess.run(command, cwd=home, stdout=subprocess.DEVNULL, timeout=1100, check=True)
    finally:
        checks = home / "checks"
        if checks.is_file() and not checks.is_symlink() and checks.stat().st_size <= 256:
            sys.stdout.write(checks.read_text(encoding="ascii"))


def guest(package_hash, version, browser):
    require(platform.freedesktop_os_release()["VERSION_ID"] == "24.04" and platform.machine() == "x86_64"
            and run("systemd-detect-virt") == "kvm", "unexpected guest")
    print("boot")
    package = Path("/mnt/candidate.deb")
    check_digest(package, package_hash)
    check_package([run("dpkg-deb", "-f", package, field) for field in ("Package", "Version", "Architecture")], version)
    home = Path("/home/fixture")
    require(not home.exists(), "guest user already exists")
    assert_absent(home)
    print("clean")
    os.environ["DEBIAN_FRONTEND"] = "noninteractive"
    run("apt-get", "update")
    run("apt-get", "install", "-y", "--no-install-recommends", package)
    require(run("dpkg-query", "-W", "-f", "${Status} ${Version}", "code-goblins") == "install ok installed " + version,
            "package installation failed")
    print("installed")
    run("apt-get", "install", "-y", "--no-install-recommends", "openbox", "dbus-x11", "xauth", "xdotool",
        "python3-pyatspi", "at-spi2-core", "pkexec", "polkitd", "fonts-dejavu-core")
    run("useradd", "--create-home", "--user-group", "fixture")
    run("install", "-d", "-m", "700", "-o", "fixture", "/run/clean-desktop")
    run("install", "-d", "-m", "755", "-o", "polkitd", "/run/clean-decisions")
    run("install", "-m", "600", "-o", "fixture", "/dev/null", "/run/clean-approval")
    rule = Path("/etc/polkit-1/rules.d/00-clean-install.rules")
    rule.write_text("""polkit.addRule(function(action, subject) {
    if (subject.user != "fixture" || action.id != "org.freedesktop.policykit.exec") return;
    var args = " -c export DEBIAN_FRONTEND=noninteractive && '/usr/bin/apt-get' update && '/usr/bin/apt-get' install -y --no-install-recommends nodejs npm";
    var command = action.lookup("command_line");
    if (command != "/bin/sh" + args && command != "/usr/bin/sh" + args) return polkit.Result.NO;
    var size = polkit.spawn(["/usr/bin/stat", "-c", "%s", "/run/clean-approval"]);
    var approved = size.trim() == "1";
    polkit.spawn(["/usr/bin/touch", approved ? "/run/clean-decisions/approved" : "/run/clean-decisions/denied"]);
    return approved ? polkit.Result.YES : polkit.Result.NO;
});
""")
    run("systemctl", "restart", "polkit")
    run("useradd", "--create-home", "--user-group", "bystander")
    other = Path("/home/bystander/.local/state/goblins-v2/state.sqlite3")
    run("runuser", "-u", "bystander", "--", "mkdir", "-m", "700", "-p", other.parent)
    run("runuser", "-u", "bystander", "--", "touch", other)
    other_identity = (other.stat().st_ino, other.stat().st_uid, digest(other))
    run_desktop(home, browser)
    rule.unlink()
    project = home / "project"
    state = home / ".local/state/goblins-v2"
    files = [state / "state.sqlite3", state / "keep", project / "work", project / ".git/refs/heads/unlanded"]
    backup = home / "backup"
    files.extend(path for path in backup.rglob("*") if path.is_file() and not path.is_symlink())
    retained = {path: digest(path) for path in files}
    versions = [run("node", "--version"), run("npm", "--version"), run(RUNTIME / "herdr-core", "--version").split()[-1]]
    reinstall(package, package_hash, version, project, retained)
    run("runuser", "-u", "fixture", "--", "python3", "-I", "/mnt/driver.py", "recovery", cwd=home)
    require((other.stat().st_ino, other.stat().st_uid, digest(other)) == other_identity, "another profile changed")
    for path, expected in retained.items():
        if path != state / "state.sqlite3":
            check_digest(path, expected)
    print("restored", *versions, sep="\n")


def reinstall(package, package_hash, version, project, retained):
    run("apt-get", "remove", "-y", "code-goblins")
    require(not shutil.which("goblins-desktop") and not RUNTIME.exists(), "package files remain")
    print("removed")
    for path, expected in retained.items():
        check_digest(path, expected)
    require(run("runuser", "-u", "fixture", "--", "git", "-C", project, "status", "--porcelain") == "M work",
            "unlanded work lost")
    print("retained")
    check_digest(package, package_hash)
    run("apt-get", "install", "-y", "--no-install-recommends", package)
    require(run("dpkg-query", "-W", "-f", "${Status} ${Version}", "code-goblins") == "install ok installed " + version,
            "package reinstall failed")
    for path, expected in retained.items():
        check_digest(path, expected)
    print("reinstalled")


def card_action(nodes, button, *, absent=(), refusal=False, agents=False):
    import pyatspi
    from gi.repository import GLib

    has_meter = False
    has_alert = False
    buttons = {}
    while nodes:
        node = nodes.pop()
        if node.getState().contains(pyatspi.STATE_DEFUNCT):
            continue
        try:
            role = node.getRole()
            if role == pyatspi.ROLE_PUSH_BUTTON:
                buttons[node.name or ""] = node
            elif role == pyatspi.ROLE_IMAGE and re.fullmatch(r"\d+ of \d+ ready", node.name or ""):
                has_meter = True
            elif role in (pyatspi.ROLE_ALERT, pyatspi.ROLE_NOTIFICATION):
                has_alert = True
            nodes.extend(child for child in node if child)
        except GLib.Error:
            if node.getState().contains(pyatspi.STATE_DEFUNCT):
                return None
            raise
    if agents:
        if has_meter or not any(name.startswith("Install ") for name in buttons):
            return None
    elif not has_meter or (refusal and not has_alert):
        return None
    if button in buttons and not any(label in buttons for label in absent):
        if buttons[button].getState().contains(pyatspi.STATE_ENABLED):
            return buttons[button].queryAction()
    return None


def card(process, button, *, absent=(), refusal=False, agents=False):
    import pyatspi
    from gi.repository import GLib

    context = GLib.MainContext.default()
    expired = False
    changed = True

    def expire():
        nonlocal expired
        expired = True
        return False

    def change(event):
        nonlocal changed
        changed = True

    events = ("object:children-changed", "object:state-changed", "object:text-changed", "document:load-complete")
    registry = pyatspi.Registry
    registry.registerEventListener(change, *events)
    timer = GLib.timeout_add_seconds(480 if absent else 90, expire)
    try:
        while not expired:
            if process.poll() is not None:
                print(f"driver: desktop exited {process.returncode}")
                raise ValueError("desktop exited")
            if not changed:
                context.iteration(True)
                continue
            changed = False
            nodes = [app for app in registry.getDesktop(0) if app and app.get_process_id() == process.pid]
            action = card_action(nodes, button, absent=absent, refusal=refusal, agents=agents)
            if action is not None:
                return action
        raise TimeoutError("setup did not reach the expected state")
    finally:
        registry.deregisterEventListener(change, *events)
        if not expired:
            GLib.source_remove(timer)


def cli(*arguments):
    return run(RUNTIME / "goblinsd", "--state-dir", STATE, *arguments)


def setup(browser):
    dependencies = {row["id"]: row for row in json.loads(cli("setup"))["dependencies"]}
    require(dependencies["herdr_core"]["is_current"] is True, "packaged Herdr did not answer")
    for name in ("git", "node", "npm", "xvfb", "bubblewrap", "pasta"):
        require(dependencies[name]["found"], "missing dependency")
    if browser != "unavailable":
        require(dependencies["browser"]["found"] and dependencies["browser"]["version"] == browser, "browser missing")
        program = STATE / "browser" / browser / "chrome-headless-shell-linux64/chrome-headless-shell"
        require(browser in run(program, "--version").split(), "browser version mismatch")


def launch():
    return subprocess.Popen(["goblins-desktop"], stdout=subprocess.DEVNULL)


def close(process):
    run("xdotool", "search", "--onlyvisible", "--pid", str(process.pid), "--name",
        "^(Code Goblins|Goblins . Home)$", "windowactivate", "--sync")
    run("xdotool", "key", "alt+F4")
    require(process.wait(timeout=30) == 0, "desktop failed to close")


def session():
    value = json.loads(cli("session", "status", "continuity"))
    current = value.get("session", value)
    require(current["launch_state"] == "running" and current["address"], "terminal not running")
    return current["address"]


def desktop(browser):
    import pyatspi

    require(os.geteuid() != 0 and Path.home() == Path("/home/fixture"), "expected ordinary user")
    require(not shutil.which("node") and not shutil.which("npm"), "dependency already present")
    approval = Path("/run/clean-approval")
    run("gsettings", "set", "org.gnome.desktop.interface", "toolkit-accessibility", "true")
    pyatspi.Registry.getDesktop(0)
    os.mkfifo("wm-ready")
    subprocess.Popen(["openbox", "--sm-disable", "--startup", "sh -c 'echo ready >wm-ready'"],
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    require(Path("wm-ready").read_text() == "ready\n", "window manager did not start")
    print("desktop")
    process = launch()
    install = card(process, "Install")
    print("machine")
    require(install.doAction(0), "install was not pressed")
    approved = card(process, "Install", refusal=True)
    require(Path("/run/clean-decisions/denied").is_file(), "install was not denied")
    require(not shutil.which("node") and not shutil.which("npm"), "denied installation mutated the host")
    print("denied")
    approval.write_text("1")
    require(approved.doAction(0), "approved install was not pressed")
    next_button = "Download" if browser != "unavailable" else "Continue"
    action = card(process, next_button, absent=("Install",))
    approval.write_text("")
    require(Path("/run/clean-decisions/approved").is_file(), "install was not approved")
    require(shutil.which("node") and shutil.which("npm"), "missing Node.js or npm")
    print("dependencies")
    if browser != "unavailable":
        require(action.doAction(0), "browser was not requested")
        action = card(process, "Continue", absent=("Install", "Download"))
    setup(browser)
    print("browser")
    require(action.doAction(0), "setup did not advance")
    card(process, "Continue", agents=True)
    print("agents")
    database = (STATE / "state.sqlite3").stat()
    require(database.st_uid == os.getuid() and database.st_mode & 0o077 == 0, "database not private")
    (STATE / "keep").write_text("retained")
    engine, = [path.parent for path in Path("/proc").glob("[0-9]*/exe")
               if path.parent.stat().st_uid == os.getuid() and path.resolve() == RUNTIME / "goblinsd"]
    check_engine((engine / "cmdline").read_bytes().decode().split("\0"))
    project = Path.home() / "project"
    run("git", "init", "-b", "unlanded", project)
    work = project / "work"
    work.write_text("committed")
    run("git", "-C", project, "add", "work")
    run("git", "-C", project, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "-m", "fixture")
    work.write_text("uncommitted")
    for name in ("ready", "finish", "done"):
        os.mkfifo(project / name)
    signal.alarm(300)
    cli("session", "start", "--id", "continuity", "--cwd", project, "--", "/bin/sh", "-c",
        "echo started >> launches; echo ok >ready; read line <finish; echo ok >done")
    require((project / "ready").read_text() == "ok\n", "terminal did not start")
    address = session()
    print("terminal")
    close(process)
    for stage in ("reopened", "recovered"):
        process = launch()
        card(process, "Continue", agents=True)
        setup(browser)
        require(engine.exists() and address == session() and (project / "launches").read_text() == "started\n"
                and work.read_text() == "uncommitted", "continuity lost")
        print(stage)
        if stage == "reopened":
            process.kill()
            require(process.wait(timeout=10) == -signal.SIGKILL, "desktop crash not observed")
    (project / "finish").write_text("finish\n")
    require((project / "done").read_text() == "ok\n", "terminal did not finish")
    signal.alarm(0)
    for name in ("ready", "finish", "done", "launches"):
        (project / name).unlink()
    cli("project", "add", "--id", "fixture", "--name", "Fixture", "--cwd", project)
    close(process)
    backup = Path.home() / "backup"
    refuse_uninstall(backup)
    descriptor = os.pidfd_open(int(engine.name))
    try:
        cli("stop", "--when-quiet")
        require(select.select([descriptor], [], [], 45)[0], "engine did not stop")
    finally:
        os.close(descriptor)
    require(json.loads(cli("uninstall"))["confirmed"] is False, "preview failed")
    require(json.loads(cli("uninstall", "--backup", backup, "--confirm"))["confirmed"], "backup failed")
    check_backup(backup)
    print("stopped")


def refuse_uninstall(backup):
    try:
        cli("uninstall", "--remove-data", "--backup", backup, "--confirm")
    except subprocess.CalledProcessError as error:
        require(error.returncode == 1 and (STATE / "state.sqlite3").is_file(), "unexpected uninstall failure")
        return
    raise ValueError("unsafe uninstall accepted")


def check_backup(backup):
    manifest = json.loads((backup / "manifest.json").read_bytes())
    names = set()
    for entry in manifest["files"]:
        name = entry["path"]
        path = backup / name
        require(path.resolve().is_relative_to(backup.resolve()) and not path.is_symlink()
                and path.is_file() and path.stat().st_size == entry["bytes"] and name not in names,
                "invalid backup inventory")
        check_digest(path, entry["sha256"])
        names.add(name)
    require({"state.sqlite3", "installation.json"} <= names, "backup incomplete")


def recovery():
    require(os.getuid() != 0, "uninstall requires the ordinary user")
    home = Path.home()
    first = home / "backup"
    second = home / "removal-backup"
    identity = digest(STATE / "installation.json")
    check_backup(first)
    refuse_uninstall(first)
    preview = json.loads(cli("uninstall", "--remove-data"))
    require(not preview["confirmed"] and any(row["path"] == str(STATE / "state.sqlite3")
            for row in preview["removes"]) and not second.exists(), "preview removed data")
    receipt = json.loads(cli("uninstall", "--remove-data", "--backup", second, "--confirm"))
    require(receipt["confirmed"] and not (STATE / "state.sqlite3").exists()
            and not (STATE / "installation.json").exists(), "data removal incomplete")
    check_backup(second)
    cli("restore", "--from", second)
    check_digest(STATE / "installation.json", identity)
    clone = home / "copy"
    run(RUNTIME / "goblinsd", "--state-dir", clone, "restore", "--from", second, "--as-clone")
    require(digest(clone / "installation.json") != identity and not (clone / "connection.json").exists(),
            "clone reused the original identity")
    check_backup(second)


def failure(kind, error, trace):
    while (trace.tb_next and trace.tb_next.tb_frame.f_code.co_filename == __file__
           and trace.tb_next.tb_frame.f_code.co_name not in ("cli", "run", "require")):
        trace = trace.tb_next
    line = f"driver: {sys.argv[1]} {kind.__name__} at {trace.tb_lineno}"
    print(line, file=sys.stderr)
    if sys.argv[1] == "desktop":
        with Path("checks").open("a") as checks:
            print(line, file=checks)
    else:
        print(line)


if __name__ == "__main__":
    if sys.argv[1:2] in (["guest"], ["desktop"]):
        sys.excepthook = failure
    match sys.argv[1:]:
        case ["host", package, output]:
            host(Path(package), Path(output))
        case ["guest", package_hash, version, browser]:
            guest(package_hash, version, browser)
        case ["recovery"]:
            recovery()
        case ["desktop", browser]:
            with Path("checks").open("x", buffering=1) as checks, contextlib.redirect_stdout(checks):
                desktop(browser)
        case _:
            sys.exit("expected host PACKAGE REPORT, guest HASH VERSION BROWSER or desktop BROWSER")
