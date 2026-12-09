use crate::state::Schema;

mod record;
mod regions;
mod reported;

pub use record::{FileEdits, QuestEdits, ReportedFile, quest_edits};
pub(crate) use record::{bind_session, observe_boundary, record_reported};
pub use regions::{LineRange, MARGIN_LINES, Region, Touched, parse_hunks, regions_close};
pub use reported::{EDITS_FILE, EditsReport, MAX_REPORT_BYTES, ReportedEdits};

pub(crate) const SCHEMA: Schema = Schema {
    module: "overlap",
    migrations: &["CREATE TABLE task_sessions_v1(
            chat_id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            started_at_ms INTEGER NOT NULL);
        CREATE INDEX task_sessions_by_task_v1 ON task_sessions_v1(task_id);
        CREATE TABLE chat_edits_v1(
            chat_id TEXT NOT NULL REFERENCES task_sessions_v1(chat_id),
            path TEXT NOT NULL,
            reported_at_ms INTEGER NOT NULL,
            PRIMARY KEY(chat_id,path)) WITHOUT ROWID;
        CREATE INDEX chat_edits_by_path_v1 ON chat_edits_v1(path);
        CREATE TABLE task_observations_v1(
            task_id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            chat_id TEXT NOT NULL,
            observed_at_ms INTEGER NOT NULL,
            files INTEGER NOT NULL,
            is_incomplete INTEGER NOT NULL CHECK(is_incomplete IN (0,1)));
        CREATE TABLE task_edits_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            path TEXT NOT NULL,
            regions TEXT CHECK(regions IS NULL OR json_valid(regions)),
            UNIQUE(task_id,path));
        CREATE INDEX task_edits_by_path_v1 ON task_edits_v1(project_id,path);"],
};
