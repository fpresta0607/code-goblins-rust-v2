//! Explicit commit and merge operations around Git and GitHub CLI. Durable
//! intent is recorded before effects; an ambiguous response is never replayed.

use super::*;
use crate::{
    checking::{self, CheckingTier},
    rules::{self, RuleDecisions},
};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitRequest {
    pub operation_id: String,
    pub branch: String,
    pub message: String,
    pub expected_fingerprint: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<Uuid>,
    pub operation_id: String,
    pub project_id: String,
    pub branch: String,
    pub state: String,
    pub head: Option<String>,
    pub fingerprint: String,
    pub error: Option<String>,
    pub fence: u64,
    pub created_at_ms: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeRequest {
    pub operation_id: String,
    pub ship_operation_id: String,
    pub gate_id: String,
    pub expected_head: String,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<Uuid>,
    pub operation_id: String,
    pub project_id: String,
    pub gate_id: String,
    pub head: String,
    pub url: String,
    pub state: String,
    pub auto: bool,
    pub error: Option<String>,
    pub fence: u64,
    pub created_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_onto: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveFile {
    pub operation_id: String,
    pub path: String,
    pub expected_sha256: String,
    pub content: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installation_id: Option<Uuid>,
    path: String,
    sha256: String,
    state: String,
    error: Option<String>,
    staged: String,
}

pub(crate) const SCHEMA: Schema = Schema {
    module: "delivery",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS delivery_operations_v1(kind TEXT NOT NULL,project_id TEXT NOT NULL,operation_id TEXT NOT NULL,digest TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),PRIMARY KEY(kind,project_id,operation_id));",
    ],
};

pub(super) async fn initialize(store: &StateStore, projects: &ProjectService) -> Result<()> {
    let pending = store.call(|db,_| {
        let mut statement=db.prepare("SELECT kind,project_id,operation_id,data FROM delivery_operations_v1 WHERE json_extract(data,'$.state')='pending'")?;
        Ok(statement.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?.collect::<std::result::Result<Vec<_>,_>>()?)
    }).await?;
    for (kind, project, id, text) in pending {
        let mut value: Value = serde_json::from_str(&text)?;
        let mut error = "controller restarted during this operation; inspect its outcome before taking another action".to_owned();
        if kind == "file" {
            let saved: SavedFile = serde_json::from_value(value.clone())?;
            if let Err(failure) = projects
                .remove_staged(&project, &saved.path, &saved.staged)
                .await
            {
                error = format!(
                    "{error}; its staged copy {} was not removed: {failure:#}",
                    saved.staged
                );
            }
        }
        value["state"] = Value::String("uncertain".into());
        value["error"] = Value::String(error);
        store
            .call(move |db, _| {
                db.execute(
                    "UPDATE delivery_operations_v1 SET data=?4 WHERE kind=?1 AND project_id=?2 AND operation_id=?3",
                    params![kind, project, id, value.to_string()],
                )?;
                Ok(())
            })
            .await?;
    }
    Ok(())
}

impl GateService {
    pub(super) fn commit_message(&self, message: &str) -> String {
        format!(
            "{}\n\nGoblins-Installation: {}\n",
            message.trim_end(),
            self.sessions.installation_id()
        )
    }

