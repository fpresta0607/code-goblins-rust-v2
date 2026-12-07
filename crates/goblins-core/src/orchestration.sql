-- A minimal temporal projection of authoritative orchestration records.
-- The triggers share each source mutation's SQLite transaction.
-- A baseline records only what was observed at migration, not fabricated history.
CREATE TABLE IF NOT EXISTS orchestration_events_v1 (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT,
    kind TEXT NOT NULL CHECK(kind IN ('task','session','turn','takeover')),
    parent_id TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    state TEXT NOT NULL,
    session_id TEXT,
    reservation_held INTEGER,
    source_updated_at_ms INTEGER NOT NULL,
    observed_at_ms INTEGER NOT NULL,
    baseline INTEGER NOT NULL CHECK(baseline IN (0,1))
);
CREATE INDEX IF NOT EXISTS orchestration_entity_v1
ON orchestration_events_v1(kind,parent_id,entity_id,seq DESC);
CREATE INDEX IF NOT EXISTS orchestration_project_v1
ON orchestration_events_v1(project_id,seq);
CREATE TRIGGER IF NOT EXISTS orchestration_no_update_v1
BEFORE UPDATE ON orchestration_events_v1
BEGIN SELECT RAISE(ABORT,'orchestration observations are append-only'); END;
CREATE TRIGGER IF NOT EXISTS orchestration_no_delete_v1
BEFORE DELETE ON orchestration_events_v1
BEGIN SELECT RAISE(ABORT,'orchestration observations are append-only'); END;

-- The random installation namespace prevents collisions on shared Redis.
CREATE TABLE IF NOT EXISTS orchestration_meta_v1 (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    namespace TEXT NOT NULL,
    revision INTEGER NOT NULL
);
INSERT OR IGNORE INTO orchestration_meta_v1 VALUES(1,lower(hex(randomblob(32))),0);
CREATE TABLE IF NOT EXISTS orchestration_cache_digests_v1 (
    scope TEXT PRIMARY KEY,
    revision INTEGER NOT NULL,
    digest TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS orchestration_revision_event_v1
AFTER INSERT ON orchestration_events_v1
BEGIN UPDATE orchestration_meta_v1 SET revision=revision+1 WHERE singleton=1; END;
CREATE TRIGGER IF NOT EXISTS orchestration_revision_project_v1
AFTER INSERT ON projects_v1
BEGIN UPDATE orchestration_meta_v1 SET revision=revision+1 WHERE singleton=1; END;
CREATE TRIGGER IF NOT EXISTS orchestration_revision_archive_v1
AFTER INSERT ON project_archives_v1
BEGIN UPDATE orchestration_meta_v1 SET revision=revision+1 WHERE singleton=1; END;
CREATE TRIGGER IF NOT EXISTS orchestration_revision_unarchive_v1
AFTER DELETE ON project_archives_v1
BEGIN UPDATE orchestration_meta_v1 SET revision=revision+1 WHERE singleton=1; END;

-- The current index is derived in the same transaction as every observation.
CREATE TABLE IF NOT EXISTS orchestration_current_v1 (
    kind TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    seq INTEGER NOT NULL REFERENCES orchestration_events_v1(seq),
    PRIMARY KEY(kind,parent_id,entity_id)
);
INSERT INTO orchestration_current_v1(kind,parent_id,entity_id,seq)
SELECT kind,parent_id,entity_id,MAX(seq) FROM orchestration_events_v1
GROUP BY kind,parent_id,entity_id
ON CONFLICT(kind,parent_id,entity_id) DO UPDATE SET seq=excluded.seq
WHERE excluded.seq > orchestration_current_v1.seq;
CREATE TRIGGER IF NOT EXISTS orchestration_current_update_v1
AFTER INSERT ON orchestration_events_v1
BEGIN
    INSERT INTO orchestration_current_v1(kind,parent_id,entity_id,seq)
    VALUES(NEW.kind,NEW.parent_id,NEW.entity_id,NEW.seq)
    ON CONFLICT(kind,parent_id,entity_id) DO UPDATE SET seq=excluded.seq
    WHERE excluded.seq > orchestration_current_v1.seq;
END;

INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
SELECT json_extract(s.stored,'$.record.project_id'),
       'task',
       '',
       s.id,
       json_extract(s.stored,'$.record.state'),
       NULL,
       NULL,
       json_extract(s.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       1
FROM autonomous_tasks_v1 s
WHERE NOT EXISTS (SELECT 1 FROM orchestration_events_v1 e WHERE e.kind='task' AND e.parent_id='' AND e.entity_id=s.id);

CREATE TRIGGER IF NOT EXISTS orchestration_task_insert_v1
AFTER INSERT ON autonomous_tasks_v1
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT json_extract(NEW.stored,'$.record.project_id'),
       'task',
       '',
       NEW.id,
       json_extract(NEW.stored,'$.record.state'),
       NULL,
       NULL,
       json_extract(NEW.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='task' AND e.parent_id='' AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.stored,'$.record.state')
          AND e.project_id IS json_extract(NEW.stored,'$.record.project_id')
          AND e.session_id IS NULL
          AND e.reservation_held IS NULL
    );
END;

CREATE TRIGGER IF NOT EXISTS orchestration_task_update_v1
AFTER UPDATE ON autonomous_tasks_v1
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT json_extract(NEW.stored,'$.record.project_id'),
       'task',
       '',
       NEW.id,
       json_extract(NEW.stored,'$.record.state'),
       NULL,
       NULL,
       json_extract(NEW.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='task' AND e.parent_id='' AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.stored,'$.record.state')
          AND e.project_id IS json_extract(NEW.stored,'$.record.project_id')
          AND e.session_id IS NULL
          AND e.reservation_held IS NULL
    );
