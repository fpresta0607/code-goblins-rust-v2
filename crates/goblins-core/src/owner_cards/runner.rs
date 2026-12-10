use super::{
    CardError, MAX_CARDS,
    key::KeyRequests,
    results::{due, mark_delivered},
    run::{
        COLUMNS, MAX_NOTE_BYTES, Press, Row, RunCard, RunEnd, RunLimits, RunRequests, RunState,
        SHOWN_AFTER_IT_ENDS_MS, load, read_row, record_end,
    },
    text::{KEPT_LINES, Tail, cleaned, last_lines, plain_line},
};
use crate::{
    child_process::BASE_ENVIRONMENT,
    harness::{ChatService, HarnessError},
    projects::ProjectService,
    resources::ResourceRequest,
    session::{SessionError, SessionService, SessionStartRequest},
    state::{Result as StateResult, StateStore},
};
use rusqlite::params;
use std::{
    collections::BTreeMap,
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
/// How long output may still arrive after a command exited and its process
/// group was ended, from a process that left the group.
const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// A terminal inherits Herdr's environment, so a typed command is started
/// through this, which keeps only the variables a quiet one is given. Its
/// arguments are those names, the program's name and then the command.
const KEEP_ONLY: &str = r#"_goblins_kept=" $1 "
for _goblins_name in $(compgen -e); do
  [[ $_goblins_kept == *" $_goblins_name "* ]] || unset "$_goblins_name" 2>/dev/null
done
_goblins_argv0=$2
shift 2
exec -a "$_goblins_argv0" "$@""#;
const TERMINAL_VARIABLES: [&str; 2] = ["TERM", "COLORTERM"];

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

/// A typed run whose start was lost is taken out of the queue, so only a new
/// press can launch it. One that may already have launched stays uncertain.
async fn withdrawn(
    sessions: &SessionService,
    session_id: &str,
    reason: String,
) -> Result<RunEnd, CardError> {
    let is_never_launched = sessions.withdraw(session_id, "owner-card-withdraw").await?;
    Ok(if is_never_launched {
        RunEnd::NotStarted { reason }
    } else {
        RunEnd::Uncertain { reason }
    })
}

impl OwnerCards {
    pub async fn open(
        store: StateStore,
        projects: Arc<ProjectService>,
        sessions: Arc<SessionService>,
        limits: RunLimits,
    ) -> Result<Arc<Self>, CardError> {
        let stranded: Vec<(String, Option<String>)> = store
            .call(|db, _| {
                Ok(db
                    .prepare(
                        "SELECT id,session_id FROM owner_run_requests_v1
                         WHERE state='starting' OR (state='running' AND json_extract(request,'$.needs_typing')=0)",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await?;
        for (id, session_id) in stranded {
            let end = match session_id {
                Some(session_id) => {
                    let reason = "the engine stopped while the terminal was starting";
                    withdrawn(&sessions, &session_id, reason.into()).await?
                }
                None => RunEnd::Uncertain {
                    reason: "the engine stopped while the command ran".into(),
                },
            };
            store
                .call(move |db, clock| record_end(db, &id, &end, &[], clock.now_ms()))
                .await?;
        }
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

    /// `sends_output` is the owner's choice that the asker reads the last
    /// lines. A terminal's screen never goes back, so it is ignored there.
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
        // A press is a task of its own, so a caller whose connection drops
        // cannot leave a claimed request that nothing starts.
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

    async fn start(&self, row: Row) -> Result<(), CardError> {
        let environment = match self.checked(&row).await {
            Ok(environment) => environment,
            Err(error) => {
                let reason = match error {
                    CardError::Invalid(reason) => reason,
                    other => other.to_string(),
                };
                let reason = cleaned(&reason).unwrap_or_default();
                return self
                    .end(&row.id, RunEnd::NotStarted { reason }, Vec::new())
                    .await;
            }
        };
        match row.session_id.clone() {
            Some(session_id) => self.start_in_terminal(row, session_id, environment).await,
            None => self.start_quietly(row, environment).await,
        }
    }

    /// The press runs what the card showed only while that still holds. The
    /// run's environment, quiet or typed, comes from the same look.
    async fn checked(&self, row: &Row) -> Result<BTreeMap<String, String>, CardError> {
        let reach = self.requests.reach(row.asker.chat_id()).await?;
        let folder = reach.folder(&row.request.folder.to_string_lossy())?;
        if folder != row.request.folder
            || reach.program(&row.request.argv, &folder)? != row.request.program
        {
            return Err(CardError::Invalid(
                "the folder or the program is no longer the one the card shows".into(),
            ));
        }
        let mut environment: BTreeMap<String, String> = BASE_ENVIRONMENT
            .into_iter()
            .filter_map(|name| Some((name.to_owned(), std::env::var(name).ok()?)))
            .collect();
        let search_path = std::env::join_paths(reach.search_path()).map_err(anyhow::Error::from)?;
        environment.insert("PATH".into(), search_path.to_string_lossy().into_owned());
        Ok(environment)
    }

    async fn set_running(&self, id: &str) -> Result<(), CardError> {
        let key = id.to_owned();
        self.store()
            .call(move |db, clock| {
                db.execute(
                    "UPDATE owner_run_requests_v1 SET state='running',updated_at_ms=?2 WHERE id=?1 AND state='starting'",
                    params![key, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    async fn end(&self, id: &str, end: RunEnd, lines: Vec<String>) -> Result<(), CardError> {
        let key = id.to_owned();
        self.store()
            .call(move |db, clock| record_end(db, &key, &end, &lines, clock.now_ms()))
            .await?;
        Ok(())
    }

    async fn start_in_terminal(
        &self,
        row: Row,
        session_id: String,
        environment: BTreeMap<String, String>,
    ) -> Result<(), CardError> {
        let kept: Vec<&str> = environment
            .keys()
            .map(String::as_str)
            .chain(TERMINAL_VARIABLES)
            .collect();
        let mut argv: Vec<String> = [
            "/bin/bash",
            "-p",
            "-c",
            KEEP_ONLY,
            "goblins-run",
            &kept.join(" "),
            &row.request.argv[0],
        ]
        .map(str::to_owned)
        .to_vec();
        argv.push(row.request.program.to_string_lossy().into_owned());
        argv.extend_from_slice(&row.request.argv[1..]);
        let request = SessionStartRequest {
            id: session_id.clone(),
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
        match self
            .sessions
            .start_with_environment(request, environment)
            .await
        {
            Ok(_) => self.set_running(&row.id).await,
            Err(error @ (SessionError::Invalid(_) | SessionError::Conflict(_))) => {
                let reason = cleaned(&error.to_string()).unwrap_or_default();
                self.end(&row.id, RunEnd::NotStarted { reason }, Vec::new())
                    .await
            }
            Err(error) => {
                let reason = cleaned(&error.to_string()).unwrap_or_default();
                let end = withdrawn(&self.sessions, &session_id, reason).await?;
                self.end(&row.id, end, Vec::new()).await
            }
        }
    }

    async fn start_quietly(
        &self,
        row: Row,
        environment: BTreeMap<String, String>,
    ) -> Result<(), CardError> {
        let mut command = tokio::process::Command::new(&row.request.program);
        command
            .env_clear()
            .envs(&environment)
            .arg0(&row.request.argv[0])
            .args(&row.request.argv[1..])
            .current_dir(&row.request.folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        let child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                let reason = cleaned(&error.to_string()).unwrap_or_default();
                return self
                    .end(&row.id, RunEnd::NotStarted { reason }, Vec::new())
                    .await;
            }
        };
        if let Ok(mut live) = self.live.lock() {
            live.insert(row.id.clone(), Tail::default());
        }
        self.set_running(&row.id).await?;
        let watch = tokio::spawn(watch(
            child,
            row.id.clone(),
            self.limits,
            self.live.clone(),
            self.store().clone(),
        ));
        let mut watches = self.watches.lock().await;
        watches.retain(|_, running| !running.is_finished());
        watches.insert(row.id, watch);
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
        let refusal = self
            .store()
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let Some(row) = load(&tx, &key)? else {
                    return Ok(None);
                };
                let note = (!note.is_empty()).then_some(note);
                let refusal = if row.digest != presented {
                    Some("the request declined is not the request shown")
                } else if row.state == RunState::Declined && row.note == note {
                    None
                } else if row.state != RunState::Waiting {
                    Some("only a request that waits can be declined")
                } else {
                    let now = clock.now_ms();
                    tx.execute(
                        "UPDATE owner_run_requests_v1 SET state='declined',note=?2,updated_at_ms=?3 WHERE id=?1",
                        params![key, note, now],
                    )?;
                    tx.execute(
                        "INSERT INTO owner_run_ends_v1(card_id,at_ms) VALUES(?1,?2)",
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

    /// Tells each goblin outside a task how its requests ended, in its own
    /// conversation, which takes the message at its next safe point.
    pub async fn resume(&self, chats: &ChatService) -> Result<(), CardError> {
        let mut failed = None;
        for (card_id, chat_id, message) in self.store().call(|db, _| due(db)).await? {
            match chats.enqueue(&chat_id, message).await {
                // A conversation that is gone has nothing left to resume.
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

/// The command runs in a process group of its own, which ends with it.
fn end_group(group: Option<i32>) {
    if let Some(group) = group {
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
}

fn group_of(child: &Child) -> Option<i32> {
    child.id().and_then(|pid| i32::try_from(pid).ok())
}

async fn stop(child: &mut Child) {
    end_group(group_of(child));
    let _ = child.start_kill();
    let _ = child.wait().await;
}

async fn watch(mut child: Child, id: String, limits: RunLimits, live: Live, store: StateStore) {
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let budget = AtomicU64::new(0);
    let group = group_of(&child);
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
                // What it left behind holds the output open until it is ended.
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
            stop(&mut child).await;
            RunEnd::OutputLimit {
                bytes: limits.output_bytes,
            }
        }
        Ok(Err(Stop::Lost)) => {
            stop(&mut child).await;
            RunEnd::Uncertain {
                reason: "the engine lost the command's output".into(),
            }
        }
        Err(_) => {
            stop(&mut child).await;
            RunEnd::TimeLimit {
                seconds: limits.time.as_secs(),
            }
        }
    };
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
