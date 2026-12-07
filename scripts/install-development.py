#!/usr/bin/env python3
"""Install signed development builds side by side; never restart an engine.

Activation selects the binary for a future explicit launch. The launch command
rechecks that installed version and runs one foreground controller. No state
migration, service changes, downloads, native code-signing or job handoff occur.
"""
import argparse
import contextlib
import fcntl
import hashlib
import importlib.util
import json
import os
from pathlib import Path, PurePosixPath
import platform
import re
import stat
import tarfile
import tempfile

SPEC = importlib.util.spec_from_file_location("release_manifest", Path(__file__).with_name("release-manifest.py"))
RELEASE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RELEASE)
require = RELEASE.require
MAX_ENTRIES = 20000
MAX_EXPANDED = 4 * 1024**3
REQUIRED = {"bin/goblinsd", "web/index.html", "SOURCE_COMMIT", "QUALIFICATION.txt", "SHA256SUMS", "README.md", "LICENSE"}


def host_platform():
    machine = platform.machine().lower()
    machine = {"amd64": "x86_64", "arm64": "arm64" if platform.system() == "Darwin" else "aarch64"}.get(machine, machine)
    result = f"{platform.system().lower()}-{machine}"
    require(result in RELEASE.PLATFORMS, "unsupported host; use a qualified Linux or macOS environment")
    return result


def private_directory(path):
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    meta = path.lstat()
    require(stat.S_ISDIR(meta.st_mode) and meta.st_uid == os.geteuid() and not meta.st_mode & 0o077, "installation directory must be owned by this user and private")
    return path


@contextlib.contextmanager
def locked(root):
    require(root.is_absolute() and root != Path("/"), "explicit absolute installation directory required")
    # Check path before creating any directory.
    require(root.resolve() == root, "installation path must be canonical and not traverse symlinks")
    root = private_directory(root)
    # A private directory is the trust boundary; do not use a shared or synced root.
    fd = os.open(root / ".install.lock", os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK, 0o600)
    try:
        meta = os.fstat(fd)
        require(stat.S_ISREG(meta.st_mode) and meta.st_uid == os.geteuid() and not meta.st_mode & 0o077, "invalid installer lock")
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        private_directory(root / "versions")
        yield root
    finally:
        os.close(fd)


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def write_file(path, stream, length, mode=0o600):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, mode)
    with os.fdopen(fd, "wb") as output:
        remaining = length
        while remaining:
            chunk = stream.read(min(remaining, 1024 * 1024))
            require(bool(chunk), "truncated archive member")
            output.write(chunk)
            remaining -= len(chunk)
        require(not stream.read(1), "member longer than declared")
        output.flush()
        os.fsync(output.fileno())


