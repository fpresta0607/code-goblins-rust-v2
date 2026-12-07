"""Exercise the real orchestration SQL against minimal source-table fixtures.

These tests qualify SQLite invariants only, not remote worker dispatch.
"""
import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

SCHEMA = Path(__file__).resolve().parents[1] / "crates/goblins-core/src/orchestration.sql"
BASE = """
CREATE TABLE projects_v1(id TEXT PRIMARY KEY, cwd TEXT UNIQUE NOT NULL);
CREATE TABLE project_archives_v1(project_id TEXT PRIMARY KEY);
CREATE TABLE autonomous_tasks_v1(id TEXT PRIMARY KEY, stored TEXT NOT NULL);
CREATE TABLE sessions(id TEXT PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE harness_chats(id TEXT PRIMARY KEY, stored TEXT NOT NULL);
CREATE TABLE harness_turns(chat_id TEXT, id TEXT, stored TEXT, PRIMARY KEY(chat_id,id));
CREATE TABLE harness_takeovers(chat_id TEXT, id TEXT, stored TEXT, PRIMARY KEY(chat_id,id));
"""


def record(**values):
    return json.dumps({"record": {"updated_at_ms": 1000, **values}})


class TemporalOrchestrationTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.path = Path(self.temp.name) / "state.sqlite"
        self.db = sqlite3.connect(self.path)
        self.addCleanup(lambda: self.db.close())
        self.db.execute("PRAGMA journal_mode=WAL")
        self.db.execute("PRAGMA foreign_keys=ON")
        self.db.executescript(BASE)
        self.db.executemany("INSERT INTO projects_v1 VALUES(?,?)",
                            [("a", "/a"), ("b", "/b")])
        self.db.execute("INSERT INTO autonomous_tasks_v1 VALUES(?,?)",
                        ("old", record(project_id="a", state="ready")))
        self.db.commit()
        self.db.executescript(SCHEMA.read_text())

    def events(self, entity):
        return self.db.execute(
            "SELECT seq,state,baseline,project_id FROM orchestration_events_v1 "
            "WHERE entity_id=? ORDER BY seq", (entity,)).fetchall()

    def revision(self):
        return self.db.execute("SELECT revision FROM orchestration_meta_v1").fetchone()[0]

    def update_task(self, state):
        self.db.execute("UPDATE autonomous_tasks_v1 SET stored=? WHERE id='old'",
                        (record(project_id="a", state=state),))

    def test_baseline_supersession_and_rollback(self):
        initial = self.events("old")
        self.assertEqual(initial[0][1:], ("ready", 1, "a"))
        revision = self.revision()
        self.update_task("ready")
        self.assertEqual(self.revision(), revision)
        self.update_task("reviewing")
        self.db.commit()
        self.assertEqual(self.revision(), revision + 1)
        history = self.events("old")
        self.assertEqual([x[1] for x in history], ["ready", "reviewing"])
        self.assertEqual(history[-1][2], 0)
        self.update_task("cancelled")
        self.db.rollback()
        self.assertEqual(self.events("old"), history)
        self.assertEqual(self.revision(), revision + 1)
        self.db.close()
        self.db = sqlite3.connect(self.path)
        self.db.executescript(SCHEMA.read_text())
        self.assertEqual(self.events("old"), history)
        self.assertEqual(self.db.execute(
            "SELECT seq FROM orchestration_current_v1 WHERE entity_id='old'"
        ).fetchone()[0], history[-1][0])

    def test_shared_session_turn_and_takeover_relationships(self):
        self.db.execute("INSERT INTO sessions VALUES(?,?)",
                        ("s", record(cwd="/b", launch_state="queued", reservation_held=True)))
        self.db.execute("INSERT INTO harness_chats VALUES(?,?)",
                        ("c", json.dumps({"spec": {"cwd": "/b"}})))
        for table in ("harness_turns", "harness_takeovers"):
            self.db.execute(f"INSERT INTO {table} VALUES(?,?,?)",
                            ("c", "turn", record(session_id="s", state="running")))
        self.db.commit()
        rows = self.db.execute(
            "SELECT kind,parent_id,session_id,project_id FROM orchestration_events_v1 "
            "WHERE entity_id='turn' ORDER BY seq").fetchall()
        self.assertEqual(rows, [("turn", "c", "s", "b"), ("takeover", "c", "s", "b")])
        self.db.execute("UPDATE sessions SET data=? WHERE id='s'",
                        (record(cwd="/b", launch_state="queued", reservation_held=False),))
        self.assertEqual(len(self.events("s")), 2)
        self.assertEqual(self.db.execute(
            "SELECT reservation_held FROM orchestration_events_v1 WHERE entity_id='s' "
            "ORDER BY seq DESC LIMIT 1").fetchone()[0], 0)

    def test_history_is_append_only_and_archive_invalidates_cache(self):
        with self.assertRaises(sqlite3.IntegrityError):
            self.db.execute("DELETE FROM orchestration_events_v1")
        with self.assertRaises(sqlite3.IntegrityError):
            self.db.execute("UPDATE orchestration_events_v1 SET state='fake'")
        revision = self.revision()
        self.db.execute("INSERT INTO project_archives_v1 VALUES('a')")
        self.assertEqual(self.revision(), revision + 1)
        self.db.execute("DELETE FROM project_archives_v1 WHERE project_id='a'")
        self.assertEqual(self.revision(), revision + 2)


if __name__ == "__main__":
    unittest.main()
