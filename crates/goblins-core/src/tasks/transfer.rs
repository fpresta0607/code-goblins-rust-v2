use super::{
    Action, ChatCreateRequest, CleanupState, SandboxMode, TaskService, TaskState, TaskStepKind,
    TaskStepState, digest, is_same_agent, validate_id, workspace,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PauseCheckpoint {
    pub step_id: String,
    pub fingerprint: Option<String>,
}

impl TaskService {
    pub async fn pause(&self, id: &str, step_id: &str) -> Result<super::TaskRecord> {
        let _guard = self.operations.lock().await;
        let mut task = self.load(id).await?;
        if let Some(pause) = &task.record.pause {
            ensure!(pause.step_id == step_id, "the paused stage changed");
            return Ok(task.record);
        }
        let step = task.record.steps.last().context("no current stage")?;
        ensure!(
            step.id == step_id
                && matches!(step.state, TaskStepState::Running | TaskStepState::Queued)
                && task.record.state.active()
                && !task.cancel_requested,
            "the requested stage is no longer active"
        );
        task.record.pause = Some(PauseCheckpoint {
            step_id: step_id.to_owned(),
            fingerprint: None,
        });
        task.record.verified_fingerprint = None;
        task.record.gate_id = None;
        task.record.review = None;
        task.record.waiting_reason = Some("Waiting for the active stage to stop".into());
        self.save(&task, "task.pause_requested").await?;
        self.get(id).await
    }

    async fn checkpoint(&self, task: &super::StoredTask) -> Result<String> {
        let tree = task
            .record
            .worktree
            .as_ref()
            .context("the worktree is missing")?;
        ensure!(
            task.record.cleanup == CleanupState::Retained,
            "worktree no longer retained"
        );
        self.ensure_idle(&tree.path).await?;
        self.ensure_child_intents_idle(task).await?;
        let project = &task.record.worktree_project_id;
        ensure!(
            !self.bridge.has_uncertain_operations(project).await?
                && !self.bridge.pending_approvals(project).await?,
            "tool operations must be settled first"
        );
        let repo = self.projects.worktree_repo(tree).await?;
        Ok(
            tokio::task::spawn_blocking(move || workspace::fingerprint(&repo))
                .await??
                .digest,
        )
    }

    pub(super) async fn finish_pause(&self, task: &mut super::StoredTask) -> Result<()> {
        let chats = task
            .record
            .steps
            .iter()
            .filter_map(|step| step.chat_id.clone())
            .collect();
        self.chats.retire_task_chats(chats).await?;
        self.stop_current_automation(task).await?;
        let step = task.record.steps.last().context("no active stage")?;
        if matches!(step.state, TaskStepState::Running | TaskStepState::Queued) {
            task.record.waiting_reason = Some("Waiting for the active stage to stop".into());
            return Ok(());
        }
        let fingerprint = self.checkpoint(task).await?;
        task.record
            .pause
            .as_mut()
            .context("pause intent is missing")?
            .fingerprint = Some(fingerprint);
        task.record.state = TaskState::NeedsAttention;
        task.record.last_error = Some(
            "Paused with work retained. Resume for fresh checks or transfer the writing stage."
                .into(),
        );
        Ok(())
    }

    pub async fn transfer(
        &self,
        id: &str,
        operation: &str,
        step_id: &str,
        fingerprint: &str,
        mut replacement: ChatCreateRequest,
    ) -> Result<super::TaskRecord> {
        validate_id(operation)?;
        let _guard = self.operations.lock().await;
        let mut task = self.load(id).await?;
        let request = digest(&(step_id, fingerprint, &replacement))?;
        if let Some(saved) = task.transfers.get(operation) {
            ensure!(
                saved == &request,
                "this transfer already describes another request"
            );
            return Ok(task.record);
        }
        let pause = task
            .record
            .pause
            .as_ref()
            .context("pause this task before moving it")?;
        ensure!(
            task.record.state == TaskState::NeedsAttention
                && pause.step_id == step_id
                && pause.fingerprint.as_deref() == Some(fingerprint),
            "the pause checkpoint changed"
        );
        let step = task.record.steps.last().context("no current stage")?;
        ensure!(
            step.id == step_id
                && matches!(step.kind, TaskStepKind::Implement | TaskStepKind::Repair),
            "only a paused writing stage can move to another agent"
        );
        let Some(Action::Chat {
            request: previous, ..
        }) = task.actions.last()
        else {
            anyhow::bail!("the paused stage has no writer");
        };
        let project = self.projects.get(&task.record.project_id).await?;
        super::prepare_profile(&mut replacement, &project.cwd)?;
        ensure!(
            !is_same_agent(previous, &replacement),
            "choose a different agent"
        );
        ensure!(
            replacement.options.sandbox.mode == SandboxMode::ProjectWrite,
            "a replacement must use a fresh project write sandbox"
        );
        ensure!(
            !is_same_agent(&task.spec.reviewer, &replacement)
                && !task
                    .spec
                    .adversary
                    .as_ref()
                    .is_some_and(|reviewer| is_same_agent(reviewer, &replacement)),
            "the replacement must be independent of the reviewers"
        );
        ensure!(
            self.checkpoint(&task).await? == fingerprint,
            "the worktree changed after the pause"
        );
        let handoff = format!(
            "\n\nThe former writer stopped during stage {step_id}. Its tracked and untracked work is retained here. Inspect git status and the diff against the base above, read the current project notes, and continue the outstanding work. Verification and independent review must run again."
        );
        let kind = step.kind;
        task.spec.implementer = Some(replacement.clone());
        task.spec.repairer = Some(replacement);
        for role in ["implement", "repair"] {
            task.spec.routing.remove(role);
            task.record.routing.remove(role);
        }
        self.add_chat(&mut task, kind, handoff).await?;
        task.record.pause = None;
        task.transfers.insert(operation.to_owned(), request);
        self.save(&task, "task.transferred").await?;
        self.get(id).await
    }
}
