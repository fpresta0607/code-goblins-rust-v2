use super::{
    CardError, MAX_CARDS,
    key::KeyRequests,
    results::{due, mark_delivered},
    rule::PASSED_VARIABLES,
    run::{
        COLUMNS, MAX_NOTE_BYTES, Press, Row, RunCard, RunEnd, RunLimits, RunRequests, RunState,
        SHOWN_AFTER_IT_ENDS_MS, load, read_row, recheck, record_end,
    },
    text::{KEPT_LINES, Tail, cleaned, last_lines, plain_line},
};
use crate::{
    harness::{ChatService, HarnessError},
    projects::ProjectService,
    resources::ResourceRequest,
    session::{SessionError, SessionService, SessionStartRequest},
    state::{Result as StateResult, StateError, StateStore},
};
use rusqlite::{Connection, params};
use std::{
    collections::BTreeMap,
    path::Path,
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader},
    process::Child,
    task::JoinHandle,
};
use uuid::Uuid;

const MAX_CHUNK: u64 = 4096;
const PRESSED_BY: &str = "owner";
const MAX_CLIENT_BYTES: usize = 64;
const DRAIN_GRACE: Duration = Duration::from_secs(2);
const KEEP_ONLY: &str = r#"_goblins_kept=" $1 "
for _goblins_name in $(compgen -e); do
  [[ $_goblins_kept == *" $_goblins_name "* ]] || unset "$_goblins_name" 2>/dev/null
done
_goblins_argv0=$2
shift 2
exec -a "$_goblins_argv0" "$@""#;

type Live = Arc<Mutex<BTreeMap<String, Tail>>>;

enum Claim {
    Start(Box<Row>),
    Shown,
    Refused(String),
}

enum Stop {
    Output,
    Lost,
}

pub struct OwnerCards {
    requests: RunRequests,
    keys: KeyRequests,
    sessions: Arc<SessionService>,
    limits: RunLimits,
    live: Live,
    watches: tokio::sync::Mutex<BTreeMap<String, JoinHandle<()>>>,
    pressing: Arc<tokio::sync::Mutex<()>>,
}