def snapshot(archive, directory):
    # Copy once into private storage, then verify and unpack the exact snapshot.
    # A source path substitution after verification cannot change extracted data.
    target = directory / archive.name
    fd = os.open(archive, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as source:
        meta = os.fstat(source.fileno())
        require(stat.S_ISREG(meta.st_mode) and 0 < meta.st_size <= RELEASE.MAX_ARCHIVE, "invalid archive size/type")
        write_file(target, source, meta.st_size)
    return target


def extract(archive, dest):
    root = archive.name.removesuffix(".tar.gz")
    seen = set()
    size = 0
    with tarfile.open(archive, mode="r|gz") as tar:
        for index, member in enumerate(tar, 1):
            require(index <= MAX_ENTRIES, "too many archive entries")
            name = member.name
            parts = PurePosixPath(name).parts
            require(parts and parts[0] == root and all(part not in {".", "..", ""} for part in name.split("/")) and "\\" not in name and not any(ord(c) < 32 for c in name), "unsafe archive path")
            require(len(parts) <= 24 and len(name) <= 1024, "archive path too deep or long")
            relative = "/".join(parts[1:])
            require(relative not in seen, "duplicate archive entry")
            seen.add(relative)
            require(member.isdir() or member.isfile() and not member.issparse(), "links, devices and sparse members are not permitted")
            if not relative:
                require(member.isdir(), "archive root must be a directory")
                continue
            require(relative in {"SOURCE_COMMIT", "QUALIFICATION.txt", "SHA256SUMS", "README.md", "LICENSE", "bin", "web", "docs", "deploy"} or relative.startswith(("web/", "docs/", "deploy/")) or relative == "bin/goblinsd", "unexpected runtime path")
            target = dest.joinpath(*parts[1:])
            if member.isdir():
                target.mkdir(mode=0o700, parents=True, exist_ok=True)
            else:
                size += member.size
                require(0 <= member.size <= MAX_EXPANDED and size <= MAX_EXPANDED, "expanded archive exceeds limit")
                target.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
                stream = tar.extractfile(member)
                require(stream is not None, "missing member data")
                with stream:
                    write_file(target, stream, member.size, 0o700 if relative == "bin/goblinsd" else 0o600)
    require(REQUIRED.issubset(seen), "missing required runtime files")


def check_tree(path, commit):
    require(RELEASE.read_regular(path / "SOURCE_COMMIT", 256).decode("ascii") == commit + "\n", "runtime source commit does not match signature")
    entries = {}
    for line in RELEASE.read_regular(path / "SHA256SUMS", 4 * 1024**2).decode("utf-8").splitlines():
        digest, sep, name = line.partition("  ")
        require(bool(sep) and bool(re.fullmatch(r"[a-f0-9]{64}", digest)) and name not in entries and name != "SHA256SUMS", "invalid checksum inventory")
        entries[name] = digest
    actual = set()
    for entry in path.rglob("*"):
        require(not entry.is_symlink() and (entry.is_file() or entry.is_dir()), "unexpected installed file type")
        if entry.is_file() and entry != path / "SHA256SUMS":
            name = entry.relative_to(path).as_posix()
            actual.add(name)
            require(name in entries, "unlisted runtime file")
            require(RELEASE.archive_hash(entry)[1] == entries[name] if entry.stat().st_size else hashlib.sha256(b"").hexdigest() == entries[name], "runtime checksum mismatch")
    require(actual == set(entries) and REQUIRED - {"SHA256SUMS"} <= actual, "checksum inventory does not match runtime")
    require((path / "bin/goblinsd").stat().st_size > 0 and (path / "web/index.html").stat().st_size > 0, "empty runtime executable or UI")


def read_selection(root):
    file = root / "selection.json"
    if not file.exists():
        return {"schema": 1, "selected": None, "previous": None}
    value = json.loads(RELEASE.read_regular(file, 4096))
    require(isinstance(value, dict) and set(value) == {"schema", "selected", "previous"} and value["schema"] == 1 and all(v is None or RELEASE.valid_commit(v) for v in (value["selected"], value["previous"])), "invalid selection state")
    return value


def set_selection(root, selected, previous):
    data = RELEASE.canonical({"schema": 1, "selected": selected, "previous": previous})
    with tempfile.NamedTemporaryFile(dir=root, prefix=".selection-", delete=False) as tmp:
        staged = Path(tmp.name)
        try:
            tmp.write(data)
            tmp.flush()
            os.fsync(tmp.fileno())
            os.replace(staged, root / "selection.json")
            sync_dir(root)
        finally:
            staged.unlink(missing_ok=True)


def install(root, archive, commit, key, manifest, signature):
    require(RELEASE.valid_commit(commit), "expected exact source commit")
    platform_id = host_platform()
    with locked(root) as root:
        version = root / "versions" / commit
        require(not version.exists() and not version.is_symlink(), "version already installed; no overwrite")
        with tempfile.TemporaryDirectory(prefix=".stage-", dir=root) as tmp:
            tmp = Path(tmp)
            copied = snapshot(archive, tmp)
            value = RELEASE.verify(copied, commit, platform_id, key, manifest, signature)
            payload = private_directory(tmp / "payload")
            extract(copied, payload)
            check_tree(payload, commit)
            for directory, _, _ in os.walk(payload, topdown=False):
                sync_dir(Path(directory))
            os.rename(payload, version)
            sync_dir(version.parent)
            return {"installed": commit, "archive_sha256": value["sha256"], "selected": read_selection(root)["selected"], "engine_changed": False}


def select(root, commit=None, rollback=False):
    with locked(root) as root:
        current = read_selection(root)
        wanted = current["previous"] if rollback else commit
        require(RELEASE.valid_commit(wanted), "no valid installed commit selected")
        version = root / "versions" / wanted
        require(version.is_dir() and not version.is_symlink(), "version not installed")
        check_tree(version, wanted)
        if wanted != current["selected"]:
            set_selection(root, wanted, current["selected"])
        return {**read_selection(root), "binary": str(version / "bin/goblinsd"), "ui_dist": str(version / "web"), "engine_changed": False}


def verify_installed(root, archive, key, manifest, signature, commit=None,
                     *, activate=False, rollback=False):
    """Re-establish provenance from the original signed archive, not from
    mutable installed checksums alone. Optionally select this exact version.

    Hold the installation lock across verification and selection. A failure
    leaves the selection unchanged. This never starts, stops or migrates a
    controller; compatibility of its private state is a separate gate.
    """
    with locked(root) as root:
        current = read_selection(root)
        wanted = current["previous"] if rollback else commit
        require(RELEASE.valid_commit(wanted), "no valid installed commit selected")
        require(not rollback or activate, "rollback requires explicit selection")
        version = root / "versions" / wanted
        require(version.is_dir() and not version.is_symlink(), "version not installed")
        with tempfile.TemporaryDirectory(prefix=".recheck-", dir=root) as tmp:
            tmp = Path(tmp)
            copied = snapshot(archive, tmp)
            value = RELEASE.verify(copied, wanted, host_platform(), key, manifest, signature)
            payload = private_directory(tmp / "payload")
            extract(copied, payload)
            check_tree(payload, wanted)
            check_tree(version, wanted)
            expected = RELEASE.read_regular(payload / "SHA256SUMS", 4 * 1024**2)
            actual = RELEASE.read_regular(version / "SHA256SUMS", 4 * 1024**2)
            require(actual == expected, "installed inventory differs from signed archive")
            require(os.access(version / "bin/goblinsd", os.X_OK),
                    "verified runtime is not executable")
        if activate and wanted != current["selected"]:
            set_selection(root, wanted, current["selected"])
        return {**read_selection(root), "verified_commit": wanted,
                "archive_sha256": value["sha256"], "signed_provenance": True,
                "binary": str(version / "bin/goblinsd"),
                "ui_dist": str(version / "web"), "engine_changed": False}


def status(root):
    with locked(root) as root:
        return {**read_selection(root), "installed": sorted(p.name for p in (root / "versions").iterdir() if RELEASE.valid_commit(p.name) and p.is_dir() and not p.is_symlink()), "engine_changed": False}


def launch_args(root, state_dir, hc, port=0, hc_session="goblins-v2", policy=None):
    """Resolve and recheck the selected runtime; never switch or stop a daemon."""
    require(state_dir.is_absolute() and state_dir != Path("/") and state_dir.resolve() == state_dir,
            "state directory must be an absolute canonical path")
    require(not state_dir.is_relative_to(root) and not root.is_relative_to(state_dir),
            "state and installation directories must be disjoint")
    require(hc.is_absolute() and hc.is_file() and os.access(hc, os.X_OK),
            "provide the absolute path to the installed Herdr executable")
    require(type(port) is int and 0 <= port <= 65535, "invalid loopback port")
    with locked(root) as root:
        selected = read_selection(root)["selected"]
        require(RELEASE.valid_commit(selected), "select a verified installed version first")
        version = root / "versions" / selected
        require(version.is_dir() and not version.is_symlink(), "selected version not installed")
        check_tree(version, selected)
        binary = version / "bin/goblinsd"
        require(os.access(binary, os.X_OK), "selected runtime is not executable")
        argv = [str(binary), "--state-dir", str(state_dir), "serve",
                "--hc", str(hc.resolve()), "--ui-dist", str(version / "web"),
                "--listen", f"127.0.0.1:{port}", "--hc-session", hc_session]
        if policy is not None:
            require(policy.is_absolute() and policy.is_file(), "provide an absolute resource policy file")
            argv.extend(["--policy", str(policy.resolve())])
        return argv


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    sub = parser.add_subparsers(dest="action", required=True)
    setup = sub.add_parser("install")
    for flag in ("archive", "key", "manifest", "signature"):
        setup.add_argument("--" + flag, type=Path, required=True)
    setup.add_argument("--commit", required=True)
    sub.add_parser("select").add_argument("--commit", required=True)
    sub.add_parser("rollback")
    sub.add_parser("status")
    for action in ("verify-installed", "select-verified", "rollback-verified"):
        verified = sub.add_parser(action, help="check installed bytes against an independently trusted signed archive")
        for flag in ("archive", "key", "manifest", "signature"):
            verified.add_argument("--" + flag, type=Path, required=True)
        if action != "rollback-verified":
            verified.add_argument("--commit", required=True)
    run = sub.add_parser("launch", help="explicitly start the selected verified development runtime")
    run.add_argument("--state-dir", type=Path, required=True)
    run.add_argument("--hc", type=Path, required=True)
    run.add_argument("--port", type=int, default=0)
    run.add_argument("--hc-session", default="goblins-v2")
    run.add_argument("--policy", type=Path)
    args = parser.parse_args()
    try:
        if args.action == "install":
            result = install(args.root, args.archive, args.commit, args.key, args.manifest, args.signature)
        elif args.action == "select":
            result = select(args.root, args.commit)
        elif args.action == "rollback":
            result = select(args.root, rollback=True)
        elif args.action in ("verify-installed", "select-verified", "rollback-verified"):
            result = verify_installed(
                args.root, args.archive, args.key, args.manifest, args.signature,
                getattr(args, "commit", None), activate=args.action != "verify-installed",
                rollback=args.action == "rollback-verified",
            )
        elif args.action == "launch":
            argv = launch_args(args.root, args.state_dir, args.hc, args.port, args.hc_session, args.policy)
            os.execv(argv[0], argv)
            raise RuntimeError("exec unexpectedly returned")
        else:
            result = status(args.root)
        print(json.dumps(result, sort_keys=True))
    except (ValueError, OSError, tarfile.TarError) as error:
        parser.exit(1, f"installation refused: {error}\n")


if __name__ == "__main__":
    main()