END;

INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
SELECT (SELECT p.id FROM projects_v1 p WHERE p.cwd=json_extract(s.data,'$.record.cwd')),
       'session',
       '',
       s.id,
       json_extract(s.data,'$.record.launch_state'),
       s.id,
       json_extract(s.data,'$.record.reservation_held'),
       json_extract(s.data,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       1
FROM sessions s
WHERE NOT EXISTS (SELECT 1 FROM orchestration_events_v1 e WHERE e.kind='session' AND e.parent_id='' AND e.entity_id=s.id);

CREATE TRIGGER IF NOT EXISTS orchestration_session_insert_v1
AFTER INSERT ON sessions
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT (SELECT p.id FROM projects_v1 p WHERE p.cwd=json_extract(NEW.data,'$.record.cwd')),
       'session',
       '',
       NEW.id,
       json_extract(NEW.data,'$.record.launch_state'),
       NEW.id,
       json_extract(NEW.data,'$.record.reservation_held'),
       json_extract(NEW.data,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='session' AND e.parent_id='' AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.data,'$.record.launch_state')
          AND e.project_id IS (SELECT p.id FROM projects_v1 p WHERE p.cwd=json_extract(NEW.data,'$.record.cwd'))
          AND e.session_id IS NEW.id
          AND e.reservation_held IS json_extract(NEW.data,'$.record.reservation_held')
    );
END;

CREATE TRIGGER IF NOT EXISTS orchestration_session_update_v1
AFTER UPDATE ON sessions
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT (SELECT p.id FROM projects_v1 p WHERE p.cwd=json_extract(NEW.data,'$.record.cwd')),
       'session',
       '',
       NEW.id,
       json_extract(NEW.data,'$.record.launch_state'),
       NEW.id,
       json_extract(NEW.data,'$.record.reservation_held'),
       json_extract(NEW.data,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='session' AND e.parent_id='' AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.data,'$.record.launch_state')
          AND e.project_id IS (SELECT p.id FROM projects_v1 p WHERE p.cwd=json_extract(NEW.data,'$.record.cwd'))
          AND e.session_id IS NEW.id
          AND e.reservation_held IS json_extract(NEW.data,'$.record.reservation_held')
    );
END;

INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
SELECT (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=s.chat_id),
       'turn',
       s.chat_id,
       s.id,
       json_extract(s.stored,'$.record.state'),
       json_extract(s.stored,'$.record.session_id'),
       NULL,
       json_extract(s.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       1
FROM harness_turns s
WHERE NOT EXISTS (SELECT 1 FROM orchestration_events_v1 e WHERE e.kind='turn' AND e.parent_id=s.chat_id AND e.entity_id=s.id);

CREATE TRIGGER IF NOT EXISTS orchestration_turn_insert_v1
AFTER INSERT ON harness_turns
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id),
       'turn',
       NEW.chat_id,
       NEW.id,
       json_extract(NEW.stored,'$.record.state'),
       json_extract(NEW.stored,'$.record.session_id'),
       NULL,
       json_extract(NEW.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='turn' AND e.parent_id=NEW.chat_id AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.stored,'$.record.state')
          AND e.project_id IS (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id)
          AND e.session_id IS json_extract(NEW.stored,'$.record.session_id')
          AND e.reservation_held IS NULL
    );
END;

CREATE TRIGGER IF NOT EXISTS orchestration_turn_update_v1
AFTER UPDATE ON harness_turns
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id),
       'turn',
       NEW.chat_id,
       NEW.id,
       json_extract(NEW.stored,'$.record.state'),
       json_extract(NEW.stored,'$.record.session_id'),
       NULL,
       json_extract(NEW.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='turn' AND e.parent_id=NEW.chat_id AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.stored,'$.record.state')
          AND e.project_id IS (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id)
          AND e.session_id IS json_extract(NEW.stored,'$.record.session_id')
          AND e.reservation_held IS NULL
    );
END;

INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
SELECT (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=s.chat_id),
       'takeover',
       s.chat_id,
       s.id,
       json_extract(s.stored,'$.record.state'),
       json_extract(s.stored,'$.record.session_id'),
       NULL,
       json_extract(s.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       1
FROM harness_takeovers s
WHERE NOT EXISTS (SELECT 1 FROM orchestration_events_v1 e WHERE e.kind='takeover' AND e.parent_id=s.chat_id AND e.entity_id=s.id);

CREATE TRIGGER IF NOT EXISTS orchestration_takeover_insert_v1
AFTER INSERT ON harness_takeovers
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id),
       'takeover',
       NEW.chat_id,
       NEW.id,
       json_extract(NEW.stored,'$.record.state'),
       json_extract(NEW.stored,'$.record.session_id'),
       NULL,
       json_extract(NEW.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='takeover' AND e.parent_id=NEW.chat_id AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.stored,'$.record.state')
          AND e.project_id IS (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id)
          AND e.session_id IS json_extract(NEW.stored,'$.record.session_id')
          AND e.reservation_held IS NULL
    );
END;

CREATE TRIGGER IF NOT EXISTS orchestration_takeover_update_v1
AFTER UPDATE ON harness_takeovers
BEGIN
    INSERT INTO orchestration_events_v1(project_id,kind,parent_id,entity_id,state,session_id,reservation_held,source_updated_at_ms,observed_at_ms,baseline)
    SELECT (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id),
       'takeover',
       NEW.chat_id,
       NEW.id,
       json_extract(NEW.stored,'$.record.state'),
       json_extract(NEW.stored,'$.record.session_id'),
       NULL,
       json_extract(NEW.stored,'$.record.updated_at_ms'),
       (CAST(strftime('%s','now') AS INTEGER)*1000 + CAST(substr(strftime('%f','now'),4,3) AS INTEGER)),
       0
    WHERE NOT EXISTS (
        SELECT 1 FROM orchestration_events_v1 e
        WHERE e.seq=(SELECT MAX(e.seq) FROM orchestration_events_v1 e WHERE e.kind='takeover' AND e.parent_id=NEW.chat_id AND e.entity_id=NEW.id)
          AND e.state IS json_extract(NEW.stored,'$.record.state')
          AND e.project_id IS (SELECT p.id FROM harness_chats c JOIN projects_v1 p ON p.cwd=json_extract(c.stored,'$.spec.cwd') WHERE c.id=NEW.chat_id)
          AND e.session_id IS json_extract(NEW.stored,'$.record.session_id')
          AND e.reservation_held IS NULL
    );
END;
