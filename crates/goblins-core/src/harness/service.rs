use super::{
    MAX_DESCRIPTOR, MAX_EVENT_LINE, MAX_JOURNAL, Sandbox, ToolStore, ToolStoreSource, digest,
    goblin_names, tool_stores, types::*, validate_id, wrapper,
};
use crate::{
    controller::{executable_path, private_dir, write_json},
    environment::{Delivery, EnvironmentService},
    session::{SessionActionRequest, SessionError, SessionService, SessionStartRequest},
    state::{Schema, StateError, StateStore, now_ms},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use tokio::sync::Mutex;
use uuid::Uuid;

#[path = "message_queue.rs"]
mod message_queue;
use message_queue::{StoredMessage, load_pending, load_queue};

const NAMED_GOBLINS_SCHEMA: i64 = 3;
const OUTSIDE_SANDBOX_LIFETIME_MS: i64 = 8 * 60 * 60 * 1000;

pub(crate) const SCHEMA: Schema = Schema {
    module: "chats",
    migrations: &["CREATE TABLE IF NOT EXISTS harness_chats(id TEXT PRIMARY KEY, stored TEXT NOT NULL); CREATE TABLE IF NOT EXISTS harness_turns(chat_id TEXT NOT NULL, id TEXT NOT NULL, ordinal INTEGER NOT NULL, stored TEXT NOT NULL, PRIMARY KEY(chat_id,id), UNIQUE(chat_id,ordinal), FOREIGN KEY(chat_id) REFERENCES harness_chats(id));
                CREATE TABLE IF NOT EXISTS harness_takeovers(chat_id TEXT NOT NULL, id TEXT NOT NULL, ordinal INTEGER NOT NULL, stored TEXT NOT NULL, PRIMARY KEY(chat_id,id), UNIQUE(chat_id,ordinal), FOREIGN KEY(chat_id) REFERENCES harness_chats(id));
CREATE TABLE IF NOT EXISTS harness_message_queue_v1 (
    chat_id TEXT NOT NULL REFERENCES harness_chats(id),
    id TEXT NOT NULL,
    ordinal INTEGER NOT NULL,
    stored TEXT NOT NULL,
    PRIMARY KEY(chat_id,id),
    UNIQUE(chat_id,ordinal)
);
CREATE INDEX IF NOT EXISTS harness_pending_messages_v1 ON harness_message_queue_v1(chat_id,ordinal) WHERE json_extract(stored,'$.record.state')='pending';
CREATE INDEX IF NOT EXISTS harness_open_turns_v1 ON harness_turns(chat_id)
    WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled');
CREATE INDEX IF NOT EXISTS harness_open_takeovers_v1 ON harness_takeovers(chat_id)
    WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled');
CREATE INDEX IF NOT EXISTS harness_ended_turns_v1
    ON harness_turns(json_extract(stored,'$.record.updated_at_ms'),chat_id,ordinal)
    WHERE json_extract(stored,'$.record.failure') IS NOT NULL OR json_extract(stored,'$.record.state')='completed';
CREATE INDEX IF NOT EXISTS harness_chats_by_update_v1 ON harness_chats(json_extract(stored,'$.updated_at_ms'));
CREATE INDEX IF NOT EXISTS harness_failed_turns_v1 ON harness_turns(chat_id)
    WHERE json_extract(stored,'$.record.state')='failed';
",
        "DROP TABLE IF EXISTS full_access_grants_v1;
CREATE TABLE full_access_grants_v2(chat_id TEXT PRIMARY KEY,instance_id TEXT,cwd TEXT NOT NULL,granted_at_ms INTEGER NOT NULL,ends_at_ms INTEGER NOT NULL);
CREATE TRIGGER full_access_ends_with_its_chat AFTER DELETE ON harness_chats BEGIN DELETE FROM full_access_grants_v2 WHERE chat_id=OLD.id; END;
CREATE TABLE tool_store_choices_v1(path TEXT PRIMARY KEY,added INTEGER NOT NULL CHECK(added IN (0,1)),at_ms INTEGER NOT NULL);
CREATE TABLE harness_sandbox_upgrade_v1(singleton INTEGER PRIMARY KEY);",
        "UPDATE harness_chats SET stored=json_set(stored,'$.spec.options.sandbox.mode','outside_sandbox')
    WHERE json_extract(stored,'$.spec.options.sandbox.mode')='full_access';
CREATE TABLE chat_permission_modes_v1(chat_id TEXT PRIMARY KEY,mode TEXT NOT NULL CHECK(mode IN ('supervised','auto_accept_edits','full_access')),set_at_ms INTEGER NOT NULL);
CREATE TABLE chat_allowed_kinds_v1(chat_id TEXT NOT NULL,kind TEXT NOT NULL,allowed_at_ms INTEGER NOT NULL,PRIMARY KEY(chat_id,kind));
CREATE TRIGGER chat_permissions_end_with_their_chat AFTER DELETE ON harness_chats BEGIN
    DELETE FROM chat_permission_modes_v1 WHERE chat_id=OLD.id;
    DELETE FROM chat_allowed_kinds_v1 WHERE chat_id=OLD.id;
END;",
        "CREATE TABLE chat_commands_v1(chat_id TEXT NOT NULL,id TEXT NOT NULL,stored TEXT NOT NULL,PRIMARY KEY(chat_id,id));
CREATE TRIGGER chat_commands_end_with_their_chat AFTER DELETE ON harness_chats BEGIN DELETE FROM chat_commands_v1 WHERE chat_id=OLD.id; END;",
        "DROP TRIGGER chat_permissions_end_with_their_chat;
DROP TABLE chat_allowed_kinds_v1;
CREATE TABLE chat_allowed_operations_v1(chat_id TEXT NOT NULL,operation TEXT NOT NULL,allowed_at_ms INTEGER NOT NULL,PRIMARY KEY(chat_id,operation));
CREATE TRIGGER chat_permissions_end_with_their_chat AFTER DELETE ON harness_chats BEGIN
    DELETE FROM chat_permission_modes_v1 WHERE chat_id=OLD.id;
    DELETE FROM chat_allowed_operations_v1 WHERE chat_id=OLD.id;
END;",
        "ALTER TABLE chat_allowed_operations_v1 ADD COLUMN granted_by TEXT NOT NULL DEFAULT '';",
        "CREATE VIEW sandboxed_chats_v1 AS SELECT id FROM harness_chats
            WHERE json_extract(stored,'$.spec.options.sandbox.mode') IN ('project_write','project_readonly');",
    ],
};

pub(crate) fn chat_executable(
    db: &rusqlite::Connection,
    chat_id: &str,
) -> crate::state::Result<Option<PathBuf>> {
    let executable: Option<Option<String>> = db
        .query_row(
            "SELECT json_extract(stored,'$.spec.executable') FROM harness_chats WHERE id=?1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(executable.flatten().map(PathBuf::from))
}

enum ChatRole {
    Goblin,
    Ceo { project_to_bind: Option<String> },
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredChat {
    request_digest: String,
    instance_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    spec: ChatCreateRequest,
    created_at_ms: i64,
    updated_at_ms: i64,
}
const MAX_COMMAND: usize = 4096;

#[derive(Clone, Serialize, Deserialize)]
struct StoredCommand {
    record: CommandRecord,
    session: SessionStartRequest,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredTurn {
    #[serde(default)]
    interactive: bool,
    request_digest: String,
    directory: PathBuf,
    session_request: SessionStartRequest,
    record: TurnRecord,
    cancel_operation: Option<String>,
    #[serde(default)]
    usage: Option<ChatUsage>,
    #[serde(default)]
    activity: Option<ChatActivity>,
    #[serde(default)]
    compaction: Option<ChatCompaction>,
    #[serde(default)]
    has_shown_plan: bool,
    #[serde(default)]
    pictures_shown: usize,
    #[serde(default)]
    program: Option<PathBuf>,
    #[serde(default)]
    account: TurnAccount,
    #[serde(default)]
    edits_recorded: usize,
}

/// One owner next to SessionService. This coordinator persists conversation
/// identity; it never owns an agent process or repeats an ambiguous turn.
pub struct ChatService {
    sessions: Arc<SessionService>,
    store: StateStore,
    directory: PathBuf,
    wrapper: PathBuf,
    sandbox: Arc<Sandbox>,
    projects: Arc<crate::projects::ProjectService>,
    environment: OnceLock<Arc<EnvironmentService>>,
    operations: Mutex<()>,
}

impl ChatService {
    pub async fn open(
        sessions: Arc<SessionService>,
        wrapper_executable: PathBuf,
        sandbox: Arc<Sandbox>,
    ) -> Result<Arc<Self>> {
        let wrapper = executable_path(&wrapper_executable, &sessions.state_dir)?;
        let directory = sessions.state_dir.join("chats");
        private_dir(&directory)?;
        let store = sessions.store.clone();
        store.call(|connection,clock| {
            let tx = connection.transaction()?;
            let is_versioned_the_old_way: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='harness_schema')",[],|r| r.get(0))?;
            if is_versioned_the_old_way {
                let version:i64=tx.query_row("SELECT version FROM harness_schema",[],|r| r.get(0))?;
                if !(1..=NAMED_GOBLINS_SCHEMA).contains(&version) { return Err(StateError::InvalidInput("unsupported harness schema".into())); }
                if version < NAMED_GOBLINS_SCHEMA {
                    goblin_names::name_existing_goblins(&tx, clock.now_ms())?;
                }
                tx.execute_batch("DROP TABLE harness_schema")?;
            }
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='harness_sandbox_upgrade_v1')",[],|r| r.get(0))? {
                super::sandbox::upgrade_stored_sandboxes(&tx, "harness_chats")?;
                tx.execute_batch("DROP TABLE harness_sandbox_upgrade_v1")?;
            }
            tx.commit()?;
            Ok(())
        }).await?;
        let projects =
            crate::projects::ProjectService::open(store.clone(), sessions.state_dir.clone())
                .await?;
        Ok(Arc::new(Self {
            sessions,
            store,
            directory,
            wrapper,
            sandbox,
            projects,
            environment: OnceLock::new(),
            operations: Mutex::new(()),
        }))
    }

    pub fn wrapper_program(&self) -> &Path {
        &self.wrapper
    }

    pub fn sandbox(&self) -> &Sandbox {
        &self.sandbox
    }

    async fn tool_store_choices(&self) -> Result<tool_stores::OwnerChoices> {
        Ok(self
            .store
            .call(|db, _| {
                let mut statement = db.prepare("SELECT path,added FROM tool_store_choices_v1")?;
                let choices = statement
                    .query_map([], |row| {
                        let added: bool = row.get(1)?;
                        Ok((
                            PathBuf::from(row.get::<_, String>(0)?),
                            if added {
                                tool_stores::OwnerChoice::Added
                            } else {
                                tool_stores::OwnerChoice::Removed
                            },
                        ))
                    })?
                    .collect::<std::result::Result<_, _>>()?;
                Ok(choices)
            })
            .await?)
    }

    pub async fn tool_stores(&self) -> Result<Vec<ToolStore>> {
        let choices = self.tool_store_choices().await?;
        Ok(tool_stores::effective(self.sandbox.owner_home(), &choices))
    }

    async fn registered_projects(&self) -> Result<Vec<PathBuf>> {
        Ok(self
            .projects
            .list()
            .await
            .map_err(HarnessError::Other)?
            .into_iter()
            .map(|project| project.cwd.canonicalize().unwrap_or(project.cwd))
            .collect())
    }

    pub async fn add_tool_store(&self, path: &Path) -> Result<Vec<ToolStore>> {
        let state = self.sessions.state_dir.canonicalize()?;
        let projects = self.registered_projects().await?;
        let bounds = tool_stores::Boundaries {
            owner_home: self.sandbox.owner_home(),
            state: &state,
            projects: &projects,
        };
        tool_stores::admit(&bounds, path)?;
        let in_catalog = tool_stores::is_in_catalog(self.sandbox.owner_home(), path);
        let listed = self.tool_stores().await?;
        if !listed.iter().any(|store| store.path == path) {
            tool_stores::within_count(listed.len() + 1)?;
        }
        let path = path.to_string_lossy().into_owned();
        self.store
            .call(move |db, clock| {
                if in_catalog {
                    db.execute("DELETE FROM tool_store_choices_v1 WHERE path=?1", [path])?;
                } else {
                    db.execute(
                        "INSERT OR REPLACE INTO tool_store_choices_v1(path,added,at_ms) VALUES(?1,1,?2)",
                        params![path, clock.now_ms()],
                    )?;
                }
                Ok(())
            })
            .await?;
        self.tool_stores().await
    }

    pub async fn remove_tool_store(&self, path: &Path) -> Result<Vec<ToolStore>> {
        let listed = self
            .tool_stores()
            .await?
            .into_iter()
            .find(|store| store.path == path)
            .ok_or_else(|| HarnessError::NotFound(path.display().to_string()))?;
        let path = path.to_string_lossy().into_owned();
        self.store
            .call(move |db, clock| {
                match listed.source {
                    ToolStoreSource::Catalog => db.execute(
                        "INSERT OR REPLACE INTO tool_store_choices_v1(path,added,at_ms) VALUES(?1,0,?2)",
                        params![path, clock.now_ms()],
                    )?,
                    ToolStoreSource::Owner => {
                        db.execute("DELETE FROM tool_store_choices_v1 WHERE path=?1", [path])?
                    }
                };
                Ok(())
            })
            .await?;
        self.tool_stores().await
    }

    pub(crate) async fn tool_mounts(&self) -> Result<ToolMounts> {
        let choices = self.tool_store_choices().await?;
        let state = self.sessions.state_dir.canonicalize()?;
        let projects = self.registered_projects().await?;
        tool_stores::mounts(
            &tool_stores::Boundaries {
                owner_home: self.sandbox.owner_home(),
                state: &state,
                projects: &projects,
            },
            &choices,
        )
    }

    pub(crate) async fn gate_launch(
        &self,
        project_id: &str,
        cwd: &Path,
        argv: &[String],
        product_mounts: &[(PathBuf, PathBuf)],
    ) -> Result<Vec<String>> {
        let tools = self.tool_mounts().await?;
        let home = Path::new("gates").join(project_id).join("home");
        self.sandbox
            .folder_launch(
                &self.projects,
                &self.sessions.state_dir,
                super::sandbox::FolderLaunch {
                    home: &home,
                    cwd,
                    product_mounts,
                    is_writable: true,
                    is_terminal: false,
                    network: SandboxNetwork::Shared,
                },
                argv,
                &tools,
            )
            .await
    }

    pub async fn grant_outside_sandbox(
        &self,
        chat_id: &str,
        cwd: &Path,
    ) -> Result<OutsideSandboxGrant> {
        validate_id(chat_id)?;
        let cwd = cwd.canonicalize()?;
        let _guard = self.operations.lock().await;
        let instance_id = match load_chat(&self.store, chat_id).await? {
            Some(chat) if chat.spec.cwd != cwd => {
                return Err(HarnessError::Invalid(
                    "the grant must name the folder the chat works in".into(),
                ));
            }
            Some(chat) => Some(chat.instance_id),
            None => None,
        };
        let grant = OutsideSandboxGrant {
            chat_id: chat_id.to_owned(),
            cwd,
            granted_at_ms: now_ms(),
            ends_at_ms: now_ms() + OUTSIDE_SANDBOX_LIFETIME_MS,
        };
        let stored = grant.clone();
        let refusal = self
            .store
            .call(move |db, _| {
                let tx = db.transaction()?;
                if let Some(refusal) =
                    crate::away::owners_step_refusal(&tx, "Letting a chat work outside the sandbox")?
                {
                    return Ok(Some(refusal));
                }
                tx.execute(
                    "INSERT OR REPLACE INTO full_access_grants_v2(chat_id,instance_id,cwd,granted_at_ms,ends_at_ms) VALUES(?1,?2,?3,?4,?5)",
                    params![
                        stored.chat_id,
                        instance_id,
                        stored.cwd.to_string_lossy(),
                        stored.granted_at_ms,
                        stored.ends_at_ms
                    ],
                )?;
                tx.commit()?;
                Ok(None)
            })
            .await?;
        match refusal {
            Some(refusal) => Err(HarnessError::Conflict(refusal)),
            None => Ok(grant),
        }
    }

    async fn live_grant(&self, chat_id: &str, instance_id: Option<&str>, cwd: &Path) -> Result<()> {
        let (chat_id, instance_id, cwd) = (
            chat_id.to_owned(),
            instance_id.map(str::to_owned),
            cwd.to_string_lossy().into_owned(),
        );
        let live: bool = self
            .store
            .call(move |db, clock| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM full_access_grants_v2 WHERE chat_id=?1 AND instance_id IS ?2 AND cwd=?3 AND ends_at_ms>?4)",
                    params![chat_id, instance_id, cwd, clock.now_ms()],
                    |row| row.get(0),
                )?)
            })
            .await?;
        if live {
            Ok(())
        } else {
            Err(HarnessError::Invalid(
                "working outside the sandbox needs the owner's live grant for this chat and its folder, made with POST /v2/chats/{id}/outside-sandbox".into(),
            ))
        }
    }

    pub fn attach_environment(&self, environment: Arc<EnvironmentService>) -> Result<()> {
        self.environment.set(environment).map_err(|_| {
            HarnessError::Conflict("the chat service already has its environment".into())
        })
    }

    pub async fn create(&self, request: ChatCreateRequest) -> Result<ChatRecord> {
        self.create_inner(request, ChatRole::Goblin).await
    }

    pub(crate) fn environment(&self) -> Option<&Arc<EnvironmentService>> {
        self.environment.get()
    }

    /// Atomically register a new chat and the singleton CEO binding. A failed
    /// competing bind rolls back the chat record, not just its CEO assignment.
    pub async fn create_ceo(
        &self,
        request: ChatCreateRequest,
        project_id: String,
    ) -> Result<ChatRecord> {
        let role = ChatRole::Ceo {
            project_to_bind: Some(project_id),
        };
        self.create_inner(request, role).await
    }

    pub async fn create_ceo_successor(&self, request: ChatCreateRequest) -> Result<ChatRecord> {
        let role = ChatRole::Ceo {
            project_to_bind: None,
        };
        self.create_inner(request, role).await
    }

    async fn create_inner(
        &self,
        mut request: ChatCreateRequest,
        role: ChatRole,
    ) -> Result<ChatRecord> {
        validate_id(&request.id)?;
        let request_digest = digest(&request)?;
        let _guard = self.operations.lock().await;
        if let Some(existing) = load_chat(&self.store, &request.id).await? {
            let binds_a_ceo = matches!(
                role,
                ChatRole::Ceo {
                    project_to_bind: Some(_)
                }
            );
            if binds_a_ceo || existing.request_digest != request_digest {
                return Err(HarnessError::Conflict(
                    "chat ID already describes a different launch profile".into(),
                ));
            }
            return record(&self.store, existing).await;
        }
        request.cwd = request.cwd.canonicalize()?;
        if !request.cwd.is_dir() || request.cwd.to_str().is_none() {
            return Err(HarnessError::Invalid(
                "project must be a UTF-8 directory".into(),
            ));
        }
        request.executable = executable_path(&request.executable, &request.cwd)?;
        if let Some(bridge) = &mut request.options.mcp_bridge {
            bridge.command = executable_path(&bridge.command, &request.cwd)?;
        }
        request
            .resources
            .validate()
            .map_err(|e| HarnessError::Invalid(e.to_string()))?;
        if !(-1000..=1000).contains(&request.priority)
            || request.title.as_ref().is_some_and(|v| v.len() > 256)
        {
            return Err(HarnessError::Invalid(
                "title or priority exceeds its bound".into(),
            ));
        }
        wrapper::validate_environment(&request.environment)?;
        if request.options.sandbox.mode == SandboxMode::OutsideSandbox {
            self.live_grant(&request.id, None, &request.cwd).await?;
        } else {
            self.sandbox.program()?;
            super::sandbox::admit_project(&self.sessions.state_dir.canonicalize()?, &request.cwd)?;
        }
        let instance_id = Uuid::new_v4().to_string();
        let directory = self.directory.join(&instance_id);
        private_dir(&directory)?;
        private_dir(&directory.join("pi-state"))?;
        let validation = LaunchDescriptor {
            version: 1,
            interactive: false,
            turn_id: "validate".into(),
            kind: request.kind,
            executable: request.executable.clone(),
            cwd: request.cwd.clone(),
            text: "validate".into(),
            model: request.model.clone(),
            resume_id: None,
            pi_session_file: directory.join("pi-state/session.jsonl"),
            environment: request.environment.clone(),
            delivered: Delivery::default(),
            options: request.options.clone(),
            containment: Containment::Uncontained,
            attachments: Vec::new(),
        };
        wrapper::validate_descriptor(&validation)?;
        if request.kind != HarnessKind::ClaudeCode
            && (request.options.claude_mcp_config.is_some() || request.options.claude_strict_mcp)
        {
            return Err(HarnessError::Invalid(
                "Claude MCP options cannot configure another harness".into(),
            ));
        }
        if request.kind != HarnessKind::Pi && request.options.pi_provider.is_some() {
            return Err(HarnessError::Invalid(
                "Pi provider option cannot configure another harness".into(),
            ));
        }
        if request.options.pi_provider.is_some() && request.model.is_none() {
            return Err(HarnessError::Invalid(
                "Pi provider selection requires an explicit model".into(),
            ));
        }
        let now = now_ms();
        let mut value = StoredChat {
            request_digest,
            instance_id,
            name: None,
            spec: request,
            created_at_ms: now,
            updated_at_ms: now,
        };
        let value = self
            .store
            .call(move |connection, clock| {
                let tx = connection.transaction()?;
                if matches!(role, ChatRole::Goblin) {
                    value.name = Some(goblin_names::name_for_new_goblin(
                        &tx,
                        &value.spec.id,
                        clock.now_ms(),
                    )?);
                }
                tx.execute(
                    "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
                    params![value.spec.id, serde_json::to_string(&value)?],
                )?;
                tx.execute(
                    "UPDATE full_access_grants_v2 SET instance_id=?2 WHERE chat_id=?1 AND instance_id IS NULL",
                    params![value.spec.id, value.instance_id],
                )?;
                if let ChatRole::Ceo {
                    project_to_bind: Some(project_id),
                } = role
                {
                    tx.execute(
                        "INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,?1,?2)",
                        params![project_id, value.spec.id],
                    )?;
                }
                tx.commit()?;
                Ok(value)
            })
            .await?;
        record(&self.store, value).await
    }

    pub async fn sandboxed_chat_ids(&self) -> Result<BTreeSet<String>> {
        Ok(self
            .store
            .call(|db, _| {
                Ok(db
                    .prepare("SELECT id FROM sandboxed_chats_v1")?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await?)
    }

    pub async fn list(&self) -> Result<Vec<ChatRecord>> {
        let mut records = Vec::new();
        for chat in all_chats(&self.store).await? {
            records.push(record(&self.store, chat).await?);
        }
        Ok(records)
    }
    pub async fn status(&self, id: &str) -> Result<ChatRecord> {
        let chat = load_chat(&self.store, id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(id.into()))?;
        record(&self.store, chat).await
    }

    /// Idempotency is keyed by the caller's turn ID and exact message text.
    /// A new message resumes only the last confirmed provider session, never
    /// another chat's most-recent session. Ambiguous prior work blocks dispatch.
    pub async fn turn(&self, chat_id: &str, request: TurnRequest) -> Result<TurnRecord> {
        self.turn_inner(chat_id, request, Vec::new(), false).await
    }

    pub async fn turn_with_attachments(
        &self,
        chat_id: &str,
        request: TurnRequest,
        attachments: Vec<String>,
    ) -> Result<TurnRecord> {
        self.turn_inner(chat_id, request, attachments, false).await
    }

    /// A startup prompt may initialize an empty chat once, but may not add
    /// another turn to an existing conversation after a reload or retry.
    pub async fn first_turn(&self, chat_id: &str, request: TurnRequest) -> Result<TurnRecord> {
        self.turn_inner(chat_id, request, Vec::new(), true).await
    }

    async fn turn_inner(
        &self,
        chat_id: &str,
        request: TurnRequest,
        attachments: Vec<String>,
        only_first: bool,
    ) -> Result<TurnRecord> {
        let _guard = self.operations.lock().await;
        self.sessions.ensure_accepting()?;
        self.turn_locked(chat_id, request, attachments, only_first, None)
            .await
    }

    async fn turn_locked(
        &self,
        chat_id: &str,
        request: TurnRequest,
        attachments: Vec<String>,
        only_first: bool,
        queued: Option<StoredMessage>,
    ) -> Result<TurnRecord> {
        message_queue::validate_message(&request, &attachments)?;
        let request_digest = message_queue::message_digest(&request, &attachments)?;
        let mut chat = load_chat(&self.store, chat_id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))?;
        let turns = load_turns(&self.store, chat_id).await?;
        if let Some(previous) = turns.iter().find(|v| v.record.id == request.id) {
            if previous.request_digest != request_digest {
                return Err(HarnessError::Conflict(
                    "turn ID already describes a different message".into(),
                ));
            }
            return Ok(previous.record.clone());
        }
        if queued.is_none() {
            let queue = load_queue(&self.store, chat_id).await?;
            if queue.iter().any(|item| item.record.id == request.id) {
                return Err(HarnessError::Conflict(
                    "message ID belongs to the durable message queue".into(),
                ));
            }
            if queue
                .iter()
                .any(|item| item.record.state == MessageQueueState::Pending)
            {
                return Err(HarnessError::Conflict(
                    "pending messages exist; enqueue or manage them instead of bypassing the queue"
                        .into(),
                ));
            }
        }
        if only_first && !turns.is_empty() {
            return Err(HarnessError::Conflict(
                "conversation already initialized; open its existing turns".into(),
            ));
        }
        if turns.len() >= 1000 {
            return Err(HarnessError::Invalid(
                "chat reached 1000 turns; start a new chat".into(),
            ));
        }
        if turns.iter().any(|v| !v.record.state.is_terminal()) {
            return Err(HarnessError::Conflict("the prior turn is active or uncertain; inspect or cancel it before sending another message".into()));
        }
        let takeovers = load_takeovers(&self.store, chat_id).await?;
        if takeovers.iter().any(|v| !v.record.state.is_terminal()) {
            return Err(HarnessError::Conflict("interactive takeover is active or uncertain; finish or reconcile it before sending another message".into()));
        }
        self.ensure_quiescent(turns.iter().chain(&takeovers))
            .await?;
        let resume_id = turns
            .last()
            .and_then(|v| v.record.provider_session_id.clone());
        if !turns.is_empty() && resume_id.is_none() {
            return Err(HarnessError::Conflict("the previous turn has no confirmed provider session; create a new chat instead of guessing".into()));
        }
        let mut executable = chat.spec.executable.clone();
        let mut environment = chat.spec.environment.clone();
        let mut options = chat.spec.options.clone();
        if let Some(current) = self
            .current_program(&chat, turns.last(), resume_id.is_some())
            .await?
        {
            executable = current.executable;
            options.acp_arguments = current.arguments;
            for (name, value) in &current.replaced_environment {
                if environment.set.get(name) == Some(value) {
                    environment.set.remove(name);
                }
            }
            environment.set.extend(current.environment);
        }
        if options.sandbox.mode == SandboxMode::OutsideSandbox {
            self.live_grant(chat_id, Some(&chat.instance_id), &chat.spec.cwd)
                .await?;
        }
        let account = match options.sandbox.mode {
            SandboxMode::OutsideSandbox => TurnAccount::NoAccount,
            _ => {
                self.account_for(&executable, turns.last(), resume_id.is_some())
                    .await?
            }
        };
        let installed_folder = self.installed_folder(&executable).await?;
        let containment = super::sandbox::contain(
            &self.sandbox,
            &self.projects,
            &self.sessions.state_dir,
            &chat.spec.cwd,
            super::sandbox::LaunchedProgram {
                executable: &executable,
                account: account.home(),
                installed_folder: installed_folder.as_deref(),
            },
            &options,
            self.tool_mounts().await?,
        )
        .await?;
        let delivered = match (chat.spec.kind, self.environment.get()) {
            (HarnessKind::Acp, Some(delivery)) => {
                delivery
                    .session_delivery(&executable, &chat.spec.cwd, !account.is_named())
                    .await?
            }
            _ => Delivery::default(),
        };
        let project = match attachments.is_empty() {
            true => None,
            false => self.projects.owner_of(&chat.spec.cwd).await?,
        };
        let files = crate::attachments::sent_files(
            &self.store,
            &self.sessions.state_dir,
            chat_id,
            project.clone(),
            attachments.clone(),
        )
        .await?;
        let nonce = Uuid::new_v4().to_string();
        let directory = self.directory.join(&chat.instance_id).join(&nonce);
        private_dir(&directory)?;
        super::permission::write_policy(
            &directory,
            &chat_permissions(&self.store, chat_id, None).await?,
        )?;
        let descriptor = LaunchDescriptor {
            version: 1,
            interactive: false,
            turn_id: request.id.clone(),
            kind: chat.spec.kind,
            executable,
            cwd: chat.spec.cwd.clone(),
            text: request.text.clone(),
            model: chat.spec.model.clone(),
            resume_id,
            pi_session_file: self
                .directory
                .join(&chat.instance_id)
                .join("pi-state/session.jsonl"),
            environment,
            delivered,
            options,
            containment,
            attachments: files,
        };
        wrapper::validate_descriptor(&descriptor)?;
        let descriptor_path = directory.join("launch.json");
        write_json(&descriptor_path, &descriptor)?;
        let session_id = format!("chat-{}", nonce);
        let session_request = SessionStartRequest {
            id: session_id.clone(),
            cwd: chat.spec.cwd.clone(),
            argv: vec![
                self.wrapper.to_string_lossy().into_owned(),
                "internal-harness-run".into(),
                descriptor_path.to_string_lossy().into_owned(),
            ],
            resources: chat.spec.resources.clone(),
            priority: chat.spec.priority,
        };
        let now = now_ms();
        let turn = StoredTurn {
            interactive: false,
            request_digest,
            directory,
            session_request,
            record: TurnRecord {
                id: request.id,
                session_id,
                state: TurnState::Queued,
                text: request.text,
                provider_session_id: None,
                exit_code: None,
                error: None,
                failure: None,
                created_at_ms: now,
                updated_at_ms: now,
            },
            cancel_operation: None,
            usage: None,
            activity: None,
            compaction: None,
            has_shown_plan: false,
            pictures_shown: 0,
            program: Some(descriptor.executable.clone()),
            account,
            edits_recorded: 0,
        };
        chat.updated_at_ms = now;
        let chat_encoded = serde_json::to_string(&chat)?;
        let turn_encoded = serde_json::to_string(&turn)?;
        let chat_id = chat_id.to_owned();
        let turn_id = turn.record.id.clone();
        let text = turn.record.text.clone();
        let ordinal = turns.len() as i64;
        self.store
            .call(move |connection, _| {
                let tx = connection.transaction()?;
                tx.execute(
                    "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES(?1,?2,?3,?4)",
                    params![chat_id, turn_id, ordinal, turn_encoded],
                )?;
                crate::away::record_owner_turn(&tx, &chat_id, &turn_id, &text, now)?;
                if let Some(project) = &project {
                    crate::attachments::use_in(&tx, project, &chat_id, &turn_id, &attachments)?;
                }
                tx.execute(
                    "UPDATE harness_chats SET stored=?2 WHERE id=?1",
                    params![chat_id, chat_encoded],
                )?;
                if let Some(queued) = queued {
                    message_queue::mark_dispatched(&tx, &chat_id, queued, now)?;
                }
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(turn.record)
    }

    /// Hand the confirmed provider conversation to an interactive Herdr
    /// terminal. Intent is durable before the shared session queue can launch.
    pub async fn takeover(
        &self,
        chat_id: &str,
        request: TakeoverRequest,
    ) -> Result<TakeoverRecord> {
        validate_id(&request.operation_id)?;
        let request_digest = digest(&request)?;
        let _guard = self.operations.lock().await;
        self.sessions.ensure_accepting()?;
        let mut chat = load_chat(&self.store, chat_id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))?;
        let takeovers = load_takeovers(&self.store, chat_id).await?;
        if let Some(previous) = takeovers
            .iter()
            .find(|v| v.record.id == request.operation_id)
        {
            if previous.request_digest != request_digest {
                return Err(HarnessError::Conflict(
                    "takeover operation ID already describes another request".into(),
                ));
            }
            return takeover_record(previous);
        }
        if !load_pending(&self.store, chat_id).await?.is_empty() {
            return Err(HarnessError::Conflict(
                "resolve pending messages before interactive takeover".into(),
            ));
        }
        if chat.spec.kind == HarnessKind::Acp {
            return Err(HarnessError::Invalid(
                "ACP conversations have no native terminal takeover".into(),
            ));
        }
        if chat.spec.options.restricted_review {
            return Err(HarnessError::Invalid("restricted review conversations cannot enter interactive mode without weakening native configuration restrictions".into()));
        }
        if takeovers.len() >= 1000 {
            return Err(HarnessError::Invalid(
                "chat reached 1000 interactive takeovers; start a new chat".into(),
            ));
        }
        let turns = load_turns(&self.store, chat_id).await?;
        if turns
            .iter()
            .chain(&takeovers)
            .any(|v| !v.record.state.is_terminal())
        {
            return Err(HarnessError::Conflict("the prior turn or takeover is active or uncertain; finish or reconcile it before taking over".into()));
        }
        self.ensure_quiescent(turns.iter().chain(&takeovers))
            .await?;
        let provider_session_id=turns.last().and_then(|v|v.record.provider_session_id.clone()).ok_or_else(||HarnessError::Conflict("interactive takeover requires a confirmed provider session ID from a completed structured invocation".into()))?;
        let account = turns
            .last()
            .map(|turn| turn.account.clone())
            .unwrap_or_default();
        if chat.spec.options.sandbox.mode == SandboxMode::OutsideSandbox {
            self.live_grant(chat_id, Some(&chat.instance_id), &chat.spec.cwd)
                .await?;
        }
        let installed_folder = self.installed_folder(&chat.spec.executable).await?;
        let containment = super::sandbox::contain(
            &self.sandbox,
            &self.projects,
            &self.sessions.state_dir,
            &chat.spec.cwd,
            super::sandbox::LaunchedProgram {
                executable: &chat.spec.executable,
                account: account.home(),
                installed_folder: installed_folder.as_deref(),
            },
            &chat.spec.options,
            self.tool_mounts().await?,
        )
        .await?;
        let files = crate::attachments::sent_files(
            &self.store,
            &self.sessions.state_dir,
            chat_id,
            None,
            Vec::new(),
        )
        .await?;
        let nonce = Uuid::new_v4().to_string();
        let directory = self.directory.join(&chat.instance_id).join(&nonce);
        private_dir(&directory)?;
        let descriptor = LaunchDescriptor {
            version: 1,
            interactive: true,
            turn_id: request.operation_id.clone(),
            kind: chat.spec.kind,
            executable: chat.spec.executable.clone(),
            cwd: chat.spec.cwd.clone(),
            // A marker only. Interactive mode never submits a synthetic prompt.
            text: "Interactive takeover".into(),
            model: chat.spec.model.clone(),
            resume_id: Some(provider_session_id.clone()),
            pi_session_file: self
                .directory
                .join(&chat.instance_id)
                .join("pi-state/session.jsonl"),
            environment: chat.spec.environment.clone(),
            delivered: Delivery::default(),
            options: chat.spec.options.clone(),
            containment,
            attachments: files,
        };
        wrapper::validate_descriptor(&descriptor)?;
        let descriptor_path = directory.join("launch.json");
        write_json(&descriptor_path, &descriptor)?;
        let session_id = format!("takeover-{nonce}");
        let session_request = SessionStartRequest {
            id: session_id.clone(),
            cwd: chat.spec.cwd.clone(),
            argv: vec![
                self.wrapper.to_string_lossy().into_owned(),
                "internal-harness-interactive".into(),
                descriptor_path.to_string_lossy().into_owned(),
            ],
            resources: chat.spec.resources.clone(),
            priority: chat.spec.priority,
        };
        let now = now_ms();
        let execution = StoredTurn {
            interactive: true,
            request_digest,
            directory,
            session_request,
            record: TurnRecord {
                id: request.operation_id,
                session_id,
                state: TurnState::Queued,
                text: String::new(),
                provider_session_id: Some(provider_session_id),
                exit_code: None,
                error: None,
                failure: None,
                created_at_ms: now,
                updated_at_ms: now,
            },
            cancel_operation: None,
            usage: None,
            activity: None,
            compaction: None,
            has_shown_plan: false,
            pictures_shown: 0,
            program: Some(descriptor.executable.clone()),
            account,
            edits_recorded: 0,
        };
        chat.updated_at_ms = now;
        let chat_encoded = serde_json::to_string(&chat)?;
        let encoded = serde_json::to_string(&execution)?;
        let chat_id = chat_id.to_owned();
        let id = execution.record.id.clone();
        let ordinal = takeovers.len() as i64;
        self.store
            .call(move |connection, _| {
                let tx = connection.transaction()?;
                tx.execute(
                    "INSERT INTO harness_takeovers(chat_id,id,ordinal,stored) VALUES(?1,?2,?3,?4)",
                    params![chat_id, id, ordinal, encoded],
                )?;
                tx.execute(
                    "UPDATE harness_chats SET stored=?2 WHERE id=?1",
                    params![chat_id, chat_encoded],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        takeover_record(&execution)
    }

    pub async fn takeovers(&self, chat_id: &str) -> Result<Vec<TakeoverRecord>> {
        load_chat(&self.store, chat_id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))?;
        load_takeovers(&self.store, chat_id)
            .await?
            .iter()
            .map(takeover_record)
            .collect()
    }

    pub async fn cancel_takeover(
        &self,
        chat_id: &str,
        takeover_id: &str,
        operation_id: &str,
    ) -> Result<TakeoverRecord> {
        validate_id(operation_id)?;
        let _guard = self.operations.lock().await;
        let mut execution = load_takeovers(&self.store, chat_id)
            .await?
            .into_iter()
            .find(|v| v.record.id == takeover_id)
            .ok_or_else(|| HarnessError::NotFound(takeover_id.into()))?;
        if execution
            .cancel_operation
            .as_ref()
            .is_some_and(|previous| previous != operation_id)
        {
            return Err(HarnessError::Conflict("takeover cancellation already has an idempotency key; inspect its outcome before replacing it".into()));
        }
        if execution.record.state.is_terminal() {
            return takeover_record(&execution);
        }
        execution.cancel_operation = Some(operation_id.into());
        execution.record.state = TurnState::Cancelling;
        execution.record.updated_at_ms = now_ms();
        save_turn(&self.store, chat_id, &execution).await?;
        self.reconcile(chat_id, &mut execution).await?;
        takeover_record(&execution)
    }

    async fn ensure_quiescent<'a>(
        &self,
        executions: impl Iterator<Item = &'a StoredTurn>,
    ) -> Result<()> {
        for execution in executions {
            let request = &execution.session_request;
            match self.sessions.status_matching(&request.id,request).await {
                Ok(session) if !session.reservation_held&&session.unresolved_operations.is_empty()&&matches!(session.launch_state.as_str(),"finished"|"cancelled")=>{},
                Err(SessionError::NotFound(_)) if execution.record.state==TurnState::Cancelled=>{},
                Ok(_)=>return Err(HarnessError::Conflict("a prior invocation retains an active reservation or unresolved control operation".into())),
                Err(error)=>return Err(error.into()),
            }
        }
        Ok(())
    }

    pub async fn events(
        &self,
        chat_id: &str,
        turn_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<ChatEvent>> {
        if limit == 0 || limit > 1000 {
            return Err(HarnessError::Invalid("event limit must be 1–1000".into()));
        }
        let turn = load_turns(&self.store, chat_id)
            .await?
            .into_iter()
            .find(|v| v.record.id == turn_id)
            .ok_or_else(|| HarnessError::NotFound(turn_id.into()))?;
        let path = turn.directory.join("events.jsonl");
        if !path.exists() {
            return Ok(Vec::new());
        }
        tokio::task::spawn_blocking(move || {
            let bytes = wrapper::read_private_bytes(&path, MAX_JOURNAL)?;
            let mut events = Vec::new();
            for (expected, line) in (1_u64..).zip(bytes.split_inclusive(|b| *b == b'\n')) {
                if line.last() != Some(&b'\n') {
                    break;
                } // Writer may be between writes.
                if line.len() > MAX_EVENT_LINE {
                    return Err(HarnessError::Invalid(
                        "stored event exceeds line budget".into(),
                    ));
                }
                let event: ChatEvent = serde_json::from_slice(line)?;
                if event.turn_id != turn.record.id || event.seq != expected {
                    return Err(HarnessError::Invalid(
                        "event journal identity or sequence mismatch".into(),
                    ));
                }
                if event.seq > after_seq {
                    events.push(event);
                    if events.len() == limit {
                        break;
                    }
                }
            }
            Ok(events)
        })
        .await
        .map_err(|e| HarnessError::Other(e.into()))?
    }

    /// Owner-only live permission inbox. The journal and request files stay
    /// beside the original turn; stale requests from stopped turns cannot
    /// become approvals for a different invocation.
    pub async fn permissions(&self) -> Result<Vec<super::PermissionCard>> {
        let (silenced_since, waiting) = self.waiting_permissions().await?;
        Ok(waiting
            .into_iter()
            .filter(|card| silenced_since.is_none_or(|since| card.request.created_at_ms < since))
            .collect())
    }

    pub async fn hold_permissions(&self) -> Result<Vec<crate::away::HeldPermission>> {
        let (silenced_since, waiting) = self.waiting_permissions().await?;
        if silenced_since.is_none() {
            return Ok(Vec::new());
        }
        Ok(waiting
            .into_iter()
            .map(|card| crate::away::HeldPermission {
                chat_id: card.chat_id,
                request_id: card.request.id,
                title: card.request.title,
                created_at_ms: card.request.created_at_ms,
            })
            .collect())
    }

    async fn running_permission_turns(&self) -> Result<Vec<(String, StoredTurn)>> {
        let turns: Vec<(String, StoredTurn)> = self.store.call(|db, _| {
            let mut stmt = db.prepare(
                "SELECT t.chat_id,t.stored FROM harness_turns t JOIN harness_chats c ON c.id=t.chat_id
                 WHERE t.rowid IN (SELECT rowid FROM harness_turns
                     WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled'))
                 AND json_extract(t.stored,'$.record.state')='running'
                 AND json_extract(c.stored,'$.spec.kind')='acp'
                 AND COALESCE(json_extract(c.stored,'$.spec.options.restricted_review'),0)=0
                 ORDER BY t.chat_id,t.ordinal",
            )?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows.into_iter()
                .map(|(chat, stored)| Ok((chat, serde_json::from_str(&stored)?)))
                .collect()
        }).await?;
        Ok(turns
            .into_iter()
            .filter(|(_, turn)| turn.cancel_operation.is_none() && !turn.interactive)
            .collect())
    }

    async fn waiting_permissions(&self) -> Result<(Option<i64>, Vec<super::PermissionCard>)> {
        let silenced_since = self
            .store
            .call(|db, _| crate::away::silenced_since(db))
            .await?;
        let turns = self.running_permission_turns().await?;
        let waiting = tokio::task::spawn_blocking(move || {
            let mut waiting = Vec::new();
            for (chat_id, turn) in turns {
                for request in super::permission::pending(&turn.directory, &turn.record.id)? {
                    waiting.push(super::PermissionCard::new(chat_id.clone(), request));
                }
            }
            waiting.sort_by_key(|card| card.request.created_at_ms);
            Ok::<_, HarnessError>(waiting)
        })
        .await
        .map_err(|error| HarnessError::Other(error.into()))??;
        Ok((silenced_since, waiting))
    }

    pub async fn set_approval_mode(
        &self,
        chat_id: &str,
        mode: ApprovalMode,
        client: crate::decided_by::Client,
    ) -> Result<super::ChatPermissions> {
        self.store
            .call(|db, _| crate::away::require_readable(db))
            .await?;
        let _guard = self.operations.lock().await;
        let chat = load_chat(&self.store, chat_id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))?;
        if matches!(client, crate::decided_by::Client::Phone { .. })
            && (mode == ApprovalMode::FullAccess
                || chat.spec.options.sandbox.mode == SandboxMode::OutsideSandbox)
        {
            return Err(HarnessError::Forbidden(
                "only the desktop can select full access or change the mode outside the sandbox"
                    .into(),
            ));
        }
        let stored = serde_json::to_value(mode)?
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| HarnessError::Invalid("unnamed approval mode".into()))?;
        let current = chat_permissions(&self.store, chat_id, None).await?;
        self.write_policies(
            chat_id,
            &super::ChatPermissions {
                mode: current.mode.min(mode),
                allowed_in_chat: BTreeSet::new(),
            },
        )
        .await?;
        let id = chat_id.to_owned();
        let refusal = self
            .store
            .call(move |connection, clock| {
                let tx = connection.transaction()?;
                crate::away::require_readable(&tx)?;
                if (mode == ApprovalMode::FullAccess || mode > current.mode)
                    && let Some(refusal) = crate::away::owners_step_refusal(&tx, match mode {
                        ApprovalMode::FullAccess => "Giving a chat full access",
                        _ => "Letting a chat auto-accept edits",
                    })?
                {
                    return Ok(Some(refusal));
                }
                tx.execute(
                    "INSERT OR REPLACE INTO chat_permission_modes_v1(chat_id,mode,set_at_ms) VALUES(?1,?2,?3)",
                    params![id, stored, clock.now_ms()],
                )?;
                tx.execute(
                    "DELETE FROM chat_allowed_operations_v1 WHERE chat_id=?1",
                    [&id],
                )?;
                tx.commit()?;
                Ok(None)
            })
            .await?;
        if let Some(refusal) = refusal {
            return Err(HarnessError::Conflict(refusal));
        }
        self.reach_running_turns(chat_id).await
    }

    async fn write_policies(
        &self,
        chat_id: &str,
        permissions: &super::ChatPermissions,
    ) -> Result<()> {
        for turn in open_executions(&self.store, chat_id).await? {
            if !turn.interactive && turn.directory.is_dir() {
                super::permission::write_policy(&turn.directory, permissions)?;
            }
        }
        Ok(())
    }

    async fn reach_running_turns(&self, chat_id: &str) -> Result<super::ChatPermissions> {
        let permissions = chat_permissions(&self.store, chat_id, None).await?;
        self.write_policies(chat_id, &permissions).await?;
        Ok(permissions)
    }

    pub async fn decide_permission(
        &self,
        chat_id: &str,
        turn_id: &str,
        request_id: &str,
        decision: super::PermissionDecision,
        scope: super::DecisionScope,
        client: crate::decided_by::Client,
    ) -> Result<super::PermissionDecision> {
        self.store
            .call(|db, _| crate::away::require_readable(db))
            .await?;
        let _guard = self.operations.lock().await;
        let chat = load_chat(&self.store, chat_id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))?;
        if chat.spec.kind != HarnessKind::Acp || chat.spec.options.restricted_review {
            return Err(HarnessError::Invalid(
                "this chat does not allow owner-selected ACP permissions".into(),
            ));
        }
        if matches!(client, crate::decided_by::Client::Phone { .. })
            && chat.spec.options.sandbox.mode == SandboxMode::OutsideSandbox
        {
            return Err(HarnessError::Forbidden(
                "a phone cannot answer a request in a chat that works outside the sandbox".into(),
            ));
        }
        let turn = load_turns(&self.store, chat_id)
            .await?
            .into_iter()
            .find(|turn| turn.record.id == turn_id)
            .ok_or_else(|| HarnessError::NotFound(turn_id.into()))?;
        let active = turn.record.state == TurnState::Running
            && turn.cancel_operation.is_none()
            && !turn.interactive;
        let request = super::permission::request(&turn.directory, turn_id, request_id)?;
        let allows = decision.option_index.is_some_and(|index| {
            request.options.iter().any(|option| {
                option.index == index && option.kind == super::PermissionKind::AllowOnce
            })
        });
        if chat.spec.options.sandbox.mode == SandboxMode::ProjectReadonly && allows {
            return Err(HarnessError::Invalid(
                "Plan cannot approve a permission request".into(),
            ));
        }
        let operation = match scope {
            super::DecisionScope::Once => None,
            super::DecisionScope::Chat => {
                Some(request.grant.filter(|_| allows && request.is_whole).ok_or_else(|| HarnessError::Invalid(
                    "only a command or file change shown whole can be allowed for the rest of the chat".into(),
                ))?)
            }
        };
        if let Some(existing) =
            super::permission::check(&turn.directory, turn_id, request_id, &decision, active)?
        {
            self.reach_running_turns(chat_id).await?;
            return Ok(existing);
        }
        let narrowed = chat_permissions(&self.store, chat_id, Some(request_id)).await?;
        self.write_policies(chat_id, &narrowed).await?;
        let keys: [String; 3] = [chat_id.into(), turn_id.into(), request_id.into()];
        let id = chat_id.to_owned();
        let request_key = request_id.to_owned();
        let refusal = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                if let Some(refusal) =
                    crate::away::owners_step_refusal(&tx, "Answering a permission request")?
                {
                    return Ok(Some(refusal));
                }
                let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                crate::decided_by::record_overwriting(
                    &tx,
                    crate::decided_by::Decision::Permission,
                    &keys,
                    &client,
                    clock.now_ms(),
                )?;
                tx.execute(
                    "DELETE FROM chat_allowed_operations_v1 WHERE chat_id=?1 AND granted_by=?2",
                    params![id, request_key],
                )?;
                if let Some(operation) = operation {
                    tx.execute(
                        "INSERT INTO chat_allowed_operations_v1(chat_id,operation,allowed_at_ms,granted_by) VALUES(?1,?2,?3,?4) ON CONFLICT(chat_id,operation) DO NOTHING",
                        params![id, operation, clock.now_ms(), request_key],
                    )?;
                    let held = tx.prepare("SELECT operation FROM chat_allowed_operations_v1 WHERE chat_id=?1")?
                        .query_map([&id], |row| row.get(0))?
                        .collect::<std::result::Result<BTreeSet<String>, _>>()?;
                    if held.len() > super::permission::MAX_GRANTS
                        || serde_json::to_vec(&held)?.len() > super::permission::MAX_GRANT_BYTES
                    {
                        return Ok(Some(
                            "this chat already has as many allowed operations as it can keep; choose another mode to clear them".into(),
                        ));
                    }
                }
                tx.commit()?;
                Ok(None)
            })
            .await?;
        self.reach_running_turns(chat_id).await?;
        if let Some(refusal) = refusal {
            return Err(HarnessError::Conflict(refusal));
        }
        let answered = super::permission::write(&turn.directory, request_id, decision)?;
        let act = crate::away::Act::AnsweredPermission {
            chat_id: chat_id.to_owned(),
            turn_id: turn_id.to_owned(),
            request_id: request_id.to_owned(),
            option_index: answered.option_index,
        };
        self.store
            .call(move |db, clock| crate::away::record_act(db, &act, clock.now_ms()))
            .await?;
        Ok(answered)
    }

    pub async fn session_is_contained(&self, session_id: &str) -> Result<bool> {
        let id = session_id.to_owned();
        let (commands, turns) = self.store.call(move |db, _| {
            let commands = db.prepare("SELECT stored FROM chat_commands_v1 WHERE id=?1")?
                .query_map([&id], |row| row.get::<_,String>(0))?
                .collect::<std::result::Result<Vec<_>,_>>()?;
            let turns = db.prepare(
                "SELECT stored FROM harness_turns WHERE json_extract(stored,'$.session_request.id')=?1
                 UNION ALL SELECT stored FROM harness_takeovers WHERE json_extract(stored,'$.session_request.id')=?1",
            )?.query_map([&id], |row| row.get::<_,String>(0))?
                .collect::<std::result::Result<Vec<_>,_>>()?;
            Ok((commands,turns))
        }).await?;
        for stored in commands {
            let command: StoredCommand = serde_json::from_str(&stored)?;
            if matches!(
                command.record.sandbox,
                SandboxMode::ProjectReadonly | SandboxMode::ProjectWrite
            ) && self
                .sessions
                .status_matching(session_id, &command.session)
                .await
                .is_ok()
            {
                return Ok(true);
            }
        }
        for stored in turns {
            let turn: StoredTurn = serde_json::from_str(&stored)?;
            if self
                .sessions
                .status_matching(session_id, &turn.session_request)
                .await
                .is_ok()
                && let Ok(launch) = wrapper::read_private::<LaunchDescriptor>(
                    &turn.directory.join("launch.json"),
                    MAX_DESCRIPTOR,
                )
                && matches!(launch.containment, Containment::Bubblewrap { .. })
                && matches!(
                    launch.options.sandbox.mode,
                    SandboxMode::ProjectReadonly | SandboxMode::ProjectWrite
                )
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub async fn run_command(
        &self,
        chat_id: &str,
        request: CommandRequest,
        client: crate::decided_by::Client,
    ) -> Result<CommandRecord> {
        validate_id(&request.id)?;
        if request.command.trim().is_empty()
            || request.command.len() > MAX_COMMAND
            || request.command.contains('\0')
        {
            return Err(HarnessError::Invalid(format!(
                "a command is 1 to {MAX_COMMAND} bytes of text"
            )));
        }
        if crate::integrations::holds_credential(&request.command) {
            return Err(HarnessError::Invalid(
                "That command holds what looks like a credential. Save it in Settings' environment variables and use its name instead".into(),
            ));
        }
        let _guard = self.operations.lock().await;
        let chat = load_chat(&self.store, chat_id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))?;
        if chat.spec.options.sandbox.product.is_some() {
            return Err(HarnessError::Forbidden(
                "a product tester has no project folder for commands".into(),
            ));
        }
        if matches!(client, crate::decided_by::Client::Phone { .. })
            && chat.spec.options.sandbox.mode == SandboxMode::OutsideSandbox
        {
            return Err(HarnessError::Forbidden(
                "a phone cannot run a command in a chat that works outside the sandbox".into(),
            ));
        }
        let (id, key) = (chat_id.to_owned(), request.id.clone());
        let existing: Option<String> = self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT stored FROM chat_commands_v1 WHERE chat_id=?1 AND id=?2",
                        params![id, key],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await?;
        let stored = match existing {
            Some(stored) => {
                let stored: StoredCommand = serde_json::from_str(&stored)?;
                if stored.record.command != request.command {
                    return Err(HarnessError::Conflict(
                        "command ID already describes a different command".into(),
                    ));
                }
                if stored.record.sandbox == SandboxMode::OutsideSandbox {
                    self.live_grant(chat_id, Some(&chat.instance_id), &chat.spec.cwd)
                        .await?;
                }
                stored
            }
            None => {
                let mode = chat.spec.options.sandbox.mode;
                let cwd = chat.spec.cwd.clone();
                let command = vec!["bash".to_owned(), "-lc".to_owned(), request.command.clone()];
                let argv = if mode == SandboxMode::OutsideSandbox {
                    self.live_grant(chat_id, Some(&chat.instance_id), &cwd)
                        .await?;
                    command
                } else {
                    let home = Path::new("commands").join(&chat.instance_id).join("home");
                    self.sandbox
                        .folder_launch(
                            &self.projects,
                            &self.sessions.state_dir,
                            super::sandbox::FolderLaunch {
                                home: &home,
                                cwd: &cwd,
                                product_mounts: &[],
                                is_writable: mode == SandboxMode::ProjectWrite
                                    && !chat.spec.options.restricted_review,
                                is_terminal: true,
                                network: chat.spec.options.sandbox.network,
                            },
                            &command,
                            &self.tool_mounts().await?,
                        )
                        .await?
                };
                let stored = StoredCommand {
                    record: CommandRecord {
                        id: request.id.clone(),
                        chat_id: chat_id.to_owned(),
                        command: request.command,
                        cwd: cwd.clone(),
                        sandbox: mode,
                        session_id: request.id.clone(),
                        created_at_ms: now_ms(),
                    },
                    session: SessionStartRequest {
                        id: request.id,
                        cwd,
                        argv,
                        resources: Default::default(),
                        priority: 0,
                    },
                };
                let encoded = serde_json::to_string(&stored)?;
                let (id, key) = (chat_id.to_owned(), stored.record.id.clone());
                self.store
                    .call(move |db, _| {
                        db.execute(
                            "INSERT INTO chat_commands_v1(chat_id,id,stored) VALUES(?1,?2,?3)",
                            params![id, key, encoded],
                        )?;
                        Ok(())
                    })
                    .await?;
                stored
            }
        };
        self.sessions.start_by(stored.session, client).await?;
        Ok(stored.record)
    }

    pub async fn steer(
        &self,
        chat_id: &str,
        turn_id: &str,
        request: TurnRequest,
    ) -> Result<SteerRecord> {
        message_queue::validate_message(&request, &[])?;
        let _guard = self.operations.lock().await;
        let chat = load_chat(&self.store, chat_id)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))?;
        if !chat.spec.options.pi_rpc {
            return Err(HarnessError::Invalid(
                "live steering requires an active Pi RPC conversation".into(),
            ));
        }
        let turn = load_turns(&self.store, chat_id)
            .await?
            .into_iter()
            .find(|turn| turn.record.id == turn_id)
            .ok_or_else(|| HarnessError::NotFound(turn_id.into()))?;
        super::steering::submit(&turn.directory, &turn.record, request)
    }

    pub async fn cancel(
        &self,
        chat_id: &str,
        turn_id: &str,
        operation_id: &str,
    ) -> Result<TurnRecord> {
        validate_id(operation_id)?;
        let _guard = self.operations.lock().await;
        let mut turn = load_turns(&self.store, chat_id)
            .await?
            .into_iter()
            .find(|v| v.record.id == turn_id)
            .ok_or_else(|| HarnessError::NotFound(turn_id.into()))?;
        if let Some(previous) = &turn.cancel_operation
            && previous != operation_id
        {
            return Err(HarnessError::Conflict("cancellation already has an idempotency key; inspect its outcome before replacing it".into()));
        }
        if turn.record.state.is_terminal() {
            return Ok(turn.record);
        }
        turn.cancel_operation = Some(operation_id.into());
        turn.record.state = TurnState::Cancelling;
        turn.record.updated_at_ms = now_ms();
        save_turn(&self.store, chat_id, &turn).await?;
        self.reconcile(chat_id, &mut turn).await?;
        Ok(turn.record)
    }

    async fn current_program(
        &self,
        chat: &StoredChat,
        last: Option<&StoredTurn>,
        resuming: bool,
    ) -> Result<Option<crate::agents::CurrentProgram>> {
        let Ok(agents) = self.sessions.state_dir.join("agents").canonicalize() else {
            return Ok(None);
        };
        if chat.spec.kind != HarnessKind::Acp || !chat.spec.executable.starts_with(&agents) {
            return Ok(None);
        }
        let last_ran = last
            .and_then(|turn| turn.program.as_deref())
            .unwrap_or(&chat.spec.executable);
        Ok(crate::agents::current_program(
            &self.store,
            &agents,
            &chat.spec.executable,
            last_ran,
            resuming,
        )
        .await?)
    }

    async fn installed_folder(&self, executable: &Path) -> Result<Option<PathBuf>> {
        let Ok(agents) = self.sessions.state_dir.join("agents").canonicalize() else {
            return Ok(None);
        };
        Ok(crate::agents::installed_folder(&self.store, &agents, executable).await?)
    }

    async fn account_for(
        &self,
        executable: &Path,
        last: Option<&StoredTurn>,
        resuming: bool,
    ) -> Result<TurnAccount> {
        let Ok(agents) = self.sessions.state_dir.join("agents").canonicalize() else {
            return Ok(TurnAccount::NoAccount);
        };
        let Some(agent) = executable
            .strip_prefix(&agents)
            .ok()
            .and_then(|inside| inside.components().next())
            .and_then(|part| part.as_os_str().to_str())
        else {
            return Ok(TurnAccount::NoAccount);
        };
        if resuming {
            return Ok(TurnAccount::Account(
                last.map_or(crate::agents::FIRST_ACCOUNT, |turn| turn.account.home())
                    .to_owned(),
            ));
        }
        match crate::agents::account_for_new_session(&self.store, agent.to_owned()).await? {
            crate::agents::AccountChoice::Free(account) => Ok(TurnAccount::Account(account)),
            crate::agents::AccountChoice::EveryAccountHeld(reason) => {
                Err(HarnessError::AccountsHeld(reason))
            }
        }
    }

    async fn turn_rows(
        &self,
        table: &'static str,
        condition: &'static str,
        after: &TurnPosition,
        limit: i64,
    ) -> Result<Vec<TurnRow>> {
        let after = after.clone();
        let rows: Vec<(String, i64, String, String)> = self
            .store
            .call(move |db, _| {
                let turns = format!(
                    "SELECT t.chat_id,t.ordinal,t.stored,COALESCE(json_extract(t.stored,'$.program'),json_extract(c.stored,'$.spec.executable')) AS program,
                       json_extract(t.stored,'$.record.updated_at_ms') AS updated_at_ms
                     FROM {table} t JOIN harness_chats c ON c.id=t.chat_id WHERE {condition}"
                );
                let mut statement = db.prepare(&format!(
                    "SELECT chat_id,ordinal,stored,program FROM (
                       SELECT * FROM ({turns} AND json_extract(t.stored,'$.record.updated_at_ms')=?1
                         AND (t.chat_id,t.ordinal)>(?2,?3) ORDER BY t.chat_id,t.ordinal LIMIT ?4)
                       UNION ALL
                       SELECT * FROM ({turns} AND json_extract(t.stored,'$.record.updated_at_ms')>?1
                         ORDER BY json_extract(t.stored,'$.record.updated_at_ms'),t.chat_id,t.ordinal LIMIT ?4))
                     ORDER BY updated_at_ms,chat_id,ordinal LIMIT ?4"
                ))?;
                let rows = statement
                    .query_map(
                        params![after.updated_at_ms, after.chat_id, after.ordinal, limit],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                    )?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .await?;
        rows.into_iter()
            .map(|(chat_id, ordinal, stored, program)| {
                let turn: StoredTurn = serde_json::from_str(&stored)?;
                Ok(TurnRow {
                    position: TurnPosition {
                        updated_at_ms: turn.record.updated_at_ms,
                        chat_id,
                        ordinal,
                    },
                    record: turn.record,
                    program: program.into(),
                    account: turn.account,
                })
            })
            .collect()
    }

    pub async fn when_quiet<T, E, F, Fut>(&self, home: &Path, then: F) -> std::result::Result<T, E>
    where
        F: FnOnce(Vec<String>) -> Fut,
        Fut: Future<Output = std::result::Result<T, E>>,
        E: From<HarnessError>,
    {
        let _guard = self.operations.lock().await;
        let mut active = Vec::new();
        for (table, kind) in [("harness_turns", "turn"), ("harness_takeovers", "takeover")] {
            let rows = self
                .turn_rows(
                    table,
                    "json_extract(t.stored,'$.record.state') NOT IN ('completed','failed','cancelled')",
                    &TurnPosition {
                        updated_at_ms: i64::MIN,
                        ..TurnPosition::default()
                    },
                    -1,
                )
                .await?;
            for row in rows.into_iter().filter(|row| row.program.starts_with(home)) {
                let state = serde_json::to_value(row.record.state)
                    .ok()
                    .and_then(|state| state.as_str().map(str::to_owned))
                    .unwrap_or_default();
                let owner = if row.record.state == TurnState::Uncertain {
                    "; reconcile or cancel it"
                } else {
                    ""
                };
                active.push(format!(
                    "{kind} {} of chat {} is {state}{owner}",
                    row.record.id, row.position.chat_id
                ));
            }
        }
        then(active).await
    }

    pub async fn pending_messages(&self) -> Result<Vec<String>> {
        Ok(self
            .store
            .call(|connection, _| {
                let mut statement = connection.prepare(
                    "SELECT chat_id,id FROM harness_message_queue_v1
                     WHERE json_extract(stored,'$.record.state')='pending' ORDER BY chat_id,ordinal",
                )?;
                let rows = statement
                    .query_map([], |row| {
                        Ok(format!(
                            "message {} of chat {} is waiting to run",
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(0)?
                        ))
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .await?)
    }

    pub async fn finished_turns(&self, after: &TurnPosition) -> Result<Vec<FinishedTurn>> {
        Ok(self
            .turn_rows(
                "harness_turns",
                "(json_extract(t.stored,'$.record.failure') IS NOT NULL OR json_extract(t.stored,'$.record.state')='completed')",
                after,
                256,
            )
            .await?
            .into_iter()
            .map(|row| FinishedTurn {
                position: row.position,
                turn_id: row.record.id,
                executable: row.program,
                account: row.account,
                failure: row.record.failure,
            })
            .collect())
    }

    pub async fn has_turns(&self, chat_id: &str) -> Result<bool> {
        let id = chat_id.to_owned();
        self.store
            .call(move |connection, _| {
                Ok(connection
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM harness_turns WHERE chat_id=?1) FROM harness_chats WHERE id=?1",
                        [id],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat_id.into()))
    }

    pub async fn is_open(&self, chat_id: &str, message_id: &str) -> Result<bool> {
        let is_pending = load_pending(&self.store, chat_id)
            .await?
            .iter()
            .any(|message| message.record.id == message_id);
        let is_running = open_executions(&self.store, chat_id)
            .await?
            .iter()
            .any(|turn| !turn.interactive && turn.record.id == message_id);
        Ok(is_pending || is_running)
    }

    pub async fn tick(&self) -> Result<()> {
        let _guard = self.operations.lock().await;
        for chat in open_chats(&self.store).await? {
            for mut turn in open_executions(&self.store, &chat.spec.id).await? {
                let saved = serde_json::to_string(&turn)?;
                if let Err(error) = self.reconcile(&chat.spec.id, &mut turn).await {
                    if matches!(error, HarnessError::Session(SessionError::Stopping)) {
                        return Ok(());
                    }
                    turn.record.error = Some(error.to_string());
                    if matches!(
                        error,
                        HarnessError::Conflict(_)
                            | HarnessError::Session(SessionError::Conflict(_))
                    ) || !matches!(turn.record.state, TurnState::Queued | TurnState::Cancelling)
                    {
                        turn.record.state = TurnState::Uncertain;
                    }
                    save_changed(&self.store, &chat.spec.id, &mut turn, &saved).await?;
                }
            }
            self.advance_queue(&chat.spec.id).await?;
        }
        Ok(())
    }

    async fn reconcile(&self, chat_id: &str, turn: &mut StoredTurn) -> Result<()> {
        let saved = serde_json::to_string(&*turn)?;
        let request = &turn.session_request;
        let mut session = match self.sessions.status_matching(&request.id, request).await {
            Ok(record) => record,
            Err(SessionError::NotFound(_)) if turn.cancel_operation.is_some() => {
                turn.record.state = TurnState::Cancelled;
                turn.record.updated_at_ms = now_ms();
                save_turn(&self.store, chat_id, turn).await?;
                return Ok(());
            }
            Err(SessionError::NotFound(_)) => self.sessions.start(request.clone()).await?,
            Err(error) => return Err(error.into()),
        };
        if let Some(operation) = &turn.cancel_operation
            && !matches!(session.launch_state.as_str(), "finished" | "cancelled")
        {
            session = self
                .sessions
                .kill(
                    &request.id,
                    SessionActionRequest {
                        operation_id: operation.clone(),
                    },
                )
                .await?;
        }
        if !session.unresolved_operations.is_empty() || session.launch_state == "uncertain" {
            turn.record.state = TurnState::Uncertain;
            turn.record.error = Some(
                "the underlying session has an unresolved operation; inspect it before continuing"
                    .into(),
            );
        } else if matches!(session.launch_state.as_str(), "finished" | "cancelled")
            && !session.reservation_held
        {
            let result_path = turn.directory.join("result.json");
            if result_path.exists() {
                let receipt: TurnReceipt = wrapper::read_private(&result_path, MAX_DESCRIPTOR)?;
                if receipt.version != 1
                    || receipt.turn_id != turn.record.id
                    || (turn.interactive
                        && receipt.provider_session_id != turn.record.provider_session_id)
                    || !matches!(
                        receipt.state,
                        TurnState::Completed
                            | TurnState::Failed
                            | TurnState::Uncertain
                            | TurnState::Cancelled
                    )
                {
                    return Err(HarnessError::Conflict(
                        "turn receipt identity or outcome mismatch".into(),
                    ));
                }
                turn.record.state = receipt.state;
                turn.record.provider_session_id = receipt.provider_session_id;
                turn.record.exit_code = receipt.exit_code;
                turn.record.error = receipt.error;
            } else if turn.cancel_operation.is_some() || session.launch_state == "cancelled" {
                turn.record.state = TurnState::Cancelled;
                turn.record.provider_session_id =
                    last_provider_session(&turn.directory, &turn.record.id)?;
                turn.record.error = Some(
                    "turn was cancelled; partial provider work may remain in the project".into(),
                );
            } else {
                turn.record.state = TurnState::Uncertain;
                turn.record.provider_session_id =
                    last_provider_session(&turn.directory, &turn.record.id)?;
                turn.record.error=Some("the session ended without a durable structured receipt; the turn was not repeated".into());
            }
        } else if turn.cancel_operation.is_some() {
            turn.record.state = TurnState::Cancelling;
        } else {
            turn.record.state = if session.launch_state == "queued" {
                TurnState::Queued
            } else {
                TurnState::Running
            };
            turn.record.error = session.last_error;
        }
        let usage_path = turn.directory.join(super::USAGE_FILE);
        if usage_path.exists() {
            let usage: ChatUsage = wrapper::read_private(&usage_path, 4096)?;
            if usage.turn_id != turn.record.id {
                return Err(HarnessError::Conflict(
                    "usage report belongs to another turn".into(),
                ));
            }
            turn.usage = Some(usage);
        }
        let activity_path = turn.directory.join(super::ACTIVITY_FILE);
        if activity_path.exists() {
            let activity: ChatActivity = wrapper::read_private(&activity_path, 4096)?;
            if activity.turn_id != turn.record.id {
                return Err(HarnessError::Conflict(
                    "activity report belongs to another turn".into(),
                ));
            }
            turn.activity = Some(activity);
        }
        let compaction_path = turn.directory.join(super::COMPACTION_FILE);
        if compaction_path.exists() {
            let compaction: ChatCompaction = wrapper::read_private(&compaction_path, 4096)?;
            if compaction.turn_id != turn.record.id {
                return Err(HarnessError::Conflict(
                    "compaction report belongs to another turn".into(),
                ));
            }
            turn.compaction = Some(compaction);
        }
        let plan_path = turn.directory.join(super::PLAN_FILE);
        if !turn.has_shown_plan && plan_path.exists() {
            let plan: PlanReport = wrapper::read_private(&plan_path, 4096)?;
            if plan.turn_id != turn.record.id {
                return Err(HarnessError::Conflict(
                    "plan report belongs to another turn".into(),
                ));
            }
            crate::shows::show_plan(&self.store, chat_id, plan).await?;
            turn.has_shown_plan = true;
        }
        while turn.pictures_shown < crate::shows::POLICY.turn_pictures {
            let number = turn.pictures_shown + 1;
            let path = turn
                .directory
                .join(format!("{}{number}", super::PICTURE_FILE));
            if !path.exists() {
                break;
            }
            let bytes = wrapper::read_private_bytes(&path, crate::shows::POLICY.picture_bytes)?;
            crate::shows::show_picture(&self.store, chat_id, &turn.record.id, number, bytes)
                .await?;
            turn.pictures_shown = number;
        }
        let edits_path = turn.directory.join(crate::overlap::EDITS_FILE);
        if edits_path.exists() {
            let report: crate::overlap::EditsReport =
                wrapper::read_private(&edits_path, crate::overlap::MAX_REPORT_BYTES)?;
            if report.turn_id != turn.record.id {
                return Err(HarnessError::Conflict(
                    "edit report belongs to another turn".into(),
                ));
            }
            if let Some(added) = report.paths.get(turn.edits_recorded..)
                && !added.is_empty()
            {
                crate::overlap::record_reported(&self.store, chat_id, added).await?;
                turn.edits_recorded = report.paths.len();
            }
        }
        let failure_path = turn.directory.join(super::FAILURE_FILE);
        if turn.record.failure.is_none() && failure_path.exists() {
            let report: crate::agents::TurnFailureReport =
                wrapper::read_private(&failure_path, 16 * 1024)?;
            if report.turn_id != turn.record.id {
                return Err(HarnessError::Conflict(
                    "failure report belongs to another turn".into(),
                ));
            }
            turn.record.failure = Some(report.into_failure(self.store.now_ms()));
        }
        save_changed(&self.store, chat_id, turn, &saved).await
    }
}

fn last_provider_session(directory: &Path, turn_id: &str) -> Result<Option<String>> {
    let descriptor: LaunchDescriptor =
        wrapper::read_private(&directory.join("launch.json"), MAX_DESCRIPTOR)?;
    if descriptor.turn_id != turn_id {
        return Err(HarnessError::Conflict(
            "descriptor belongs to another turn".into(),
        ));
    }
    let path = directory.join("events.jsonl");
    if !path.exists() {
        return Ok(descriptor.resume_id);
    }
    let bytes = wrapper::read_private_bytes(&path, MAX_JOURNAL)?;
    let mut id = descriptor.resume_id;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if line.last() != Some(&b'\n') {
            break;
        }
        let event: ChatEvent = serde_json::from_slice(line)?;
        if event.turn_id != turn_id {
            return Err(HarnessError::Conflict(
                "journal belongs to another turn".into(),
            ));
        }
        if event.kind == "session" {
            id = event
                .data
                .get("id")
                .and_then(serde_json::Value::as_str)
                .filter(|s| s.len() <= 256)
                .map(str::to_owned);
        }
    }
    Ok(id)
}
async fn all_chats(store: &StateStore) -> Result<Vec<StoredChat>> {
    Ok(store
        .call(|connection, _| {
            let mut stmt = connection.prepare("SELECT stored FROM harness_chats ORDER BY rowid")?;
            let values = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            values
                .into_iter()
                .map(|v| serde_json::from_str(&v).map_err(Into::into))
                .collect()
        })
        .await?)
}
async fn open_chats(store: &StateStore) -> Result<Vec<StoredChat>> {
    Ok(store
        .call(|connection, _| {
            let mut stmt = connection.prepare(
                "SELECT stored FROM harness_chats WHERE id IN (
                    SELECT chat_id FROM harness_turns
                    WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled')
                    UNION SELECT chat_id FROM harness_takeovers
                    WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled')
                    UNION SELECT chat_id FROM harness_message_queue_v1
                    WHERE json_extract(stored,'$.record.state')='pending')
                 ORDER BY rowid",
            )?;
            let values = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            values
                .into_iter()
                .map(|v| serde_json::from_str(&v).map_err(Into::into))
                .collect()
        })
        .await?)
}
async fn load_chat(store: &StateStore, id: &str) -> Result<Option<StoredChat>> {
    let id = id.to_owned();
    Ok(store
        .call(move |connection, _| {
            let value: Option<String> = connection
                .query_row("SELECT stored FROM harness_chats WHERE id=?1", [id], |r| {
                    r.get(0)
                })
                .optional()?;
            value
                .map(|v| serde_json::from_str(&v).map_err(Into::into))
                .transpose()
        })
        .await?)
}
async fn load_turns(store: &StateStore, id: &str) -> Result<Vec<StoredTurn>> {
    load_executions(store, id, false).await
}
async fn load_takeovers(store: &StateStore, id: &str) -> Result<Vec<StoredTurn>> {
    load_executions(store, id, true).await
}
async fn load_executions(
    store: &StateStore,
    id: &str,
    interactive: bool,
) -> Result<Vec<StoredTurn>> {
    let id = id.to_owned();
    Ok(store
        .call(move |connection, _| {
            let query = if interactive {
                "SELECT stored FROM harness_takeovers WHERE chat_id=?1 ORDER BY ordinal"
            } else {
                "SELECT stored FROM harness_turns WHERE chat_id=?1 ORDER BY ordinal"
            };
            let mut stmt = connection.prepare(query)?;
            let values = stmt
                .query_map([id], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            values
                .into_iter()
                .map(|v| {
                    let execution: StoredTurn = serde_json::from_str(&v)?;
                    if execution.interactive != interactive {
                        return Err(crate::state::StateError::InvalidInput(
                            "stored harness execution mode mismatch".into(),
                        ));
                    }
                    Ok(execution)
                })
                .collect()
        })
        .await?)
}
async fn open_executions(store: &StateStore, id: &str) -> Result<Vec<StoredTurn>> {
    let id = id.to_owned();
    Ok(store
        .call(move |connection, _| {
            let mut stmt = connection.prepare(
                "SELECT stored,0,ordinal FROM harness_turns
                 WHERE chat_id=?1 AND json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled')
                 UNION ALL SELECT stored,1,ordinal FROM harness_takeovers
                 WHERE chat_id=?1 AND json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled')
                 ORDER BY 2,3",
            )?;
            let values = stmt
                .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            values
                .into_iter()
                .map(|(v, interactive)| {
                    let execution: StoredTurn = serde_json::from_str(&v)?;
                    if execution.interactive != interactive {
                        return Err(crate::state::StateError::InvalidInput(
                            "stored harness execution mode mismatch".into(),
                        ));
                    }
                    Ok(execution)
                })
                .collect()
        })
        .await?)
}
async fn save_changed(
    store: &StateStore,
    chat_id: &str,
    turn: &mut StoredTurn,
    saved: &str,
) -> Result<()> {
    if serde_json::to_string(&*turn)? == saved {
        return Ok(());
    }
    turn.record.updated_at_ms = now_ms();
    save_turn(store, chat_id, turn).await
}
async fn save_turn(store: &StateStore, chat_id: &str, turn: &StoredTurn) -> Result<()> {
    let chat_id = chat_id.to_owned();
    let id = turn.record.id.clone();
    let value = serde_json::to_string(turn)?;
    let interactive = turn.interactive;
    Ok(store
        .call(move |connection, _| {
            let statement = if interactive {
                "UPDATE harness_takeovers SET stored=?3 WHERE chat_id=?1 AND id=?2"
            } else {
                "UPDATE harness_turns SET stored=?3 WHERE chat_id=?1 AND id=?2"
            };
            connection.execute(statement, params![chat_id, id, value])?;
            Ok(())
        })
        .await?)
}
async fn chat_permissions(
    store: &StateStore,
    chat_id: &str,
    exclude_request: Option<&str>,
) -> Result<super::ChatPermissions> {
    let exclude_request = exclude_request.map(str::to_owned);
    let id = chat_id.to_owned();
    let (mode, allowed): (Option<String>, Vec<String>) = store
        .call(move |db, _| {
            let mode = db
                .query_row(
                    "SELECT mode FROM chat_permission_modes_v1 WHERE chat_id=?1",
                    [&id],
                    |row| row.get(0),
                )
                .optional()?;
            let mut statement =
                db.prepare("SELECT operation FROM chat_allowed_operations_v1 WHERE chat_id=?1 AND granted_by IS NOT ?2")?;
            let allowed = statement
                .query_map(params![id,exclude_request], |row| row.get(0))?
                .collect::<std::result::Result<_, _>>()?;
            Ok((mode, allowed))
        })
        .await?;
    Ok(super::ChatPermissions {
        mode: match mode {
            Some(mode) => serde_json::from_value(serde_json::Value::String(mode))?,
            None => ApprovalMode::default(),
        },
        allowed_in_chat: allowed.into_iter().collect(),
    })
}

async fn record(store: &StateStore, chat: StoredChat) -> Result<ChatRecord> {
    let permissions = chat_permissions(store, &chat.spec.id, None).await?;
    let executions = load_turns(store, &chat.spec.id).await?;
    let live_steering = if chat.spec.options.pi_rpc {
        executions
            .last()
            .map(|turn| super::steering::snapshot(&turn.directory, &turn.record))
            .transpose()?
    } else {
        None
    };
    let usage = executions.iter().rev().find_map(|turn| turn.usage.clone());
    let activity = executions
        .iter()
        .rev()
        .find_map(|turn| turn.activity.clone());
    let compaction = executions
        .iter()
        .rev()
        .find_map(|turn| turn.compaction.clone());
    let turns = executions.into_iter().map(|turn| turn.record).collect();
    let takeovers = load_takeovers(store, &chat.spec.id)
        .await?
        .iter()
        .map(takeover_record)
        .collect::<Result<Vec<_>>>()?;
    let message_queue = load_pending(store, &chat.spec.id)
        .await?
        .into_iter()
        .map(|item| item.record)
        .collect();
    Ok(ChatRecord {
        id: chat.spec.id,
        name: chat.name,
        title: chat.spec.title,
        kind: chat.spec.kind,
        cwd: chat.spec.cwd,
        model: chat.spec.model,
        sandbox: chat.spec.options.sandbox.mode,
        permissions,
        usage,
        activity,
        compaction,
        turns,
        takeovers,
        message_queue,
        live_steering,
        created_at_ms: chat.created_at_ms,
        updated_at_ms: chat.updated_at_ms,
    })
}

fn takeover_record(execution: &StoredTurn) -> Result<TakeoverRecord> {
    let record = &execution.record;
    Ok(TakeoverRecord {
        operation_id: record.id.clone(),
        session_id: record.session_id.clone(),
        provider_session_id: record.provider_session_id.clone().ok_or_else(|| {
            HarnessError::Conflict("interactive takeover has no saved provider identity".into())
        })?,
        state: record.state,
        exit_code: record.exit_code,
        error: record.error.clone(),
        created_at_ms: record.created_at_ms,
        updated_at_ms: record.updated_at_ms,
    })
}
