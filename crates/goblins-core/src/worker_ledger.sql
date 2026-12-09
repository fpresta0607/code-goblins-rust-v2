-- Durable control-plane primitives. This is not a network worker transport.
CREATE TABLE IF NOT EXISTS trusted_workers_v1 (
    id TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    max_jobs INTEGER NOT NULL CHECK(max_jobs BETWEEN 1 AND 64),
    last_seen_ms INTEGER,
    free_memory_mib INTEGER CHECK(free_memory_mib >= 0),
    free_disk_mib INTEGER CHECK(free_disk_mib >= 0),
    free_cpu_slots INTEGER CHECK(free_cpu_slots >= 0),
    CHECK((last_seen_ms IS NULL AND free_memory_mib IS NULL AND free_disk_mib IS NULL AND free_cpu_slots IS NULL)
       OR (last_seen_ms IS NOT NULL AND last_seen_ms >= 0 AND free_memory_mib IS NOT NULL AND free_disk_mib IS NOT NULL AND free_cpu_slots IS NOT NULL))
);
CREATE TABLE IF NOT EXISTS worker_project_grants_v1 (
    worker_id TEXT NOT NULL REFERENCES trusted_workers_v1(id),
    project_id TEXT NOT NULL,
    PRIMARY KEY(worker_id,project_id)
);
CREATE TABLE IF NOT EXISTS worker_enrollments_v1 (
    enrollment_id TEXT PRIMARY KEY,
    worker_id TEXT UNIQUE NOT NULL REFERENCES trusted_workers_v1(id),
    public_key BLOB UNIQUE NOT NULL CHECK(length(public_key)=32),
    code_hash BLOB UNIQUE CHECK(code_hash IS NULL OR length(code_hash)=32),
    expires_at_ms INTEGER NOT NULL,
    last_sequence INTEGER NOT NULL DEFAULT 0 CHECK(last_sequence>=0)
);
CREATE TABLE IF NOT EXISTS worker_leases_v1 (
    fence INTEGER PRIMARY KEY AUTOINCREMENT,
    operation_id TEXT UNIQUE NOT NULL,
    project_id TEXT NOT NULL,
    worker_id TEXT NOT NULL REFERENCES trusted_workers_v1(id),
    request_digest TEXT NOT NULL,
    source_commit TEXT NOT NULL,
    memory_mib INTEGER NOT NULL CHECK(memory_mib > 0),
    disk_mib INTEGER NOT NULL CHECK(disk_mib > 0),
    cpu_slots INTEGER NOT NULL CHECK(cpu_slots > 0),
    reserved_at_ms INTEGER NOT NULL,
    lease_until_ms INTEGER NOT NULL CHECK(lease_until_ms > reserved_at_ms),
    state TEXT NOT NULL CHECK(state IN ('reserved','dispatched','uncertain','completed','released')),
    resolution TEXT CHECK(resolution IS NULL OR length(trim(resolution)) BETWEEN 1 AND 2048),
    CHECK((state IN ('completed','released') AND resolution IS NOT NULL) OR (state NOT IN ('completed','released') AND resolution IS NULL))
);
-- Expiry does NOT unlock a writer. A lost connection is an uncertain effect.
CREATE UNIQUE INDEX IF NOT EXISTS worker_one_writer_v1 ON worker_leases_v1(project_id)
    WHERE state IN ('reserved','dispatched','uncertain');
CREATE INDEX IF NOT EXISTS worker_reservations_v1 ON worker_leases_v1(worker_id,state);
CREATE TRIGGER IF NOT EXISTS worker_lease_no_delete_v1
    BEFORE DELETE ON worker_leases_v1 BEGIN SELECT RAISE(ABORT,'lease history is retained'); END;
CREATE TRIGGER IF NOT EXISTS worker_lease_immutable_v1
    BEFORE UPDATE ON worker_leases_v1 WHEN
        NEW.fence != OLD.fence OR NEW.operation_id != OLD.operation_id OR NEW.project_id != OLD.project_id OR
        NEW.worker_id != OLD.worker_id OR NEW.request_digest != OLD.request_digest OR NEW.source_commit != OLD.source_commit OR
        NEW.memory_mib != OLD.memory_mib OR NEW.disk_mib != OLD.disk_mib OR NEW.cpu_slots != OLD.cpu_slots OR
        NEW.reserved_at_ms != OLD.reserved_at_ms OR NEW.lease_until_ms < OLD.lease_until_ms OR
        OLD.state IN ('completed','released')
    BEGIN SELECT RAISE(ABORT,'immutable lease identity or closed lease'); END;
CREATE TRIGGER IF NOT EXISTS worker_lease_transition_v1
    BEFORE UPDATE ON worker_leases_v1 WHEN NOT (
        (OLD.state='reserved' AND NEW.state IN ('dispatched','uncertain','released')) OR
        (OLD.state='dispatched' AND NEW.state IN ('dispatched','uncertain','completed')) OR
        (OLD.state='uncertain' AND NEW.state='released')
    ) BEGIN SELECT RAISE(ABORT,'invalid lease transition'); END;
