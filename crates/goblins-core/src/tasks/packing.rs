use super::{Action, StoredTask, TaskService, TaskState, clip};
use crate::context::{BuiltPack, PackOrder};
use anyhow::{Result, anyhow};
use std::collections::BTreeMap;
use tokio::task::JoinHandle;

pub(super) type PackBuilds = std::sync::Mutex<BTreeMap<String, JoinHandle<Result<()>>>>;

impl TaskService {
    pub(super) fn start_pack(&self, id: &str, order: PackOrder) -> Result<()> {
        let mut builds = self
            .builds
            .lock()
            .map_err(|_| anyhow!("the context pack builds are unusable"))?;
        if builds.contains_key(id) {
            return Ok(());
        }
        let Some(this) = self.me.get().and_then(std::sync::Weak::upgrade) else {
            return Ok(());
        };
        let task_id = id.to_owned();
        builds.insert(
            id.to_owned(),
            self.store.tasks.spawn(async move {
                let built = this.context.build_stage_pack(&order).await;
                this.attach_built(&task_id, &order, built).await
            }),
        );
        Ok(())
    }

    async fn attach_built(
        &self,
        id: &str,
        order: &PackOrder,
        built: Result<BuiltPack>,
    ) -> Result<()> {
        let _guard = self.operations.lock().await;
        let mut task = self.load(id).await?;
        let text = built.as_ref().map(|built| built.text.as_str());
        match attach_pack(&mut task, order, text) {
            Attach::Skipped => {}
            Attach::Stopped => self.save(&task, "task.context_packed").await?,
            Attach::Attached => {
                self.save(&task, "task.context_packed").await?;
                if let Ok(built) = &built {
                    self.context.record(order, built).await?;
                }
            }
        }
        Ok(())
    }

    fn finished_builds(&self, is_all: bool) -> Result<Vec<JoinHandle<Result<()>>>> {
        let mut builds = self
            .builds
            .lock()
            .map_err(|_| anyhow!("the context pack builds are unusable"))?;
        let done: Vec<String> = builds
            .iter()
            .filter(|(_, handle)| is_all || handle.is_finished())
            .map(|(id, _)| id.clone())
            .collect();
        Ok(done.iter().filter_map(|id| builds.remove(id)).collect())
    }

    pub(super) async fn reap_builds(&self, is_all: bool) -> Result<()> {
        let mut failure = None;
        for handle in self.finished_builds(is_all)? {
            let outcome = handle
                .await
                .map_err(|error| anyhow!("a context pack build stopped: {error}"))
                .and_then(|attached| attached);
            if let Err(error) = outcome {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    pub async fn finish_context_builds(&self) -> Result<()> {
        self.reap_builds(true).await
    }
}

pub(super) fn pending_pack(task: &StoredTask) -> Option<PackOrder> {
    if task.cancel_requested || !task.record.state.active() {
        return None;
    }
    match task.actions.last() {
        Some(Action::Chat {
            pack: Some(order), ..
        }) => Some(order.clone()),
        _ => None,
    }
}

enum Attach {
    Skipped,
    Attached,
    Stopped,
}

fn attach_pack(
    task: &mut StoredTask,
    order: &PackOrder,
    built: Result<&str, &anyhow::Error>,
) -> Attach {
    if task.cancel_requested || !task.record.state.active() {
        return Attach::Skipped;
    }
    let Some(Action::Chat { turn, pack, .. }) = task.actions.last_mut() else {
        return Attach::Skipped;
    };
    if pack.as_ref() != Some(order) {
        return Attach::Skipped;
    }
    let packed = built.map(|text| format!("{}\n\n{text}", turn.text));
    match packed {
        Ok(text) if text.len() <= crate::harness::MAX_PROMPT => {
            turn.text = text;
            *pack = None;
            return Attach::Attached;
        }
        Ok(_) => {
            task.record.state = TaskState::NeedsAttention;
            task.record.last_error = Some(
                "the stage's prompt with its context pack passes the prompt limit; shorten the goal or the plan"
                    .into(),
            );
        }
        Err(error) => {
            task.record.state = TaskState::NeedsAttention;
            task.record.last_error = Some(clip(
                &format!("the stage's context pack could not be built: {error}"),
                2048,
            ));
        }
    }
    Attach::Stopped
}