    pub async fn commit(&self, project_id: &str, request: CommitRequest) -> Result<CommitRecord> {
        validate_id(&request.operation_id)?;
        bounded_text(&request.branch, 256, false)?;
        bounded_text(&request.message, 64 * 1024, false)?;
        self.store
            .call(|db, _| crate::away::require_readable(db))
            .await?;
        let project = self.projects.get(project_id).await?;
        let repo = self.projects.repo(&project.cwd).await?;
        ensure!(
            !is_default_branch(&repo, &request.branch).await?,
            "use a task branch for the commit"
        );
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let _guard = self.shipping.lock().await;
        if let Some((old, data)) = self
            .delivery_record("commit", project_id, &request.operation_id)
            .await?
        {
            ensure!(
                old == digest,
                "commit operation id belongs to another request"
            );
            return Ok(serde_json::from_value(data)?);
        }
        self.ensure_writers_idle(&project.cwd, None).await?;
        self.assert_content(&repo, &request.expected_fingerprint)
            .await?;
        git_read(
            &repo,
            &["check-ref-format", "--branch", &request.branch],
            4096,
        )
        .await?
        .checked()?;
        let inspected = repo.clone();
        let info = tokio::task::spawn_blocking(move || workspace::inspect(&inspected)).await??;
        if info.branch.as_deref() != Some(&request.branch) {
            let reference = format!("refs/heads/{}", request.branch);
            let existing = git_read(
                &repo,
                &["show-ref", "--verify", "--quiet", &reference],
                4096,
            )
            .await?;
            ensure!(
                existing.status == 1,
                "target branch already exists; select it explicitly before committing"
            );
        }
        let mut record = CommitRecord {
            installation_id: Some(self.sessions.installation_id()),
            operation_id: request.operation_id.clone(),
            project_id: project_id.into(),
            branch: request.branch.clone(),
            state: "pending".into(),
            head: None,
            fingerprint: request.expected_fingerprint.clone(),
            error: None,
            fence: 0,
            created_at_ms: now_ms(),
        };
        record.fence = self
            .delivery_intent(
                "commit",
                project_id,
                &request.operation_id,
                &digest,
                serde_json::to_value(&record)?,
            )
            .await?;
        let result = async {
            self.assert_delivery_fence(record.fence).await?;
            self.assert_content(&repo, &request.expected_fingerprint)
                .await?;
            if info.branch.as_deref() != Some(&request.branch) {
                git_read(&repo, &["switch", "-c", &request.branch], 64 * 1024)
                    .await?
                    .checked()?;
            }
            git_read(&repo, &["add", "--all", "--"], 64 * 1024)
                .await?
                .checked()?;
            self.assert_content(&repo, &request.expected_fingerprint)
                .await?;
            self.assert_delivery_fence(record.fence).await?;
            let directory = self.sessions.state_dir.join("shipping");
            crate::controller::private_dir(&directory)?;
            let file = private_text(&directory, &self.commit_message(&request.message))?;
            let result = git_read(
                &repo,
                &[
                    "commit",
                    "--file",
                    file.to_str().context("non-UTF-8 commit message path")?,
                ],
                128 * 1024,
            )
            .await;
            let _ = std::fs::remove_file(file);
            result?.checked()?;
            self.assert_content(&repo, &request.expected_fingerprint)
                .await?;
            let inspected = repo.clone();
            let after =
                tokio::task::spawn_blocking(move || workspace::inspect(&inspected)).await??;
            ensure!(
                after.branch.as_deref() == Some(request.branch.as_str()),
                "branch changed while committing"
            );
            ensure!(
                git_read(
                    &repo,
                    &[
                        "status",
                        "--porcelain",
                        "--untracked-files=normal",
                        "--ignore-submodules=all",
                    ],
                    128 * 1024
                )
                .await?
                .checked()?
                .is_empty(),
                "worktree changed while committing"
            );
            after.head.context("commit did not produce a HEAD")
        }
        .await;
        match result {
            Ok(head) => {
                record.state = "committed".into();
                record.head = Some(head);
            }
            Err(error) => {
                record.state = "uncertain".into();
                record.error = Some(format!(
                    "commit stopped after durable intent; inspect Git status and log before another commit: {error:#}"
                ));
            }
        }
        self.save_delivery(
            "commit",
            project_id,
            &request.operation_id,
            serde_json::to_value(&record)?,
        )
        .await?;
        Ok(record)
    }

