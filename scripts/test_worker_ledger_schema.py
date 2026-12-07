"""Exercise the actual Rust-embedded SQLite constraints without a Rust compiler.

These tests cover database invariants only, not the Rust service or a worker.
"""
from pathlib import Path
import sqlite3
import unittest

SCHEMA = Path(__file__).resolve().parents[1] / "crates/goblins-core/src/worker_ledger.sql"


class WorkerSchemaTests(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.execute("PRAGMA foreign_keys=ON")
        self.db.executescript(SCHEMA.read_text())
        for worker in ("a", "b"):
            self.db.execute("INSERT INTO trusted_workers_v1(id,enabled,max_jobs) VALUES(?,1,2)", (worker,))
            self.db.execute("INSERT INTO worker_project_grants_v1 VALUES(?,'atlas')", (worker,))

    def reserve(self, op, worker, project="atlas"):
        return self.db.execute("INSERT INTO worker_leases_v1(operation_id,project_id,worker_id,request_digest,source_commit,memory_mib,disk_mib,cpu_slots,reserved_at_ms,lease_until_ms,state) VALUES(?,?,?,?,?,256,128,1,100,200,'reserved')", (op, project, worker, "a" * 64, "b" * 40)).lastrowid

    def test_expired_writer_remains_fenced_until_explicit_reconciliation(self):
        first = self.reserve("op-a", "a")
        self.db.execute("UPDATE worker_leases_v1 SET state='dispatched' WHERE fence=?", (first,))
        self.db.execute("UPDATE worker_leases_v1 SET state='uncertain' WHERE lease_until_ms<=201 AND state IN ('reserved','dispatched')")
        with self.assertRaises(sqlite3.IntegrityError):
            self.reserve("op-b", "b")
        with self.assertRaises(sqlite3.IntegrityError):
            self.db.execute("UPDATE worker_leases_v1 SET state='dispatched' WHERE fence=?", (first,))
        with self.assertRaises(sqlite3.IntegrityError):
            self.db.execute("UPDATE worker_leases_v1 SET state='released' WHERE fence=?", (first,))
        self.db.execute("UPDATE worker_leases_v1 SET state='released', resolution='confirmed stopped' WHERE fence=?", (first,))
        second = self.reserve("op-b", "b")
        self.assertGreater(second, first)
        with self.assertRaises(sqlite3.IntegrityError):
            self.db.execute("UPDATE worker_leases_v1 SET state='uncertain', resolution=NULL WHERE fence=?", (first,))
        with self.assertRaises(sqlite3.IntegrityError):
            self.reserve("op-a", "a", "another-project")

    def test_immutable_identity_and_history(self):
        fence = self.reserve("op-a", "a")
        for update in ("worker_id='b'", "project_id='other'", "request_digest='changed'", "memory_mib=1", "lease_until_ms=101", "state='completed',resolution='fake'", "state='dispatched',resolution='fake'"):
            with self.subTest(update=update), self.assertRaises(sqlite3.IntegrityError):
                self.db.execute(f"UPDATE worker_leases_v1 SET {update} WHERE fence=?", (fence,))
        with self.assertRaises(sqlite3.IntegrityError):
            self.db.execute("DELETE FROM worker_leases_v1 WHERE fence=?", (fence,))
        self.db.execute("UPDATE worker_leases_v1 SET state='dispatched' WHERE fence=?", (fence,))
        self.db.execute("UPDATE worker_leases_v1 SET lease_until_ms=300 WHERE fence=?", (fence,))
        self.db.execute("UPDATE worker_leases_v1 SET state='completed',resolution='receipt' WHERE fence=?", (fence,))
        self.assertGreater(self.reserve("op-b", "b"), fence)

    def test_worker_measurement_constraints(self):
        for values in ("last_seen_ms=100", "free_cpu_slots=2", "free_cpu_slots=2,free_disk_mib=1,free_memory_mib=1", "last_seen_ms=100,free_cpu_slots=2,free_disk_mib=1,free_memory_mib=-1", "max_jobs=0"):
            with self.subTest(values=values), self.assertRaises(sqlite3.IntegrityError):
                self.db.execute(f"UPDATE trusted_workers_v1 SET {values} WHERE id='a'")
        self.db.execute("UPDATE trusted_workers_v1 SET last_seen_ms=100,free_cpu_slots=2,free_disk_mib=1,free_memory_mib=0 WHERE id='a'")
