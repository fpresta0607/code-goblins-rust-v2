use crate::{state::Schema, tasks::TaskState};

mod admission;
mod assignment;
mod claims;
mod context;
mod hold;
mod pass;
mod record;
mod regions;
mod reported;
mod ring;
mod text;

pub(crate) use admission::Admission;
pub use assignment::{Assignment, AssignmentChoice, MAX_REASON_BYTES, validate_assignment};
pub use claims::{Claim, MAX_CLAIMS, claims_overlap, parse_claims};
pub use context::{PendingChange, PendingChanges};
pub(crate) use context::{digest, pending_changes};
pub use hold::{Hold, OverlapView, overlap_hold};
pub use pass::{
    DecidedBy, OverlapDecisionRecord, OverlapDecisionRequest, OverlapRecord, QuestRegions, decide,
};
pub(crate) use pass::{hold, mark_woken, pass, wake_news};
pub use record::{FileEdits, QuestEdits, ReportedFile, quest_edits};
pub(crate) use record::{bind_session, observe_boundary, record_reported};
pub use regions::{LineRange, MARGIN_LINES, Region, Touched, parse_hunks, regions_close};
pub use reported::{EDITS_FILE, EditsReport, MAX_REPORT_BYTES, ReportedEdits};
pub(crate) use text::{is_plain_line, quoted};

pub(crate) const SCHEMA: Schema = Schema {
    module: "overlap",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS task_sessions_v1(
            chat_id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            started_at_ms INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS task_sessions_by_task_v1 ON task_sessions_v1(task_id);
        CREATE TABLE IF NOT EXISTS chat_edits_v1(
            chat_id TEXT NOT NULL REFERENCES task_sessions_v1(chat_id),
            path TEXT NOT NULL,
            reported_at_ms INTEGER NOT NULL,
            PRIMARY KEY(chat_id,path)) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS chat_edits_by_path_v1 ON chat_edits_v1(path);
        CREATE TABLE IF NOT EXISTS task_observations_v1(
            task_id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            chat_id TEXT NOT NULL,
            observed_at_ms INTEGER NOT NULL,
            files INTEGER NOT NULL,
            is_incomplete INTEGER NOT NULL CHECK(is_incomplete IN (0,1)));
        CREATE TABLE IF NOT EXISTS task_edits_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            path TEXT NOT NULL,
            regions TEXT CHECK(regions IS NULL OR json_valid(regions)),
            UNIQUE(task_id,path));
        CREATE INDEX IF NOT EXISTS task_edits_by_path_v1 ON task_edits_v1(project_id,path);",
        "CREATE TABLE edit_overlaps_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id TEXT NOT NULL,
            first_task_id TEXT NOT NULL,
            second_task_id TEXT NOT NULL,
            path TEXT NOT NULL,
            first_regions TEXT CHECK(first_regions IS NULL OR json_valid(first_regions)),
            second_regions TEXT CHECK(second_regions IS NULL OR json_valid(second_regions)),
            detected_at_ms INTEGER NOT NULL,
            CHECK(first_task_id<second_task_id),
            UNIQUE(first_task_id,second_task_id));
        CREATE INDEX edit_overlaps_by_second_v1 ON edit_overlaps_v1(second_task_id);
        CREATE TRIGGER edit_overlaps_no_update BEFORE UPDATE ON edit_overlaps_v1
            BEGIN SELECT RAISE(ABORT,'an overlap is recorded once'); END;
        CREATE TABLE edit_overlap_decisions_v1(
            overlap_seq INTEGER PRIMARY KEY REFERENCES edit_overlaps_v1(seq),
            continues_task_id TEXT NOT NULL,
            decided_by TEXT NOT NULL CHECK(decided_by IN ('ceo','owner')),
            reason TEXT NOT NULL,
            decided_at_ms INTEGER NOT NULL);
        CREATE TRIGGER edit_overlap_decisions_no_update BEFORE UPDATE ON edit_overlap_decisions_v1
            BEGIN SELECT RAISE(ABORT,'an overlap is decided once'); END;
        CREATE TABLE edit_overlap_cursors_v1(
            name TEXT PRIMARY KEY CHECK(name IN ('pass','wake')),
            seq INTEGER NOT NULL);
        INSERT INTO edit_overlap_cursors_v1(name,seq) VALUES
            ('pass',(SELECT COALESCE(MAX(seq),0) FROM task_edits_v1)),('wake',0);",
        "ALTER TABLE task_observations_v1 ADD COLUMN incomplete_reason TEXT;",
        "CREATE TABLE edit_overlap_decisions_v2(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            overlap_seq INTEGER NOT NULL REFERENCES edit_overlaps_v1(seq),
            continues_task_id TEXT NOT NULL,
            decided_by TEXT NOT NULL CHECK(decided_by IN ('ceo','owner')),
            reason TEXT NOT NULL,
            decided_at_ms INTEGER NOT NULL,
            UNIQUE(overlap_seq,decided_by));
        INSERT INTO edit_overlap_decisions_v2(overlap_seq,continues_task_id,decided_by,reason,decided_at_ms)
            SELECT overlap_seq,continues_task_id,decided_by,reason,decided_at_ms
            FROM edit_overlap_decisions_v1 ORDER BY overlap_seq;
        DROP TABLE edit_overlap_decisions_v1;
        CREATE TRIGGER edit_overlap_decisions_v2_no_update BEFORE UPDATE ON edit_overlap_decisions_v2
            BEGIN SELECT RAISE(ABORT,'a decision is recorded once'); END;",
        "CREATE TABLE edit_overlap_running_v1(task_id TEXT PRIMARY KEY) WITHOUT ROWID;",
        "ALTER TABLE task_observations_v1 ADD COLUMN is_incomplete_woken INTEGER NOT NULL DEFAULT 0;
        CREATE INDEX task_observations_unwoken_v1 ON task_observations_v1(project_id)
            WHERE is_incomplete=1 AND is_incomplete_woken=0;",
        "ALTER TABLE task_observations_v1 ADD COLUMN snapshot TEXT;
        CREATE INDEX task_edits_latest_v1 ON task_edits_v1(task_id,seq);",
    ],
};