/// Leads a command's process group and ends the whole group when the engine is
/// gone, which closes the pipe it reads.
fn group_holder() -> std::io::Result<Child> {
    crate::agents::async_agent_process("/bin/sh")
        .args(["-c", "read -r _; kill -s KILL 0"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
}

fn spawn(row: &Row, environment: &BTreeMap<String, String>) -> std::io::Result<(Child, Child)> {
    let holder = group_holder()?;
    let group = holder.id().and_then(|pid| i32::try_from(pid).ok());
    let group = group.ok_or_else(|| std::io::Error::other("the process group has no id"))?;
    let child = crate::agents::async_agent_process(&row.request.program)
        .env_clear()
        .envs(environment)
        .arg0(program_name(&row.request.program))
        .args(&row.request.argv[1..])
        .current_dir(&row.request.folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(group)
        .kill_on_drop(true)
        .spawn()?;
    Ok((child, holder))
}

fn program_name(program: &Path) -> String {
    program
        .file_name()
        .unwrap_or(program.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_client(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_CLIENT_BYTES
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

fn set_running(db: &Connection, id: &str, now: i64) -> StateResult<()> {
    db.execute(
        "UPDATE owner_run_requests_v1 SET state='running',updated_at_ms=?2 WHERE id=?1 AND state='starting'",
        params![id, now],
    )?;
    Ok(())
}

fn refusal(error: StateError) -> StateResult<String> {
    match error {
        StateError::InvalidInput(reason) => Ok(cleaned(&reason).unwrap_or_default()),
        other => Err(other),
    }
}

impl OwnerCards {
    pub async fn open(
        store: StateStore,
        projects: Arc<ProjectService>,
        sessions: Arc<SessionService>,
        limits: RunLimits,
    ) -> Result<Arc<Self>, CardError> {
        // A card still starting never started, and a terminal run is recorded
        // as a session before it is launched.
        store
            .call(|db, clock| {
                let stranded: Vec<(String, bool)> = db
                    .prepare(
                        "SELECT id,state='starting' OR session_id IS NOT NULL FROM owner_run_requests_v1
                         WHERE state='starting'
                            OR (state='running' AND (session_id IS NULL OR session_id NOT IN (SELECT id FROM sessions)))",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                for (id, is_never_started) in stranded {
                    let end = if is_never_started {
                        RunEnd::NotStarted {
                            reason: "the engine stopped before the command started".into(),
                        }
                    } else {
                        RunEnd::Uncertain {
                            reason: "the engine stopped while the command ran".into(),
                        }
                    };
                    record_end(db, &id, &end, &[], clock.now_ms())?;
                }
                Ok(())
            })
            .await?;
        Ok(Arc::new(Self {
            keys: KeyRequests::new(store.clone(), projects.clone(), &sessions.state_dir),
            requests: RunRequests::new(store, projects, &sessions.state_dir),
            sessions,
            limits,
            live: Arc::new(Mutex::new(BTreeMap::new())),
            watches: tokio::sync::Mutex::new(BTreeMap::new()),
            pressing: Arc::default(),
        }))
    }

    pub fn requests(&self) -> &RunRequests {
        &self.requests
    }

    pub fn keys(&self) -> &KeyRequests {
        &self.keys
    }

    fn store(&self) -> &StateStore {
        self.requests.store()
    }

    fn live_lines(&self, id: &str) -> Option<Vec<String>> {
        self.live
            .lock()
            .ok()
            .and_then(|live| live.get(id).map(Tail::lines))
    }

    fn shown(&self, row: Row) -> RunCard {
        let live = self.live_lines(&row.id);
        row.card(self.limits, live)
    }

    pub async fn list(&self) -> Result<Vec<RunCard>, CardError> {
        let rows = self
            .store()
            .call(|db, clock| {
                let mut statement = db.prepare(&format!(
                    "SELECT {COLUMNS} FROM owner_run_requests_v1
                     WHERE state<>'closed'
                       AND (state NOT IN ('ended','declined') OR updated_at_ms>?1
                            OR (state='ended' AND NOT (json_extract(run_end,'$.how')='exited'
                                                       AND json_extract(run_end,'$.code')=0)))
                     ORDER BY state NOT IN ('waiting','starting','running'),
                       CASE WHEN state IN ('waiting','starting','running') THEN created_at_ms ELSE -updated_at_ms END,id
                     LIMIT ?2"
                ))?;
                let mut rows = statement.query(params![
                    clock.now_ms() - SHOWN_AFTER_IT_ENDS_MS,
                    MAX_CARDS as i64
                ])?;
                let mut listed = Vec::new();
                while let Some(row) = rows.next()? {
                    listed.push(read_row(row)?);
                }
                Ok(listed)
            })
            .await?;
        Ok(rows.into_iter().map(|row| self.shown(row)).collect())
    }

    pub async fn card(&self, id: &str) -> Result<RunCard, CardError> {
        let key = id.to_owned();
        let row = self
            .store()
            .call(move |db, _| load(db, &key))
            .await?
            .ok_or_else(|| CardError::NotFound(id.into()))?;
        Ok(self.shown(row))
    }

    pub async fn press(
        self: &Arc<Self>,
        id: &str,
        digest: &str,
        client: &str,
        sends_output: bool,
    ) -> Result<RunCard, CardError> {
        if !is_digest(digest) || !is_client(client) {
            return Err(CardError::Invalid(
                "a press carries the request's digest and the client's id".into(),
            ));
        }
        let pressing = self.pressing.clone().lock_owned().await;
        let cards = self.clone();
        let (id, digest, client) = (id.to_owned(), digest.to_owned(), client.to_owned());
        tokio::spawn(async move {
            let _pressing = pressing;
            cards
                .claim_and_start(&id, digest, client, sends_output)
                .await
        })
        .await
        .map_err(|error| CardError::Other(error.into()))?
    }

    async fn claim_and_start(
        &self,
        id: &str,
        presented: String,
        press_client: String,
        sends_output: bool,
    ) -> Result<RunCard, CardError> {
        let key = id.to_owned();
        let session_id = format!("run-{}", Uuid::new_v4().simple());
        let claim = self
            .store()
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let Some(mut row) = load(&tx, &key)? else {
                    return Ok(None);
                };
                if row.digest != presented {
                    return Ok(Some(Claim::Refused(
                        "the request pressed is not the request shown".into(),
                    )));
                }
                let claim = match row.state {
                    RunState::Waiting => {
                        let now = clock.now_ms();
                        let press = Press {
                            by: PRESSED_BY.into(),
                            client: press_client,
                            at_ms: now,
                            sends_output: sends_output && !row.request.needs_typing,
                        };
                        let session = row.request.needs_typing.then_some(session_id);
                        tx.execute(
                            "UPDATE owner_run_requests_v1 SET state='starting',press=?2,session_id=?3,updated_at_ms=?4 WHERE id=?1 AND state='waiting'",
                            params![key, serde_json::to_string(&press)?, session, now],
                        )?;
                        row.state = RunState::Starting;
                        row.press = Some(press);
                        row.session_id = session;
                        Claim::Start(Box::new(row))
                    }
                    RunState::Declined | RunState::Closed => {
                        Claim::Refused("this request was declined or put away".into())
                    }
                    _ => Claim::Shown,
                };
                tx.commit()?;
                Ok(Some(claim))
            })
            .await?
            .ok_or_else(|| CardError::NotFound(id.into()))?;
        match claim {
            Claim::Refused(message) => return Err(CardError::Conflict(message)),
            Claim::Start(row) => self.start(*row).await?,
            Claim::Shown => {}
        }
        self.card(id).await
    }

    /// Asks the rule again at the press, then once more in the step that
    /// starts the command.
    async fn start(&self, row: Row) -> Result<(), CardError> {
        let state_dir = self.requests.state_dir().to_owned();
        let pressed = row.clone();
        let refused = self
            .store()
            .call(move |db, _| match recheck(db, &state_dir, &pressed) {
                Ok(_) => Ok(None),
                Err(error) => refusal(error).map(Some),
            })
            .await?;
        if let Some(reason) = refused {
            return self
                .end(&row.id, RunEnd::NotStarted { reason }, Vec::new())
                .await;
        }
        match row.session_id.clone() {
            Some(session_id) => self.start_in_terminal(row, session_id).await,
            None => self.start_quietly(row).await,
        }
    }

    async fn end(&self, id: &str, end: RunEnd, lines: Vec<String>) -> Result<(), CardError> {
        let key = id.to_owned();
        self.store()
            .call(move |db, clock| record_end(db, &key, &end, &lines, clock.now_ms()))
            .await?;
        Ok(())
    }

    async fn start_in_terminal(&self, row: Row, session_id: String) -> Result<(), CardError> {
        let program = row.request.program.to_string_lossy().into_owned();
        let kept: Vec<&str> = PASSED_VARIABLES
            .into_iter()
            .chain(["PATH", "XDG_RUNTIME_DIR"])
            .collect();
        let mut argv: Vec<String> = [
            "/bin/bash",
            "-p",
            "-c",
            KEEP_ONLY,
            "goblins-run",
            &kept.join(" "),
            &program_name(&row.request.program),
            &program,
        ]
        .map(str::to_owned)
        .to_vec();
        argv.extend_from_slice(&row.request.argv[1..]);
        let request = SessionStartRequest {
            id: session_id,
            cwd: row.request.folder.clone(),
            argv,
            resources: ResourceRequest {
                memory_bytes: 256 * 1024 * 1024,
                cpu_slots: 1,
                disk_bytes: 0,
                ..ResourceRequest::default()
            },
            priority: 0,
        };
        let (store, state_dir) = (self.store().clone(), self.requests.state_dir().to_owned());
        let id = row.id.clone();
        let prepare = async move {
            store
                .call(move |db, clock| {
                    let accepted = recheck(db, &state_dir, &row)?;
                    set_running(db, &row.id, clock.now_ms())?;
                    Ok(accepted.environment)
                })
                .await
                .map_err(|error| match error {
                    StateError::InvalidInput(reason) => reason,
                    other => other.to_string(),
                })
        };
        match self.sessions.start_now(request, prepare).await {
            Ok(_) => Ok(()),
            Err(error) => {
                let reason = match error {
                    SessionError::Invalid(reason) | SessionError::Conflict(reason) => reason,
                    other => other.to_string(),
                };
                let reason = cleaned(&reason).unwrap_or_default();
                self.end(&id, RunEnd::NotStarted { reason }, Vec::new())
                    .await
            }
        }
    }

    async fn start_quietly(&self, row: Row) -> Result<(), CardError> {
        let state_dir = self.requests.state_dir().to_owned();
        let runtime = tokio::runtime::Handle::current();
        let id = row.id.clone();
        // The record's own thread asks the rule and starts the process, so no
        // change to who writes what falls between the two.
        let started = self
            .store()
            .call(move |db, clock| {
                let accepted = match recheck(db, &state_dir, &row) {
                    Ok(accepted) => accepted,
                    Err(error) => return refusal(error).map(Err),
                };
                set_running(db, &row.id, clock.now_ms())?;
                let _runtime = runtime.enter();
                Ok(spawn(&row, &accepted.environment)
                    .map_err(|error| cleaned(&error.to_string()).unwrap_or_default()))
            })
            .await?;
        let (child, holder) = match started {
            Ok(started) => started,
            Err(reason) => {
                return self
                    .end(&id, RunEnd::NotStarted { reason }, Vec::new())
                    .await;
            }
        };
        if let Ok(mut live) = self.live.lock() {
            live.insert(id.clone(), Tail::default());
        }
        let watch = tokio::spawn(watch(
            child,
            holder,
            id.clone(),
            self.limits,
            self.live.clone(),
            self.store().clone(),
        ));
        let mut watches = self.watches.lock().await;
        watches.retain(|_, running| !running.is_finished());
        watches.insert(id, watch);
        Ok(())
    }

    pub async fn finished(&self, id: &str) {
        let watch = self.watches.lock().await.remove(id);
        if let Some(watch) = watch {
            let _ = watch.await;
        }
    }

    pub async fn decline(&self, id: &str, digest: &str, note: &str) -> Result<RunCard, CardError> {
        if !is_digest(digest) {
            return Err(CardError::Invalid(
                "a decline carries the request's digest".into(),
            ));
        }
        let note = note.trim().to_owned();
        if !note.is_empty() {
            plain_line("the note", &note, MAX_NOTE_BYTES)?;
        }
        let (key, presented) = (id.to_owned(), digest.to_owned());
        // With no press under way, a card still starting never started.
        let _pressing = self.pressing.lock().await;
        let refusal = self
            .store()
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let Some(row) = load(&tx, &key)? else {
                    return Ok(None);
                };
                let note = (!note.is_empty()).then_some(note);
                let has_not_run = matches!(row.state, RunState::Waiting | RunState::Starting)
                    || matches!(row.end, Some(RunEnd::NotStarted { .. }));
                let refusal = if row.digest != presented {
                    Some("the request declined is not the request shown")
                } else if row.state == RunState::Declined && row.note == note {
                    None
                } else if !has_not_run || row.state == RunState::Closed {
                    Some("only a request that has not run can be declined")
                } else {
                    let now = clock.now_ms();
                    tx.execute(
                        "UPDATE owner_run_requests_v1 SET state='declined',run_end=NULL,note=?2,updated_at_ms=?3 WHERE id=?1",
                        params![key, note, now],
                    )?;
                    tx.execute(
                        "INSERT OR IGNORE INTO owner_run_ends_v1(card_id,at_ms) VALUES(?1,?2)",
                        params![key, now],
                    )?;
                    None
                };
                tx.commit()?;
                Ok(Some(refusal))
            })
            .await?
            .ok_or_else(|| CardError::NotFound(id.into()))?;
        if let Some(message) = refusal {
            return Err(CardError::Conflict(message.into()));
        }
        self.card(id).await
    }

    pub async fn done(&self, id: &str, digest: &str) -> Result<(), CardError> {
        if !is_digest(digest) {
            return Err(CardError::Invalid(
                "putting a card away carries the request's digest".into(),
            ));
        }
        let (key, presented) = (id.to_owned(), digest.to_owned());
        let refusal = self
            .store()
            .call(move |db, clock| {
                let Some(row) = load(db, &key)? else {
                    return Ok(None);
                };
                let refusal = if row.digest != presented {
                    Some("the card put away is not the card shown")
                } else {
                    match row.state {
                        RunState::Ended | RunState::Uncertain | RunState::Declined => {
                            db.execute(
                                "UPDATE owner_run_requests_v1 SET state='closed',updated_at_ms=?2 WHERE id=?1",
                                params![key, clock.now_ms()],
                            )?;
                            None
                        }
                        RunState::Closed => None,
                        _ => Some("a request that waits or runs cannot be put away"),
                    }
                };
                Ok(Some(refusal))
            })
            .await?
            .ok_or_else(|| CardError::NotFound(id.into()))?;
        match refusal {
            Some(message) => Err(CardError::Conflict(message.into())),
            None => Ok(()),
        }
    }

    pub async fn resume(&self, chats: &ChatService) -> Result<(), CardError> {
        let mut failed = None;
        for (card_id, chat_id, message) in self.store().call(|db, _| due(db)).await? {
            match chats.enqueue(&chat_id, message).await {
                Ok(_) | Err(HarnessError::NotFound(_)) => {
                    self.store()
                        .call(move |db, clock| mark_delivered(db, &card_id, clock.now_ms()))
                        .await?;
                }
                Err(error) => {
                    failed.get_or_insert(error);
                }
            }
        }
        match failed {
            Some(error) => Err(anyhow::Error::from(error).into()),
            None => Ok(()),
        }
    }

    pub async fn tick(&self) -> Result<(), CardError> {
        let running: Vec<(String, String)> = self
            .store()
            .call(|db, _| {
                Ok(db
                    .prepare(
                        "SELECT id,session_id FROM owner_run_requests_v1
                         WHERE state='running' AND session_id IS NOT NULL",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await?;
        for (id, session_id) in running {
            let session = match self.sessions.status(&session_id).await {
                Ok(session) => session,
                Err(SessionError::NotFound(_)) => {
                    self.end(
                        &id,
                        RunEnd::Uncertain {
                            reason: "its terminal is no longer recorded".into(),
                        },
                        Vec::new(),
                    )
                    .await?;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let end = match session.launch_state.as_str() {
                "finished" => match session
                    .terminal
                    .as_ref()
                    .and_then(|terminal| terminal["exit_code"].as_i64())
                    .and_then(|code| i32::try_from(code).ok())
                {
                    Some(code) => RunEnd::Exited { code },
                    None => RunEnd::Signalled,
                },
                "cancelled" => RunEnd::NotStarted {
                    reason: "the terminal was stopped before it started".into(),
                },
                "uncertain" => RunEnd::Uncertain {
                    reason: session
                        .last_error
                        .as_deref()
                        .and_then(cleaned)
                        .unwrap_or_else(|| "its terminal start could not be confirmed".into()),
                },
                _ => continue,
            };
            let lines = match self.sessions.read(&session_id, KEPT_LINES).await {
                Ok(read) => last_lines(&read.text),
                Err(_) => Vec::new(),
            };
            self.end(&id, end, lines).await?;
        }
        Ok(())
    }
}

async fn pump(
    reader: Option<impl AsyncRead + Unpin>,
    id: &str,
    live: &Live,
    budget: &AtomicU64,
    limit: u64,
) -> Result<(), Stop> {
    let Some(reader) = reader else {
        return Ok(());
    };
    let mut reader = BufReader::new(reader);
    let mut chunk = Vec::new();
    loop {
        chunk.clear();
        let read = (&mut reader)
            .take(MAX_CHUNK)
            .read_until(b'\n', &mut chunk)
            .await
            .map_err(|_| Stop::Lost)? as u64;
        if read == 0 {
            return Ok(());
        }
        if let Ok(mut live) = live.lock()
            && let Some(tail) = live.get_mut(id)
        {
            tail.push(&String::from_utf8_lossy(&chunk));
        }
        if budget.fetch_add(read, Ordering::Relaxed) + read > limit {
            return Err(Stop::Output);
        }
    }
}

fn end_group(group: Option<i32>) {
    if let Some(group) = group {
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
}

fn group_of(holder: &Child) -> Option<i32> {
    holder.id().and_then(|pid| i32::try_from(pid).ok())
}

async fn stop(child: &mut Child, group: Option<i32>) {
    end_group(group);
    let _ = child.start_kill();
    let _ = child.wait().await;
}

async fn watch(
    mut child: Child,
    mut holder: Child,
    id: String,
    limits: RunLimits,
    live: Live,
    store: StateStore,
) {
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let budget = AtomicU64::new(0);
    let group = group_of(&holder);
    let outcome = tokio::time::timeout(limits.time, async {
        let output = async {
            tokio::try_join!(
                pump(stdout, &id, &live, &budget, limits.output_bytes),
                pump(stderr, &id, &live, &budget, limits.output_bytes)
            )
            .map(|_| ())
        };
        tokio::pin!(output);
        tokio::select! {
            read = &mut output => {
                read?;
                let status = child.wait().await.map_err(|_| Stop::Lost);
                end_group(group);
                status
            }
            status = child.wait() => {
                end_group(group);
                if let Ok(read) = tokio::time::timeout(DRAIN_GRACE, output).await {
                    read?;
                }
                status.map_err(|_| Stop::Lost)
            }
        }
    })
    .await;
    let end = match outcome {
        Ok(Ok(status)) => match status.code() {
            Some(code) => RunEnd::Exited { code },
            None => RunEnd::Signalled,
        },
        Ok(Err(Stop::Output)) => {
            stop(&mut child, group).await;
            RunEnd::OutputLimit {
                bytes: limits.output_bytes,
            }
        }
        Ok(Err(Stop::Lost)) => {
            stop(&mut child, group).await;
            RunEnd::Uncertain {
                reason: "the engine lost the command's output".into(),
            }
        }
        Err(_) => {
            stop(&mut child, group).await;
            RunEnd::TimeLimit {
                seconds: limits.time.as_secs(),
            }
        }
    };
    let _ = holder.wait().await;
    let lines = live
        .lock()
        .ok()
        .and_then(|mut live| live.remove(&id))
        .map(|tail| tail.lines())
        .unwrap_or_default();
    let recorded: StateResult<bool> = store
        .call(move |db, clock| record_end(db, &id, &end, &lines, clock.now_ms()))
        .await;
    if let Err(error) = recorded {
        eprintln!("owner card: {error:#}");
    }
}