    pub async fn save_file(
        &self,
        project_id: &str,
        request: SaveFile,
    ) -> Result<crate::projects::FileContent> {
        validate_id(&request.operation_id)?;
        ensure!(
            request.expected_sha256.len() == 64
                && request
                    .expected_sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "expected_sha256 is a SHA-256 digest in lowercase hexadecimal"
        );
        ensure!(
            request.content.len() <= crate::projects::MAX_TEXT && !request.content.contains('\0'),
            "a saved file holds at most 512 KiB of text without NUL"
        );
        let project = self.projects.get(project_id).await?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let _guard = self.shipping.lock().await;
        if let Some((old, data)) = self
            .delivery_record("file", project_id, &request.operation_id)
            .await?
        {
            ensure!(
                old == digest,
                "file save operation id belongs to another request"
            );
            let saved: SavedFile = serde_json::from_value(data)?;
            let current = self.projects.read_file(project_id, &saved.path).await?;
            if saved.state != "saved" || current.sha256 != saved.sha256 {
                return Err(StateError::Conflict(
                    "this save did not finish, or the file changed since; read it again".into(),
                )
                .into());
            }
            return Ok(current);
        }
        let _saving = self.sessions.mark_saving(&project.cwd).await;
        if self.has_active_writer(&project.cwd, None).await? {
            return Err(StateError::Conflict(
                "a session is working in this folder; wait for it to finish or edit in an isolated worktree".into(),
            )
            .into());
        }
        if self
            .projects
            .editable_file_digest(project_id, &request.path)
            .await?
            != request.expected_sha256
        {
            return Err(StateError::Conflict(
                "the file changed since it was read; read it again".into(),
            )
            .into());
        }
        let mut saved = SavedFile {
            installation_id: Some(self.sessions.installation_id()),
            path: request.path.clone(),
            sha256: hex::encode(Sha256::digest(request.content.as_bytes())),
            state: "pending".into(),
            error: None,
            staged: format!(
                "{}{}",
                crate::projects::STAGED_PREFIX,
                Uuid::new_v4().simple()
            ),
        };
        let (key, intent) = (
            (
                project_id.to_owned(),
                request.operation_id.clone(),
                digest.clone(),
            ),
            serde_json::to_string(&saved)?,
        );
        self.store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO delivery_operations_v1(kind,project_id,operation_id,digest,data) VALUES('file',?1,?2,?3,?4)",
                    params![key.0, key.1, key.2, intent],
                )?;
                Ok(())
            })
            .await?;
        let gates = self.mutations.lock().await;
        for mut gate in self
            .select(
                "SELECT data FROM gates_v1 WHERE project_id=?1 AND json_extract(data,'$.record.status')='passed'",
                vec![project_id.to_owned()],
            )
            .await?
        {
            gate.record.status = "stale".into();
            gate.record.error =
                Some("a file was saved after this verification; run it again".into());
            gate.record.updated_at_ms = now_ms();
            self.save(&gate).await?;
        }
        drop(gates);
        let written = self
            .projects
            .replace_file(
                project_id,
                &request.path,
                &saved.staged,
                &request.expected_sha256,
                &request.content,
            )
            .await;
        match &written {
            Ok(()) => saved.state = "saved".into(),
            Err(error)
                if matches!(
                    error.downcast_ref::<StateError>(),
                    Some(StateError::Conflict(_))
                ) =>
            {
                saved.state = "refused".into();
                saved.error = Some(error.to_string());
            }
            Err(error) => {
                saved.state = "uncertain".into();
                saved.error = Some(format!(
                    "the save stopped part way; read the file before saving again: {error}"
                ));
            }
        }
        self.save_delivery(
            "file",
            project_id,
            &request.operation_id,
            serde_json::to_value(&saved)?,
        )
        .await?;
        written?;
        Ok(crate::projects::FileContent {
            path: request.path,
            content: request.content,
            sha256: saved.sha256,
        })
    }

    pub async fn commit_status(
        &self,
        project_id: &str,
        operation_id: &str,
    ) -> Result<CommitRecord> {
        self.projects.get(project_id).await?;
        let (_, value) = self
            .delivery_record("commit", project_id, operation_id)
            .await?
            .ok_or(OperationNotFound)?;
        Ok(serde_json::from_value(value)?)
    }

    pub async fn merge(&self, project_id: &str, request: MergeRequest) -> Result<MergeRecord> {
        validate_id(&request.operation_id)?;
        validate_id(&request.ship_operation_id)?;
        if let Some(subject) = &request.subject {
            bounded_text(subject, 256, false)?;
        }
        if let Some(body) = &request.body {
            bounded_text(body, 64 * 1024, true)?;
        }
        ensure!(
            !request.auto,
            "Goblins does not arm auto-merge for future unverified commits; request a merge of the verified HEAD with auto=false"
        );
        self.store
            .call(|db, _| crate::away::require_readable(db))
            .await?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let _guard = self.shipping.lock().await;
        if let Some((old, data)) = self
            .delivery_record("merge", project_id, &request.operation_id)
            .await?
        {
            ensure!(
                old == digest,
                "merge operation id belongs to another request"
            );
            return Ok(serde_json::from_value(data)?);
        }
        let project = self.projects.get(project_id).await?;
        let gate = self.assert_fresh(project_id, &request.gate_id).await?;
        ensure!(
            gate.head.as_deref() == Some(request.expected_head.as_str()),
            "merge must reference a created PR and its freshly verified exact HEAD"
        );
        let merged = project_id.to_owned();
        let owners = self
            .store
            .call(move |db, _| crate::tasks::checkout_owner(db, &merged))
            .await?;
        let mut held = vec![project_id.to_owned()];
        held.extend(owners.iter().map(|owner| owner.project_id.clone()));
        if let Some((project_id, hold)) = self
            .store
            .call(move |db, _| {
                for project_id in held {
                    if let Some(hold) = crate::tasks::read_hold(db, &project_id)? {
                        return Ok(Some((project_id, hold)));
                    }
                }
                Ok(None)
            })
            .await?
        {
            return Err(MergeHeld {
                project_id,
                reason: hold.reason,
            }
            .into());
        }
        let decisions = RuleDecisions::open(self.store.clone()).await?;
        for owner in owners {
            let tier = owner
                .checking
                .as_ref()
                .map_or(CheckingTier::Critical, |checking| checking.tier);
            if !checking::requires_owner(tier) {
                continue;
            }
            let sha256 = rules::critical_merge_digest(
                &owner.project_id,
                &owner.task_id,
                &request.gate_id,
                &request.expected_head,
            );
            if decisions
                .approved(&owner.project_id)
                .await?
                .contains(&sha256)
            {
                continue;
            }
            let reason = match owner.checking {
                None => "Critical because it has no recorded tier".to_owned(),
                Some(checking) => format!(
                    "Critical: {}",
                    checking
                        .reasons
                        .into_iter()
                        .chain(checking.raises.into_iter().flat_map(|raise| raise.reasons))
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
            };
            return Err(CriticalMergeRefused {
                task_id: owner.task_id,
                project_id: owner.project_id,
                reason,
                head: request.expected_head,
                sha256,
            }
            .into());
        }
        let ship = self
            .ship_status(project_id, &request.ship_operation_id)
            .await?;
        ensure!(
            ship.state == "created" && ship.head == request.expected_head,
            "merge must reference a created PR and its freshly verified exact HEAD"
        );
        let url = ship.url.context("created PR has no URL")?;
        let repo = self.projects.repo(&project.cwd).await?;
        let source = repo.source_checkout();
        let project = project_id.to_owned();
        let gate = request.gate_id.clone();
        self.store
            .call(move |db, _| crate::tasks::authorize_delivery(db, &project, &gate, None))
            .await?;
        let snapshot = pr_snapshot(source, &url).await?;
        ensure!(
            snapshot["headRefOid"].as_str() == Some(request.expected_head.as_str()),
            "PR HEAD changed; verify the new commit before merging"
        );
        ensure!(
            snapshot["state"] == "OPEN" && (snapshot["isDraft"] == false || request.ready),
            "PR must be open; explicitly authorize ready=true to publish a draft for review"
        );
        let mut record = MergeRecord {
            installation_id: Some(self.sessions.installation_id()),
            operation_id: request.operation_id.clone(),
            project_id: project_id.into(),
            gate_id: request.gate_id.clone(),
            head: request.expected_head.clone(),
            url,
            state: "pending".into(),
            auto: request.auto,
            error: None,
            fence: 0,
            created_at_ms: now_ms(),
            merged_onto: None,
        };
        record.fence = self
            .delivery_intent(
                "merge",
                project_id,
                &request.operation_id,
                &digest,
                serde_json::to_value(&record)?,
            )
            .await?;
        let result = async {
            self.assert_delivery_fence(record.fence).await?;
            self.assert_fresh(project_id, &request.gate_id).await?;
            if snapshot["isDraft"] == true {
                run_read(
                    Command::new("gh")
                        .current_dir(source)
                        .args(["pr", "ready", &record.url]),
                    64 * 1024,
                    Duration::from_secs(30),
                )
                .await?
                .checked()?;
                self.assert_delivery_fence(record.fence).await?;
                self.assert_fresh(project_id, &request.gate_id).await?;
            }
            let mut command = Command::new("gh");
            command.current_dir(source).args([
                "pr",
                "merge",
                &record.url,
                "--squash",
                "--match-head-commit",
                &record.head,
            ]);
            if let Some(subject) = &request.subject {
                command.arg(format!("--subject={subject}"));
            }
            let body = match &request.body {
                Some(body) => {
                    let directory = self.sessions.state_dir.join("shipping");
                    crate::controller::private_dir(&directory)?;
                    Some(private_text(&directory, body)?)
                }
                None => None,
            };
            if let Some(body) = &body {
                command.arg("--body-file").arg(body);
            }
            if request.auto {
                command.arg("--auto");
            }
            let merged = run_read(&mut command, 64 * 1024, Duration::from_secs(120)).await;
            if let Some(body) = body {
                let _ = std::fs::remove_file(body);
            }
            merged?.checked()?;
            let observed = pr_snapshot(source, &record.url).await?;
            ensure!(
                observed["headRefOid"].as_str() == Some(record.head.as_str()),
                "PR HEAD changed while merging"
            );
            Ok::<_, anyhow::Error>(if observed["state"] == "MERGED" {
                (
                    "merged",
                    observed["mergeCommit"]["oid"].as_str().map(str::to_owned),
                )
            } else {
                ("requested", None)
            })
        }
        .await;
        match result {
            Ok((state, commit)) => {
                record.state = state.into();
                if let Some(commit) = commit {
                    record.merged_onto = self.base_of_merge(source, &commit).await;
                }
            }
            Err(_) => {
                record.state = "uncertain".into();
                record.error=Some("merge outcome is unconfirmed; inspect the PR or merge queue before another request".into());
            }
        }
        self.save_delivery(
            "merge",
            project_id,
            &request.operation_id,
            serde_json::to_value(&record)?,
        )
        .await?;
        Ok(record)
    }

    pub async fn merge_status(&self, project_id: &str, operation_id: &str) -> Result<MergeRecord> {
        let project = self.projects.get(project_id).await?;
        let (_, value) = self
            .delivery_record("merge", project_id, operation_id)
            .await?
            .ok_or(OperationNotFound)?;
        let mut record: MergeRecord = serde_json::from_value(value)?;
        if record.state == "requested" {
            let repo = self.projects.repo(&project.cwd).await?;
            let observed = pr_snapshot(repo.source_checkout(), &record.url).await?;
            if observed["headRefOid"].as_str() != Some(record.head.as_str()) {
                record.state = "head_changed".into();
                record.error=Some("PR HEAD changed after the request; the previous verification does not cover it".into());
            } else if observed["state"] == "MERGED" {
                record.state = "merged".into();
                if let Some(commit) = observed["mergeCommit"]["oid"].as_str() {
                    record.merged_onto = self.base_of_merge(repo.source_checkout(), commit).await;
                }
            }
            self.save_delivery(
                "merge",
                project_id,
                operation_id,
                serde_json::to_value(&record)?,
            )
            .await?;
        }
        Ok(record)
    }

    pub(crate) async fn has_merged(&self, project_id: &str) -> Result<bool> {
        let project_id = project_id.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM delivery_operations_v1 WHERE kind='merge' AND project_id=?1 AND json_extract(data,'$.state')='merged')",
                    [project_id],
                    |r| r.get(0),
                )?)
            })
            .await?)
    }

    pub(crate) async fn may_have_merged(&self, project_id: &str) -> Result<bool> {
        let project_id = project_id.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM delivery_operations_v1 WHERE kind='merge' AND project_id=?1 AND json_extract(data,'$.state') IN ('pending','uncertain','requested'))",
                    [project_id],
                    |r| r.get(0),
                )?)
            })
            .await?)
    }

    pub(crate) async fn may_have_landed(
        &self,
        project_id: &str,
        ship_operation_id: &str,
        merge_operation_id: &str,
    ) -> Result<bool> {
        if self.may_have_shipped(project_id, ship_operation_id).await? {
            return Ok(true);
        }
        Ok(self
            .delivery_record("merge", project_id, merge_operation_id)
            .await?
            .is_some_and(|(_, data)| {
                matches!(
                    data["state"].as_str(),
                    Some("pending" | "uncertain" | "requested")
                )
            }))
    }

    pub(super) async fn assert_content(&self, repo: &Repo, expected: &str) -> Result<()> {
        let repo = repo.clone();
        let fingerprint =
            tokio::task::spawn_blocking(move || workspace::fingerprint(&repo)).await??;
        ensure!(
            fingerprint.digest == expected,
            "worktree changed; inspect and verify it before committing"
        );
        Ok(())
    }
    pub(super) async fn assert_delivery_fence(&self, expected: u64) -> Result<()> {
        self.store
            .call(move |db, _| {
                crate::away::require_readable(db)?;
                let token: i64 = db.query_row(
                    "SELECT token FROM ship_fence_v1 WHERE singleton=1",
                    [],
                    |r| r.get(0),
                )?;
                if token as u64 != expected {
                    return Err(StateError::InvalidInput(
                        "delivery ownership changed".into(),
                    ));
                }
                Ok(())
            })
            .await?;
        Ok(())
    }
    pub(super) async fn delivery_intent(
        &self,
        kind: &str,
        project: &str,
        id: &str,
        digest: &str,
        mut data: Value,
    ) -> Result<u64> {
        let (kind, project, id, digest) = (
            kind.to_owned(),
            project.to_owned(),
            id.to_owned(),
            digest.to_owned(),
        );
        Ok(self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                crate::away::require_readable(&tx)?;
                if kind == "merge" {
                    let gate = data["gate_id"]
                        .as_str()
                        .ok_or_else(|| StateError::InvalidInput("the merge needs a gate".into()))?;
                    let head = data["head"]
                        .as_str()
                        .ok_or_else(|| StateError::InvalidInput("the merge needs a head".into()))?;
                    crate::tasks::authorize_delivery(&tx, &project, gate, Some(head))?;
                }
                crate::away::record_act(
                    &tx,
                    &crate::away::Act::Delivery {
                        operation: kind.clone(),
                        project_id: project.clone(),
                        operation_id: id.clone(),
                    },
                    clock.now_ms(),
                )?;
                tx.execute(
                    "UPDATE ship_fence_v1 SET token=token+1 WHERE singleton=1",
                    [],
                )?;
                let fence: i64 = tx.query_row(
                    "SELECT token FROM ship_fence_v1 WHERE singleton=1",
                    [],
                    |r| r.get(0),
                )?;
                data["fence"] = Value::from(fence);
                tx.execute(
                    "INSERT INTO delivery_operations_v1 VALUES(?1,?2,?3,?4,?5)",
                    params![kind, project, id, digest, data.to_string()],
                )?;
                tx.commit()?;
                Ok(fence as u64)
            })
            .await?)
    }
    pub(super) async fn delivery_record(
        &self,
        kind: &str,
        project: &str,
        id: &str,
    ) -> Result<Option<(String, Value)>> {
        let (kind, project, id) = (kind.to_owned(), project.to_owned(), id.to_owned());
        Ok(self.store.call(move|db,_| {
            let saved=db.query_row("SELECT digest,data FROM delivery_operations_v1 WHERE kind=?1 AND project_id=?2 AND operation_id=?3",params![kind,project,id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
            saved.map(|(digest,text)|Ok((digest,serde_json::from_str(&text)?))).transpose()
        }).await?)
    }
    pub(super) async fn save_delivery(
        &self,
        kind: &str,
        project: &str,
        id: &str,
        data: Value,
    ) -> Result<()> {
        let (kind, project, id) = (kind.to_owned(), project.to_owned(), id.to_owned());
        self.store.call(move|db,_| {db.execute("UPDATE delivery_operations_v1 SET data=?4 WHERE kind=?1 AND project_id=?2 AND operation_id=?3",params![kind,project,id,data.to_string()])?;Ok(())}).await?;
        Ok(())
    }
}

async fn pr_snapshot(cwd: &Path, url: &str) -> Result<Value> {
    let output = run_read(
        Command::new("gh").current_dir(cwd).args([
            "pr",
            "view",
            url,
            "--json",
            "url,headRefOid,isDraft,state,autoMergeRequest,mergeCommit",
        ]),
        64 * 1024,
        Duration::from_secs(30),
    )
    .await?
    .checked()?;
    Ok(serde_json::from_slice(&output)?)
}
pub(super) fn private_text(directory: &Path, text: &str) -> Result<PathBuf> {
    use std::io::Write;
    let path = directory.join(format!("{}.txt", Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    Ok(path)
}