const RUNNING: [TaskState; 5] = [
    TaskState::Planning,
    TaskState::Implementing,
    TaskState::Verifying,
    TaskState::Repairing,
    TaskState::Reviewing,
];

const ACTIVE: [TaskState; 7] = [
    TaskState::Preparing,
    TaskState::Planning,
    TaskState::Implementing,
    TaskState::Verifying,
    TaskState::Repairing,
    TaskState::Reviewing,
    TaskState::Cancelling,
];

const LIVE: [TaskState; 9] = [
    TaskState::Preparing,
    TaskState::Planning,
    TaskState::Implementing,
    TaskState::Verifying,
    TaskState::Repairing,
    TaskState::Reviewing,
    TaskState::Cancelling,
    TaskState::NeedsAttention,
    TaskState::Uncertain,
];

fn state_list(states: &[TaskState]) -> crate::state::Result<String> {
    Ok(states
        .iter()
        .map(|state| match serde_json::to_value(state)? {
            serde_json::Value::String(name) => Ok(format!("'{name}'")),
            _ => Err(crate::state::StateError::InvalidInput(
                "a task state is stored by its name".into(),
            )),
        })
        .collect::<crate::state::Result<Vec<_>>>()?
        .join(","))
}

#[cfg(test)]
mod tests {
    use super::{SCHEMA, pass::overlaps_of};
    use crate::state::StateStore;
    use rusqlite::Connection;

    const TABLES_OF_THIS_MODULE: [&str; 9] = [
        "chat_edits_v1",
        "task_sessions_v1",
        "task_observations_v1",
        "task_edits_v1",
        "edit_overlap_decisions_v2",
        "edit_overlaps_v1",
        "edit_overlap_cursors_v1",
        "edit_overlap_running_v1",
        "overlap_schema",
    ];

    type DecisionRow = (i64, i64, String, String, String, i64);
    type InForce = Option<(String, String, String)>;

    fn stored(db: &Connection) -> (i64, Vec<DecisionRow>, Vec<InForce>, bool) {
        let version = db
            .query_row("SELECT version FROM overlap_schema", [], |row| row.get(0))
            .unwrap();
        let rows = db
            .prepare(
                "SELECT seq,overlap_seq,continues_task_id,decided_by,reason,decided_at_ms
                 FROM edit_overlap_decisions_v2 ORDER BY seq",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let in_force = ["quest-a", "quest-d"]
            .into_iter()
            .flat_map(|task_id| overlaps_of(db, task_id).unwrap())
            .map(|overlap| {
                overlap
                    .decision
                    .map(|decision| (decision.continues, decision.decided_by, decision.reason))
            })
            .collect();
        let is_old_table_kept = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='edit_overlap_decisions_v1')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        (version, rows, in_force, is_old_table_kept)
    }

    #[test]
    fn decisions_stored_before_the_owner_could_overrule_move_to_the_new_table_once() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        drop(StateStore::open(&path).unwrap());
        let db = Connection::open(&path).unwrap();
        for table in TABLES_OF_THIS_MODULE {
            db.execute_batch(&format!("DROP TABLE {table};")).unwrap();
        }
        for migration in &SCHEMA.migrations[..3] {
            db.execute_batch(migration).unwrap();
        }
        db.execute_batch(
            "CREATE TABLE overlap_schema(singleton INTEGER PRIMARY KEY CHECK(singleton=1),version INTEGER NOT NULL);
             INSERT INTO overlap_schema VALUES(1,3);
             INSERT INTO edit_overlaps_v1(project_id,first_task_id,second_task_id,path,first_regions,second_regions,detected_at_ms)
             VALUES('alpha','quest-a','quest-b','src/form.rs',NULL,NULL,1),
                   ('alpha','quest-a','quest-c','src/form.rs',NULL,NULL,2),
                   ('beta','quest-d','quest-e','notes.md',NULL,NULL,3);
             INSERT INTO edit_overlap_decisions_v1(overlap_seq,continues_task_id,decided_by,reason,decided_at_ms)
             VALUES(1,'quest-a','ceo','Quest A owns the form.',4),
                   (3,'quest-e','owner','The owner chose E.',5);",
        )
        .unwrap();

        drop(StateStore::open(&path).unwrap());
        let migrated = stored(&db);
        drop(StateStore::open(&path).unwrap());
        let reopened = stored(&db);

        let text = |value: &str| value.to_owned();
        assert_eq!(migrated.0, SCHEMA.migrations.len() as i64);
        assert_eq!(
            migrated.1,
            vec![
                (
                    1,
                    1,
                    text("quest-a"),
                    text("ceo"),
                    text("Quest A owns the form."),
                    4
                ),
                (
                    2,
                    3,
                    text("quest-e"),
                    text("owner"),
                    text("The owner chose E."),
                    5
                ),
            ]
        );
        assert_eq!(
            migrated.2,
            vec![
                Some((text("quest-a"), text("ceo"), text("Quest A owns the form."))),
                None,
                Some((text("quest-e"), text("owner"), text("The owner chose E."))),
            ]
        );
        assert!(!migrated.3);
        assert_eq!(reopened, migrated);
    }
}
