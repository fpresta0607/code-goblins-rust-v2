use super::{BridgeScope, BridgeService, empty};
use crate::{
    context::{self, Budget, DEFAULT_BUDGET, NoteReach, RetrieveRequest},
    projects::{ContextEntry, NoteWriter, RepositoryNotes, WriteContext},
};
use anyhow::{Context, Result, ensure};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) const CONTEXT_TOOLS: [&str; 7] = [
    "goblins_context_remove",
    "goblins_context_search",
    "goblins_repository_search",
    "goblins_context_get",
    "goblins_context_pack",
    "goblins_context_list",
    "goblins_context_write",
];

fn note_summary(note: &ContextEntry) -> Value {
    json!({
        "id": context::label(&note.id),
        "title": context::label(&note.title),
        "author": note.author,
        "pinned": note.pinned,
        "bytes": note.body_bytes,
        "sha256": note.sha256,
        "updated_at_ms": note.updated_at_ms,
        "task_id": note.task_id.as_deref().map(context::label),
        "goblin": note.goblin.as_deref().map(context::label),
        "origin": context::label(&note.origin),
    })
}

impl BridgeService {
    pub(super) async fn context_tool(
        &self,
        scope: &BridgeScope,
        name: &str,
        args: Value,
    ) -> Result<Value> {
        let tasks = self.tasks()?;
        let context = tasks.context();
        context.admit(&scope.chat_id)?;
        let (project, _) = self.notes_project(scope).await?;
        let scrubber = context.held_scrubber(&project).await?;
        match self.answer_context_tool(scope, name, args).await {
            Ok(mut reply) => {
                scrubber.scrub_json(&mut reply);
                Ok(reply)
            }
            Err(error) => Err(anyhow::anyhow!(scrubber.scrub(&format!("{error:#}")))),
        }
    }

