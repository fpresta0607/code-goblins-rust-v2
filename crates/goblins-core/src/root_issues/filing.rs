use super::{
    Failure, Filing, Fingerprint, RootIssue, by_id, listed, next_waiting, observe, set_filing,
};
use crate::{
    agents::plain,
    away::{self, Act},
    controller::private_dir,
    gates::{body_file, forge},
    projects::{ProjectService, run_read, validate_id},
    state::{Result as StateResult, StateStore},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const LABEL: &str = "goblins-root-issue";
const LABEL_DESCRIPTION: &str = "A failure that recurred in two quests of this project";
const LABEL_COLOR: &str = "D93F0B";
const OPERATION: &str = "root_issue_filing";
const MAX_OPEN_ISSUES_READ: usize = 200;
const MAX_LABELS_READ: &str = "100";
const MAX_HOST_READ_BYTES: usize = 4 * 1024 * 1024;
const MAX_HOST_ANSWER_BYTES: usize = 64 * 1024;
const MAX_TITLE_CHARS: usize = 200;
const MAX_URL_CHARS: usize = 512;
const HOST_READ_TIMEOUT: Duration = Duration::from_secs(30);
const HOST_WRITE_TIMEOUT: Duration = Duration::from_secs(120);
const UNREADABLE_SWITCH: &str =
    "Away's switch cannot be read, so nothing is filed until the owner resets it";
const STOPPED_AFTER_INTENT: &str = "the filing stopped after its intent was recorded; look for the issue on the project's host before asking for it again";
const RESTARTED_DURING_FILING: &str = "the controller restarted while the filing was under way; look for the issue on the project's host before asking for it again";

#[derive(Debug, thiserror::Error)]
pub enum FileAgainRefused {
    #[error("root issue {0} is not recorded")]
    Unknown(i64),
    #[error("root issue {id} is {state}, so there is nothing to ask for again")]
    NotAsked { id: i64, state: &'static str },
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct NothingSent(String);

#[derive(Deserialize)]
struct OpenIssue {
    number: u64,
    url: String,
    #[serde(default)]
    body: Option<String>,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

struct OnHost {
    existing: Option<OpenIssue>,
    has_label: bool,
}

enum Sent {
    Filed(String),
    Noted(String),
}

pub struct RootIssues {
    store: StateStore,
    projects: Arc<ProjectService>,
    bodies: PathBuf,
    forge: PathBuf,
}

impl RootIssues {
    pub async fn open(
        store: StateStore,
        projects: Arc<ProjectService>,
        state_dir: &Path,
        forge: PathBuf,
    ) -> Result<Self> {
        let bodies = state_dir.join("root-issues");
        private_dir(&bodies)?;
        store
            .call(|db, clock| {
                db.execute(
                    "UPDATE root_issues_v1 SET filing=?1 WHERE json_extract(filing,'$.state')='pending'",
                    [serde_json::to_string(&Filing::Uncertain {
                        reason: RESTARTED_DURING_FILING.into(),
                        at_ms: clock.now_ms(),
                    })?],
                )?;
                Ok(())
            })
            .await?;
        Ok(Self {
            store,
            projects,
            bodies,
            forge,
        })
    }

    pub async fn observe(
        &self,
        project_id: &str,
        quest_id: &str,
        failure: &Failure<'_>,
    ) -> StateResult<Option<RootIssue>> {
        observe(&self.store, project_id, quest_id, failure).await
    }

    pub async fn list(&self, project_id: Option<String>) -> Result<Vec<RootIssue>> {
        if let Some(project_id) = &project_id {
            validate_id(project_id)?;
        }
        Ok(self
            .store
            .call(move |db, _| listed(db, project_id.as_deref()))
            .await?)
    }

    pub async fn file_again(&self, id: i64) -> Result<RootIssue> {
        Ok(self
            .store
            .call(move |db, _| {
                let tx = db.transaction()?;
                away::require_readable(&tx)?;
                let Some(issue) = by_id(&tx, id)? else {
                    return Ok(Err(FileAgainRefused::Unknown(id)));
                };
                if !matches!(
                    issue.filing,
                    Filing::NotFiled { .. } | Filing::Uncertain { .. }
                ) {
                    return Ok(Err(FileAgainRefused::NotAsked {
                        id,
                        state: issue.filing.state(),
                    }));
                }
                let waiting = Filing::Waiting { reason: None };
                set_filing(&tx, id, issue.filing.state(), &waiting)?;
                tx.commit()?;
                Ok(Ok(RootIssue {
                    filing: waiting,
                    ..issue
                }))
            })
            .await??)
    }

    pub async fn tick(&self) -> Result<()> {
        let waiting = self
            .store
            .call(|db, _| {
                let Some(issue) = next_waiting(db)? else {
                    return Ok(None);
                };
                if away::read_switch(db)?.require_readable().is_ok() {
                    return Ok(Some(issue));
                }
                let held = Filing::Waiting {
                    reason: Some(UNREADABLE_SWITCH.into()),
                };
                if issue.filing != held {
                    set_filing(db, issue.id, "waiting", &held)?;
                }
                Ok(None)
            })
            .await?;
        match waiting {
            Some(issue) => self.attempt(issue).await,
            None => Ok(()),
        }
    }

    async fn attempt(&self, issue: RootIssue) -> Result<()> {
        let id = issue.id;
        let read = async {
            let project = self.projects.get(&issue.project_id).await?;
            let on_host = self.read_host(&project.cwd, &issue.fingerprint.key).await?;
            Ok::<_, anyhow::Error>((project.cwd, on_host))
        };
        let (checkout, on_host) = match read.await {
            Ok(read) => read,
            Err(error) => {
                return self
                    .record(id, "waiting", move |at_ms| Filing::NotFiled {
                        reason: told(&error),
                        at_ms,
                    })
                    .await;
            }
        };
        let project_id = issue.project_id.clone();
        let is_started = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                if away::read_switch(&tx)?.require_readable().is_err() {
                    return Ok(false);
                }
                let now = clock.now_ms();
                if !set_filing(&tx, id, "waiting", &Filing::Pending { started_at_ms: now })? {
                    return Ok(false);
                }
                away::record_act(
                    &tx,
                    &Act::Delivery {
                        operation: OPERATION.into(),
                        project_id,
                        operation_id: format!("root-issue-{id}"),
                    },
                    now,
                )?;
                tx.commit()?;
                Ok(true)
            })
            .await?;
        if !is_started {
            return Ok(());
        }
        let outcome = self.send(&checkout, &issue, on_host).await;
        self.record(id, "pending", move |at_ms| match outcome {
            Ok(Sent::Filed(url)) => Filing::Filed { url, at_ms },
            Ok(Sent::Noted(url)) => Filing::Noted { url, at_ms },
            Err(error) => match error.downcast::<NothingSent>() {
                Ok(NothingSent(reason)) => Filing::NotFiled { reason, at_ms },
                Err(_) => Filing::Uncertain {
                    reason: STOPPED_AFTER_INTENT.into(),
                    at_ms,
                },
            },
        })
        .await
    }

    async fn record(
        &self,
        id: i64,
        from: &'static str,
        filing: impl FnOnce(i64) -> Filing + Send + 'static,
    ) -> Result<()> {
        self.store
            .call(move |db, clock| {
                set_filing(db, id, from, &filing(clock.now_ms()))?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    async fn read_host(&self, checkout: &Path, key: &str) -> Result<OnHost> {
        let limit = (MAX_OPEN_ISSUES_READ + 1).to_string();
        let open = run_read(
            forge(&self.forge, checkout).args([
                "issue",
                "list",
                "--state",
                "open",
                "--label",
                LABEL,
                "--json",
                "number,url,body",
                "--limit",
                &limit,
            ]),
            MAX_HOST_READ_BYTES,
            HOST_READ_TIMEOUT,
        )
        .await?
        .checked()?;
        let open: Vec<OpenIssue> = serde_json::from_slice(&open)
            .context("the host's list of open issues could not be read")?;
        ensure!(
            open.len() <= MAX_OPEN_ISSUES_READ,
            "more than {MAX_OPEN_ISSUES_READ} open issues carry the label {LABEL}, so they cannot all be searched for this fingerprint"
        );
        let marker = marker(key);
        let existing = open
            .into_iter()
            .filter(|issue| {
                issue
                    .body
                    .as_deref()
                    .is_some_and(|body| body.contains(&marker))
            })
            .min_by_key(|issue| issue.number);
        if let Some(found) = &existing {
            issue_url(&found.url)?;
            return Ok(OnHost {
                existing,
                has_label: true,
            });
        }
        let labels = run_read(
            forge(&self.forge, checkout).args([
                "label",
                "list",
                "--search",
                LABEL,
                "--json",
                "name",
                "--limit",
                MAX_LABELS_READ,
            ]),
            MAX_HOST_READ_BYTES,
            HOST_READ_TIMEOUT,
        )
        .await?
        .checked()?;
        let labels: Vec<Label> =
            serde_json::from_slice(&labels).context("the host's labels could not be read")?;
        Ok(OnHost {
            existing: None,
            has_label: labels.iter().any(|label| label.name == LABEL),
        })
    }

    async fn send(&self, checkout: &Path, issue: &RootIssue, on_host: OnHost) -> Result<Sent> {
        if let Some(existing) = on_host.existing {
            let note =
                body_file(&self.bodies, &note(issue)).map_err(|error| NothingSent(told(&error)))?;
            let answer = run_read(
                forge(&self.forge, checkout)
                    .args([
                        "issue",
                        "comment",
                        &existing.number.to_string(),
                        "--body-file",
                    ])
                    .arg(&note),
                MAX_HOST_ANSWER_BYTES,
                HOST_WRITE_TIMEOUT,
            )
            .await;
            let _ = std::fs::remove_file(note);
            answer?.checked()?;
            return Ok(Sent::Noted(existing.url));
        }
        if !on_host.has_label {
            let created = run_read(
                forge(&self.forge, checkout).args([
                    "label",
                    "create",
                    LABEL,
                    "--description",
                    LABEL_DESCRIPTION,
                    "--color",
                    LABEL_COLOR,
                ]),
                MAX_HOST_ANSWER_BYTES,
                HOST_WRITE_TIMEOUT,
            )
            .await
            .and_then(|answer| answer.checked());
            if let Err(error) = created {
                return Err(NothingSent(format!(
                    "the label {LABEL} could not be made on the project's host, so no issue was sent: {}",
                    told(&error)
                ))
                .into());
            }
        }
        let body = body_file(&self.bodies, &body(&issue.fingerprint))
            .map_err(|error| NothingSent(told(&error)))?;
        let answer = run_read(
            forge(&self.forge, checkout)
                .args([
                    "issue",
                    "create",
                    "--title",
                    &title(&issue.fingerprint),
                    "--label",
                    LABEL,
                    "--body-file",
                ])
                .arg(&body),
            MAX_HOST_ANSWER_BYTES,
            HOST_WRITE_TIMEOUT,
        )
        .await;
        let _ = std::fs::remove_file(body);
        let url = String::from_utf8(answer?.checked()?)?.trim().to_owned();
        issue_url(&url)?;
        Ok(Sent::Filed(url))
    }
}

fn told(error: &anyhow::Error) -> String {
    plain(&crate::shows::visible(&format!("{error:#}")))
}

fn issue_url(url: &str) -> Result<()> {
    ensure!(
        url.chars().count() <= MAX_URL_CHARS && url::Url::parse(url)?.scheme() == "https",
        "the host returned an unexpected issue URL"
    );
    Ok(())
}

fn marker(key: &str) -> String {
    format!("<!-- {LABEL}: {key} -->")
}

fn inert(text: &str) -> String {
    text.replace('`', "'").replace('@', "(at)")
}

fn title(found: &Fingerprint) -> String {
    let title = format!("Root issue: {} fails with {}", found.check, found.error)
        .replace(['@', '#', '`'], "");
    if title.chars().count() <= MAX_TITLE_CHARS {
        return title;
    }
    let kept: String = title.chars().take(MAX_TITLE_CHARS).collect();
    format!("{kept}...")
}

fn body(found: &Fingerprint) -> String {
    let mut lines = vec![
        marker(&found.key),
        "The same failure appeared in two quests of this project, so it is recorded here once as a root issue.".to_owned(),
        String::new(),
        format!("Check: `{}`", inert(&found.check)),
    ];
    if let Some(path) = &found.path {
        lines.push(format!("File: `{}`", inert(path)));
    }
    lines.extend([
        String::new(),
        "```text".to_owned(),
        inert(&found.error),
        "```".to_owned(),
        String::new(),
        format!("Fingerprint: `{}`", found.key),
        "Filed automatically by Goblins. A machine that meets the same failure adds a note here and files no second issue.".to_owned(),
    ]);
    lines.join("\n")
}

fn note(issue: &RootIssue) -> String {
    format!(
        "Seen again: the same check failed the same way in {} quests where this note was written, and this open issue already carried the failure, so no second issue was filed.\n\nFingerprint: `{}`",
        issue.quests, issue.fingerprint.key
    )
}
