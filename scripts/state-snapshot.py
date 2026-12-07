#!/usr/bin/env python3
"""Private offline SQLite recovery snapshots; never activate or replay jobs."""
import argparse
import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import stat
import time
import uuid

APP_ID = 0x47424832
SCHEMA = 2
DB = "state.snapshot.sqlite3"
IDENTITY = "installation.snapshot.json"
POLICY = "dispatch-policy.snapshot.json"
MANIFEST = "snapshot.json"
MAX_DB = 64 * 1024**3
MAX_META = 1024**2


def require(value, message):
    if not value:
        raise ValueError(message)


def private_dir(path):
    require(path.is_absolute() and path != Path("/") and path.resolve() == path,
            "directory must be absolute, canonical and non-root")
    info = path.lstat()
    require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid() and not info.st_mode & 0o077,
            "directory must be private and owned by this user")


@contextlib.contextmanager
def offline(state):
    private_dir(state)
    fd = os.open(state / "controller.lock", os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        info = os.fstat(fd)
        require(stat.S_ISREG(info.st_mode) and info.st_uid == os.geteuid() and not info.st_mode & 0o077,
                "invalid private controller lock")
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise ValueError("controller is active; settle work and stop it deliberately") from error
        record = state / "connection.json"
        require(not record.exists() and not record.is_symlink(),
                "controller connection record remains; reconcile shutdown before snapshotting")
        yield
    finally:
        os.close(fd)


@contextlib.contextmanager
def regular(path, maximum, private=False, empty=False):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as file:
        info = os.fstat(file.fileno())
        require(stat.S_ISREG(info.st_mode) and info.st_uid == os.geteuid()
                and (0 if empty else 1) <= info.st_size <= maximum, "invalid owned file: " + path.name)
        if private:
            require(not info.st_mode & 0o077, "snapshot file is not private: " + path.name)
        yield file


def read(path, maximum, private=False):
    with regular(path, maximum, private) as file:
        data = file.read(maximum + 1)
    require(len(data) <= maximum, "file exceeds limit")
    return data


def fingerprint(path, maximum):
    with regular(path, maximum, True) as file:
        return {"sha256": hashlib.file_digest(file, "sha256").hexdigest(),
                "size": os.fstat(file.fileno()).st_size}


def write_private(path, data):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as file:
        file.write(data)
        file.flush()
        os.fsync(file.fileno())


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def validate_identity(value):
    identity = json.loads(value)
    require(isinstance(identity, str) and str(uuid.UUID(identity)) == identity,
            "invalid installation identity")


def validate_schema(db):
    require(db.execute("PRAGMA application_id").fetchone()[0] == APP_ID, "unrelated database")
    require(db.execute("PRAGMA user_version").fetchone()[0] == SCHEMA, "unsupported state schema")


def inspect_database(path):
    with contextlib.closing(sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)) as db:
        validate_schema(db)
        require(db.execute("PRAGMA quick_check").fetchall() == [("ok",)], "database integrity check failed")
        require(db.execute("PRAGMA foreign_key_check").fetchone() is None, "database foreign key check failed")


def create(state, dest):
    private_dir(state)
    require(dest.is_absolute() and dest.resolve() == dest and dest != Path("/"),
            "destination must be absolute and canonical")
    private_dir(dest.parent)
    require(not dest.is_relative_to(state) and not state.is_relative_to(dest),
            "snapshot and state must be disjoint")
    with offline(state):
        source = state / "state.sqlite3"
        with regular(source, MAX_DB):
            pass
        for suffix in ("-wal", "-shm"):
            side = state / ("state.sqlite3" + suffix)
            if side.exists() or side.is_symlink():
                with regular(side, MAX_DB, empty=True):
                    pass
        identity = read(state / "installation.json", 4096)
        validate_identity(identity)
        # Reserve destination without overwriting. Incomplete snapshots never
        # have a manifest. Snapshot filenames are not executable state names.
        dest.mkdir(mode=0o700)
        write_private(dest / IDENTITY, identity)
        names = [IDENTITY, DB]
        policy = state / "dispatch-policy.json"
        if policy.exists() or policy.is_symlink():
            data = read(policy, MAX_META)
            require(isinstance(json.loads(data), dict), "invalid dispatch policy")
            write_private(dest / POLICY, data)
            names.append(POLICY)
        write_private(dest / DB, b"")
        with contextlib.closing(sqlite3.connect(source.as_uri() + "?mode=ro", uri=True, timeout=5)) as src:
            validate_schema(src)
            with contextlib.closing(sqlite3.connect(dest / DB)) as dst:
                src.backup(dst, pages=512, sleep=0.05)
                require(dst.execute("PRAGMA journal_mode=DELETE").fetchone()[0] == "delete",
                        "snapshot journal not detached")
        with (dest / DB).open("rb") as file:
            os.fsync(file.fileno())
        inspect_database(dest / DB)
        record = {"format": "goblins-private-state-snapshot-v1",
                  "created_at_ms": int(time.time() * 1000), "application_id": APP_ID,
                  "schema_version": SCHEMA, "activation": "forensic_recovery_only",
                  "files": {name: fingerprint(dest / name, MAX_DB if name == DB else MAX_META) for name in names}}
        write_private(dest / MANIFEST, (json.dumps(record, sort_keys=True, indent=2) + "\n").encode())
        sync_dir(dest)
        sync_dir(dest.parent)
        return verify(dest)


def verify(snapshot):
    private_dir(snapshot)
    manifest = json.loads(read(snapshot / MANIFEST, MAX_META, True))
    require(isinstance(manifest, dict) and manifest.get("format") == "goblins-private-state-snapshot-v1"
            and manifest.get("activation") == "forensic_recovery_only"
            and manifest.get("application_id") == APP_ID and manifest.get("schema_version") == SCHEMA,
            "unrecognized snapshot format or schema")
    files = manifest.get("files")
    require(isinstance(files, dict) and {DB, IDENTITY} <= set(files) <= {DB, IDENTITY, POLICY},
            "unexpected snapshot file inventory")
    require({p.name for p in snapshot.iterdir()} == set(files) | {MANIFEST},
            "unexpected snapshot directory entries")
    for name, expected in files.items():
        require(fingerprint(snapshot / name, MAX_DB if name == DB else MAX_META) == expected,
                "snapshot checksum mismatch: " + name)
    validate_identity(read(snapshot / IDENTITY, 4096, True))
    inspect_database(snapshot / DB)
    return {"verified": True, "format": manifest["format"], "created_at_ms": manifest["created_at_ms"],
            "application_id": APP_ID, "schema_version": SCHEMA, "files": sorted(files),
            "activation": "forensic_recovery_only", "engine_changed": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    backup = commands.add_parser("create")
    backup.add_argument("--state-dir", type=Path, required=True)
    backup.add_argument("--output", type=Path, required=True)
    check = commands.add_parser("verify")
    check.add_argument("--snapshot", type=Path, required=True)
    args = parser.parse_args()
    try:
        result = create(args.state_dir, args.output) if args.action == "create" else verify(args.snapshot)
        print(json.dumps(result, sort_keys=True))
    except (ValueError, OSError, sqlite3.Error) as error:
        parser.exit(1, "snapshot refused or incomplete: " + str(error) + "\n")


if __name__ == "__main__":
    main()