    async fn answer_context_tool(
        &self,
        scope: &BridgeScope,
        name: &str,
        args: Value,
    ) -> Result<Value> {
        let tasks = self.tasks()?;
        let context = tasks.context();
        match name {
            "goblins_context_search" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    query: String,
                }
                let a: Args = serde_json::from_value(args)?;
                let (project, _) = self.notes_project(scope).await?;
                let mut entries = self
                    .projects
                    .search_context(Some(&project), &a.query)
                    .await?;
                if self.note_reach(scope).await? == NoteReach::PinnedOnly {
                    entries.retain(|entry| entry.pinned);
                }
                Ok(json!({ "entries": entries.iter().map(note_summary).collect::<Vec<_>>() }))
            }
            "goblins_repository_search" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    query: String,
                }
                let a: Args = serde_json::from_value(args)?;
                crate::projects::bounded_text(&a.query, 512, false)?;
                let (project_id, revision) = self.reading_place(scope).await?;
                let scrubber = context.held_scrubber(&project_id).await?;
                let request = RetrieveRequest {
                    project_id,
                    revision,
                    query: a.query,
                    budget: Budget {
                        notes: 0,
                        code: DEFAULT_BUDGET.code,
                        work: 0,
                    },
                    exclude: Vec::new(),
                    notes: NoteReach::Relevant,
                };
                let pack = context.retrieve(request, &scrubber).await?;
                Ok(json!({
                    "revision": pack.revision,
                    "served_by": pack.served_by,
                    "fallback": pack.fallback,
                    "context": scrubber.scrub(&context::render(&pack)),
                    "stowed": pack.stowed,
                }))
            }
            "goblins_context_get" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    id: String,
                }
                let a: Args = serde_json::from_value(args)?;
                crate::projects::bounded_text(&a.id, 4096, false)?;
                let (project_id, revision) = self.reading_place(scope).await?;
                let scrubber = context.held_scrubber(&project_id).await?;
                let reach = self.note_reach(scope).await?;
                let item = context.read(&project_id, &revision, &a.id, reach).await?;
                let text = scrubber.scrub(&item.text);
                Ok(json!({
                    "id": item.id,
                    "context": scrubber.scrub(&context::render_item(&item.source, None, &text)),
                    "source": item.source,
                }))
            }
            "goblins_context_pack" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    #[serde(default)]
                    query: Option<String>,
                }
                let a: Args = serde_json::from_value(args)?;
                let (project_id, revision) = self.reading_place(scope).await?;
                let scrubber = context.held_scrubber(&project_id).await?;
                let request = match a.query {
                    Some(query) => {
                        crate::projects::bounded_text(&query, 4096, false)?;
                        RetrieveRequest {
                            project_id,
                            revision,
                            query,
                            budget: DEFAULT_BUDGET,
                            exclude: Vec::new(),
                            notes: self.note_reach(scope).await?,
                        }
                    }
                    None => {
                        let recorded = context
                            .chat_request(&scope.chat_id)
                            .await?
                            .context("this session started without a context pack; name a query")?;
                        ensure!(
                            recorded.project_id == project_id && recorded.revision == revision,
                            "this session's recorded pack belongs to another project or commit"
                        );
                        recorded
                    }
                };
                let pack = context.retrieve(request, &scrubber).await?;
                Ok(json!({
                    "revision": pack.revision,
                    "served_by": pack.served_by,
                    "fallback": pack.fallback,
                    "context": scrubber.scrub(&context::render(&pack)),
                    "stowed": pack.stowed,
                }))
            }
            "goblins_context_list" => {
                empty(args)?;
                let (project, revision) = self.notes_revision(scope).await?;
                let mut entries = self.projects.context(&project).await?;
                let repository = match revision {
                    _ if self.note_reach(scope).await? == NoteReach::PinnedOnly => {
                        entries.retain(|entry| entry.pinned);
                        Arc::new(RepositoryNotes::default())
                    }
                    Some(revision) => context.repository_notes(&project, &revision).await,
                    None => Arc::new(RepositoryNotes::default()),
                };
                Ok(json!({
                    "entries": entries.iter().map(note_summary).collect::<Vec<_>>(),
                    "repository": repository.notes.iter().map(note_summary).collect::<Vec<_>>(),
                    "repository_notes_skipped": repository.skipped,
                }))
            }
            "goblins_context_write" => {
                ensure!(!scope.read_only, "review context is read-only");
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    id: String,
                    title: String,
                    body: String,
                    #[serde(default)]
                    expected_updated_at_ms: Option<i64>,
                }
                let a: Args = serde_json::from_value(args)?;
                let (project, writer, is_stage) = self.note_writer(scope).await?;
                ensure!(
                    !is_stage || a.id.starts_with("agent-"),
                    "a task stage saves project notes under an ID that begins with agent-"
                );
                let request = WriteContext {
                    id: a.id,
                    title: a.title,
                    body: a.body,
                    expected_updated_at_ms: a.expected_updated_at_ms,
                    pinned: None,
                };
                Ok(json!({"entry":tasks.write_note(&project, request, writer).await?}))
            }
            "goblins_context_remove" => {
                ensure!(!scope.read_only, "review context is read-only");
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    id: String,
                }
                let a: Args = serde_json::from_value(args)?;
                let (project, writer, _) = self.note_writer(scope).await?;
                ensure!(
                    matches!(writer, NoteWriter::Ceo { .. }),
                    "only the assigned CEO removes notes here, and only unpinned notes that goblins wrote; the owner removes any note in Home"
                );
                Ok(json!({"removed":self.projects.delete_context(&project, &a.id, writer).await?}))
            }
            other => anyhow::bail!("{other} is not a context tool"),
        }
    }

    async fn notes_revision(&self, scope: &BridgeScope) -> Result<(String, Option<String>)> {
        Ok(match self.stage_owner(scope).await? {
            Some(owner) => {
                let base = self
                    .tasks()?
                    .get(&owner.task_id)
                    .await?
                    .worktree
                    .context("the task has no worktree and so no base commit")?
                    .base_head;
                (owner.project_id, Some(base))
            }
            None => (
                scope.project_id.clone(),
                self.projects.committed_head(&scope.project_id).await?,
            ),
        })
    }

    async fn note_reach(&self, scope: &BridgeScope) -> Result<NoteReach> {
        if !scope.read_only {
            return Ok(NoteReach::Relevant);
        }
        Ok(self
            .tasks()?
            .context()
            .chat_request(&scope.chat_id)
            .await?
            .map_or(NoteReach::PinnedOnly, |recorded| recorded.notes))
    }

    async fn reading_place(&self, scope: &BridgeScope) -> Result<(String, String)> {
        let (project, revision) = self.notes_revision(scope).await?;
        let revision = revision.context("this project has no commit to read context at")?;
        Ok((project, revision))
    }

    async fn goblin_name(&self, chat_id: &str) -> Result<Option<String>> {
        let chat_id = chat_id.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT json_extract(stored,'$.name') FROM harness_chats WHERE id=?1",
                        [chat_id],
                        |row| row.get::<_, Option<String>>(0),
                    )
                    .optional()?
                    .flatten())
            })
            .await?)
    }

    async fn note_writer(&self, scope: &BridgeScope) -> Result<(String, NoteWriter, bool)> {
        let goblin = self.goblin_name(&scope.chat_id).await?;
        Ok(match self.stage_owner(scope).await? {
            Some(owner) => (
                owner.project_id,
                NoteWriter::Agent {
                    task_id: Some(owner.task_id),
                    chat_id: scope.chat_id.clone(),
                    goblin,
                },
                true,
            ),
            None if self.is_assigned_ceo(scope).await? => {
                (scope.project_id.clone(), NoteWriter::Ceo { goblin }, false)
            }
            None => (
                scope.project_id.clone(),
                NoteWriter::Agent {
                    task_id: None,
                    chat_id: scope.chat_id.clone(),
                    goblin,
                },
                false,
            ),
        })
    }
}
