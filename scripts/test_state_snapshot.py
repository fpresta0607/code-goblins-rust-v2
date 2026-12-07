import fcntl
import importlib.util
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location("state_snapshot", Path(__file__).with_name("state-snapshot.py"))
SNAP = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SNAP)


class StateSnapshotTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.state = self.root / "state"
        self.state.mkdir(mode=0o700)
        (self.state / "controller.lock").touch(mode=0o600)
        (self.state / "installation.json").write_text(json.dumps("11111111-1111-4111-8111-111111111111"))
        self.db = sqlite3.connect(self.state / "state.sqlite3")
        self.addCleanup(self.db.close)
        self.db.execute("PRAGMA journal_mode=WAL")
        self.db.execute(f"PRAGMA application_id={SNAP.APP_ID}")
        self.db.execute(f"PRAGMA user_version={SNAP.SCHEMA}")
        self.db.execute("CREATE TABLE fixture (value TEXT)")
        self.db.execute("INSERT INTO fixture VALUES ('committed event')")
        self.db.commit()
        self.output = self.root / "snapshot"

    def test_committed_wal_and_private_nonactivating_snapshot(self):
        self.assertTrue((self.state / "state.sqlite3-wal").exists())
        (self.state / "credentials.json").write_text("external secret")
        (self.state / "dispatch-policy.json").write_text('{"mode":"fixture"}')
        result = SNAP.create(self.state, self.output)
        self.assertTrue(result["verified"])
        self.assertEqual(result["activation"], "forensic_recovery_only")
        self.assertFalse(result["engine_changed"])
        for name in ("state.sqlite3", "credentials.json", "state.sqlite3-wal", "connection.json"):
            self.assertFalse((self.output / name).exists())
        self.assertEqual((self.output / SNAP.DB).stat().st_mode & 0o777, 0o600)
        with sqlite3.connect((self.output / SNAP.DB).as_uri() + "?mode=ro&immutable=1", uri=True) as db:
            self.assertEqual(db.execute("SELECT value FROM fixture").fetchone()[0], "committed event")
        self.assertEqual(SNAP.verify(self.output), result)
        with self.assertRaises(FileExistsError):
            SNAP.create(self.state, self.output)

    def test_active_lock_and_stale_connection_refused(self):
        with (self.state / "controller.lock").open("rb+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with self.assertRaisesRegex(ValueError, "controller is active"):
                SNAP.create(self.state, self.output)
        self.assertFalse(self.output.exists())
        (self.state / "connection.json").write_text("{}")
        with self.assertRaisesRegex(ValueError, "connection record remains"):
            SNAP.create(self.state, self.output)
        self.assertFalse(self.output.exists())

    def test_tampered_snapshot_and_extra_files_refused(self):
        SNAP.create(self.state, self.output)
        (self.output / "unexpected").touch()
        with self.assertRaisesRegex(ValueError, "unexpected snapshot"):
            SNAP.verify(self.output)
        (self.output / "unexpected").unlink()
        with (self.output / SNAP.DB).open("ab") as file:
            file.write(b"changed")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            SNAP.verify(self.output)

    def test_foreign_database_leaves_no_valid_manifest(self):
        self.db.execute("PRAGMA application_id=0")
        self.db.commit()
        with self.assertRaisesRegex(ValueError, "unrelated database"):
            SNAP.create(self.state, self.output)
        self.assertFalse((self.output / SNAP.MANIFEST).exists())
        with self.assertRaises(OSError):
            SNAP.verify(self.output)

    def test_symlink_and_nonprivate_destination_refused(self):
        target = self.root / "other"
        target.write_text("not state")
        (self.state / "dispatch-policy.json").symlink_to(target)
        with self.assertRaises(OSError):
            SNAP.create(self.state, self.output)
        public = self.root / "public"
        public.mkdir(mode=0o755)
        with self.assertRaisesRegex(ValueError, "private"):
            SNAP.create(self.state, public / "snapshot")
        with self.assertRaisesRegex(ValueError, "disjoint"):
            SNAP.create(self.state, self.state / "backup")


if __name__ == "__main__":
    unittest.main()
