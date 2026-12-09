use super::regions::is_recordable_path;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

pub const EDITS_FILE: &str = "edits.json";
pub const MAX_REPORTED_PATHS: usize = 256;
pub const MAX_REPORT_BYTES: usize = 256 * 1024;
const MAX_OPEN_TOOL_CALLS: usize = 512;
const MAX_PATHS_PER_TOOL_CALL: usize = 64;
const MAX_TOOL_CALL_ID: usize = 256;
const MAX_RAW_PATH: usize = 4096;
const EDITING_KINDS: [&str; 3] = ["edit", "delete", "move"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditsReport {
    pub turn_id: String,
    pub paths: Vec<String>,
    pub is_truncated: bool,
}

pub struct ReportedEdits {
    cwd: PathBuf,
    kinds: BTreeMap<String, String>,
    pending: BTreeMap<String, BTreeSet<String>>,
    report: EditsReport,
}

pub fn worktree_relative(cwd: &Path, raw: &str) -> Option<String> {
    if raw.len() > MAX_RAW_PATH || raw.chars().any(char::is_control) {
        return None;
    }
    let path = Path::new(raw);
    let relative = if path.is_absolute() {
        path.strip_prefix(cwd).ok()?
    } else {
        path
    };
    let segments = relative
        .components()
        .map(|component| match component {
            Component::Normal(segment) => segment.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let joined = segments.join("/");
    is_recordable_path(&joined).then_some(joined)
}

impl ReportedEdits {
    pub fn new(cwd: PathBuf, turn_id: String) -> Self {
        Self {
            cwd,
            kinds: BTreeMap::new(),
            pending: BTreeMap::new(),
            report: EditsReport {
                turn_id,
                paths: Vec::new(),
                is_truncated: false,
            },
        }
    }

    pub fn report(&self) -> &EditsReport {
        &self.report
    }

    pub fn observe(&mut self, update: &Value) -> bool {
        let before = (self.report.paths.len(), self.report.is_truncated);
        self.note(update);
        (self.report.paths.len(), self.report.is_truncated) != before
    }

    fn note(&mut self, update: &Value) {
        if !matches!(
            update["sessionUpdate"].as_str(),
            Some("tool_call" | "tool_call_update")
        ) {
            return;
        }
        let Some(id) = update["toolCallId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= MAX_TOOL_CALL_ID)
        else {
            return;
        };
        let is_known = self.kinds.contains_key(id) || self.pending.contains_key(id);
        if !is_known && self.kinds.len().max(self.pending.len()) >= MAX_OPEN_TOOL_CALLS {
            self.report.is_truncated = true;
            return;
        }
        if let Some(kind) = update["kind"].as_str() {
            self.kinds
                .insert(id.to_owned(), kind.chars().take(32).collect());
        }
        let is_editing = self
            .kinds
            .get(id)
            .is_some_and(|kind| EDITING_KINDS.contains(&kind.as_str()));
        let diffs = update["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["type"] == "diff")
            .filter_map(|item| item["path"].as_str());
        let locations = update["locations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|_| is_editing)
            .filter_map(|location| location["path"].as_str());
        let candidates = self.pending.entry(id.to_owned()).or_default();
        for raw in diffs.chain(locations) {
            if candidates.len() >= MAX_PATHS_PER_TOOL_CALL {
                self.report.is_truncated = true;
                break;
            }
            match worktree_relative(&self.cwd, raw) {
                Some(path) => {
                    candidates.insert(path);
                }
                None => self.report.is_truncated = true,
            }
        }
        match update["status"].as_str() {
            Some("completed") => {
                self.kinds.remove(id);
                let finished = self.pending.remove(id).unwrap_or_default();
                for path in finished {
                    if self.report.paths.contains(&path) {
                        continue;
                    }
                    if self.report.paths.len() >= MAX_REPORTED_PATHS {
                        self.report.is_truncated = true;
                        break;
                    }
                    self.report.paths.push(path);
                }
            }
            Some("failed") => {
                self.kinds.remove(id);
                self.pending.remove(id);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(tag: &str, id: &str, fields: Value) -> Value {
        let mut update = json!({"sessionUpdate": tag, "toolCallId": id});
        update
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        update
    }

    #[test]
    fn a_completed_edit_records_its_diff_and_locations_relative_to_the_worktree() {
        let mut edits = ReportedEdits::new("/work/tree".into(), "turn-1".into());

        let started = edits.observe(&tool(
            "tool_call",
            "edit",
            json!({"kind":"edit","status":"in_progress",
                "content":[{"type":"diff","path":"/work/tree/src/a.rs","oldText":"a","newText":"b"}],
                "locations":[{"path":"/work/tree/src/b.rs","line":4}]}),
        ));
        let finished = edits.observe(&tool(
            "tool_call_update",
            "edit",
            json!({"status":"completed"}),
        ));

        assert!(!started);
        assert!(finished);
        assert_eq!(edits.report().paths, ["src/a.rs", "src/b.rs"]);
        assert!(!edits.report().is_truncated);
    }

    #[test]
    fn reads_failures_and_unfinished_calls_record_nothing() {
        let mut edits = ReportedEdits::new("/work/tree".into(), "turn-1".into());

        edits.observe(&tool(
            "tool_call",
            "read",
            json!({"kind":"read","status":"completed","locations":[{"path":"/work/tree/README.md"}]}),
        ));
        edits.observe(&tool(
            "tool_call",
            "refused",
            json!({"kind":"delete","status":"pending","locations":[{"path":"/work/tree/keep.txt"}]}),
        ));
        edits.observe(&tool(
            "tool_call_update",
            "refused",
            json!({"status":"failed"}),
        ));
        edits.observe(&tool(
            "tool_call",
            "open",
            json!({"kind":"move","status":"in_progress","locations":[{"path":"/work/tree/old.txt"},{"path":"/work/tree/new.txt"}]}),
        ));
        edits.observe(&tool(
            "tool_call",
            "shell",
            json!({"kind":"execute","status":"completed","locations":[{"path":"/work/tree/run.sh"}]}),
        ));

        assert!(edits.report().paths.is_empty());
    }

    #[test]
    fn a_kind_named_only_at_the_start_still_counts_when_the_call_completes() {
        let mut edits = ReportedEdits::new("/work/tree".into(), "turn-1".into());

        edits.observe(&tool(
            "tool_call",
            "move",
            json!({"kind":"move","status":"pending"}),
        ));
        edits.observe(&tool(
            "tool_call_update",
            "move",
            json!({"status":"completed","locations":[{"path":"/work/tree/old.txt"},{"path":"new.txt"}]}),
        ));

        assert_eq!(edits.report().paths, ["new.txt", "old.txt"]);
    }

    #[test]
    fn paths_outside_the_worktree_or_into_git_are_refused_and_marked() {
        let mut edits = ReportedEdits::new("/work/tree".into(), "turn-1".into());

        edits.observe(&tool(
            "tool_call",
            "escape",
            json!({"kind":"edit","status":"completed","locations":[
                {"path":"/etc/passwd"},{"path":"/work/tree/../other/x"},{"path":"/work/tree/.git/config"},
                {"path":"/work/treehouse/x"},{"path":"line\nbreak"},{"path":"/work/tree/ok.txt"}]}),
        ));

        assert_eq!(edits.report().paths, ["ok.txt"]);
        assert!(edits.report().is_truncated);
    }

    #[test]
    fn the_report_stops_at_its_cap_and_says_so() {
        let mut edits = ReportedEdits::new("/work/tree".into(), "turn-1".into());

        for number in 0..MAX_REPORTED_PATHS + 5 {
            edits.observe(&tool(
                "tool_call",
                &format!("call-{number}"),
                json!({"kind":"edit","status":"completed","locations":[{"path":format!("/work/tree/f{number}")}]}),
            ));
        }

        assert_eq!(edits.report().paths.len(), MAX_REPORTED_PATHS);
        assert!(edits.report().is_truncated);
        assert!(serde_json::to_vec(edits.report()).unwrap().len() <= MAX_REPORT_BYTES);
    }

    #[test]
    fn worktree_relative_paths_keep_only_plain_segments() {
        let cwd = Path::new("/work/tree");

        assert_eq!(
            worktree_relative(cwd, "/work/tree/src/main.rs").as_deref(),
            Some("src/main.rs")
        );
        assert_eq!(
            worktree_relative(cwd, "src/lib.rs").as_deref(),
            Some("src/lib.rs")
        );
        for raw in [
            "/work/tree",
            "/work",
            "./x",
            "src/../x",
            "/work/tree/.git/HEAD",
        ] {
            assert_eq!(worktree_relative(cwd, raw), None, "{raw}");
        }
    }
}
