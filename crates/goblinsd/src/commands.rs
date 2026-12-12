//! CLI clients of the same authenticated API used by Home. These commands do
//! not open a second controller, edit its database, or launch provider agents.

use crate::{call, call_within, operation, safe_id, show};
use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;
use goblins_core::{
    gates::{CommitRequest, MergeRequest, RunGate, ShipRequest},
    integrations::{CatalogDocument, RouteRequest},
    project_folders::Machine,
    projects::WriteContext,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Subcommand)]
pub enum ProjectCommand {
    /// Register an existing local directory without copying or moving it.
    Add {
        #[arg(long)]
        id: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        cwd: PathBuf,
    },
    List,
    /// List bounded, nonignored project paths.
    Files {
        id: String,
        #[arg(long, default_value = "")]
        prefix: String,
    },
    /// Read one project-relative text file through the project boundary.
    File {
        id: String,
        path: String,
    },
    Changes {
        id: String,
    },
    Context {
        id: String,
        #[command(subcommand)]
        command: Option<ContextCommand>,
    },
    /// Owner-controlled retrieval of committed source text.
    Index {
        id: String,
        #[command(subcommand)]
        command: IndexCommand,
    },
    Worktree {
        id: String,
        #[command(subcommand)]
        command: WorktreeCommand,
    },
}

#[derive(Subcommand)]
pub enum ContextCommand {
    /// Write a WriteContext JSON file, preserving its body exactly.
    Put {
        #[arg(long)]
        file: PathBuf,
    },
    Search {
        query: String,
    },
}

#[derive(Subcommand)]
pub enum IndexCommand {
    /// Rebuild the local index for the current committed HEAD.
    Refresh,
    /// Search a fresh committed snapshot in this project only.
    Search { query: String },
    /// Remove the project's index from active storage.
    Clear,
}

#[derive(Subcommand)]
pub enum WorktreeCommand {
    List,
    Create {
        #[arg(long)]
        id: String,
        #[arg(long, default_value = "HEAD")]
        base: String,
    },
    /// Explicitly remove a managed worktree after its processes are stopped.
    Remove {
        worktree: String,
    },
}

#[derive(Subcommand)]
pub enum QuestionCommand {
    List,
    Ask {
        #[arg(long)]
        file: PathBuf,
    },
    Answer {
        project: String,
        id: String,
        #[arg(long)]
        file: PathBuf,
    },
}

pub async fn question(state: &Path, command: QuestionCommand) -> Result<()> {
    use goblins_core::questions::{Answer, Question};
    let value = match command {
        QuestionCommand::List => call(state, "GET", "/v2/questions", None).await?,
        QuestionCommand::Ask { file } => {
            call(
                state,
                "POST",
                "/v2/questions",
                Some(typed_json::<Question>(&file)?),
            )
            .await?
        }
        QuestionCommand::Answer { project, id, file } => {
            call(
                state,
                "POST",
                &format!(
                    "/v2/projects/{}/questions/{}/answer",
                    safe_id(&project)?,
                    safe_id(&id)?
                ),
                Some(typed_json::<Answer>(&file)?),
            )
            .await?
        }
    };
    show(value)
}

#[derive(Subcommand)]
pub enum AwayCommand {
    #[command(about = "Show whether Away is on, off, turning off or cannot be read")]
    Status,
    #[command(about = "Turn Away on from this terminal")]
    On,
    #[command(
        about = "Turn Away off from this terminal once its return report is saved; this also resets a switch that cannot be read"
    )]
    Off,
    #[command(about = "Show the latest saved return report, or the one for a stretch")]
    Report {
        #[arg(long)]
        stretch: Option<String>,
    },
    #[command(about = "Ask the CEO, once, to reconsider a decision it made while Away was on")]
    Change {
        decision: i64,
        #[arg(long)]
        text: String,
    },
}

pub async fn away(state: &Path, command: AwayCommand) -> Result<()> {
    let value = match command {
        AwayCommand::Status => call(state, "GET", "/v2/away", None).await?,
        AwayCommand::On => call(state, "POST", "/v2/away/on", None).await?,
        AwayCommand::Off => call(state, "POST", "/v2/away/off", None).await?,
        AwayCommand::Report { stretch: None } => {
            call(state, "GET", "/v2/away/report", None).await?
        }
        AwayCommand::Report {
            stretch: Some(stretch),
        } => {
            call(
                state,
                "GET",
                &format!("/v2/away/report?stretch_id={}", safe_id(&stretch)?),
                None,
            )
            .await?
        }
        AwayCommand::Change { decision, text } => {
            call(
                state,
                "POST",
                &format!("/v2/away/decisions/{decision}/change"),
                Some(json!({"text":text})),
            )
            .await?
        }
    };
    show(value)
}

#[derive(Subcommand)]
pub enum CatalogCommand {
    /// Export the editable catalog and its revision. A file is never overwritten.
    Export {
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Replace the catalog using an exported snapshot or a CatalogDocument.
    Import {
        #[arg(long)]
        file: PathBuf,
        /// Required for a plain CatalogDocument; snapshots carry their revision.
        #[arg(long)]
        expected_revision: Option<u64>,
    },
    /// Explain eligible and blocked harness profiles for a RouteRequest JSON.
    Route {
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
pub enum AgentCommand {
    /// List installed agents with their state and the agents the registry offers.
    List,
    /// Show the models, modes and effort levels an installed agent reported.
    Models { id: String },
    /// Install the version the ACP registry offers into its own folder.
    /// Reuse operation-id after an uncertain response.
    Install {
        id: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    /// Sign the agent in with a method it advertises. Without --method the
    /// only one is used, or the choices are listed.
    SignIn {
        id: String,
        #[arg(long)]
        method: Option<String>,
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        operation_id: Option<String>,
    },
    #[command(hide = true)]
    ForwardSignIn {
        engine: std::net::SocketAddr,
        attempt: uuid::Uuid,
    },
    /// Install the version the registry now offers beside the running one and
    /// probe it. It takes over once it passes and no turn is active.
    Update {
        id: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    /// Ask the installed agent what it is: initialize and a session setup, no prompt.
    Probe { id: String },
    /// Show one agent's state and every version installed for it.
    Status { id: String },
}

#[derive(Subcommand)]
pub enum ChatCommand {
    /// Create a routed native chat from a CreateChat JSON file.
    Create {
        #[arg(long)]
        file: PathBuf,
    },
    List,
    Status {
        id: String,
    },
    /// Submit one durable turn. Reuse turn-id after an uncertain HTTP response.
    Send {
        id: String,
        #[arg(long)]
        turn_id: String,
        #[arg(long, required_unless_present = "file", conflicts_with = "file")]
        text: Option<String>,
        /// UTF-8 prompt file, or - for stdin. No whitespace is trimmed.
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Read ordered structured events; --follow prints one JSON record per line.
    Events {
        id: String,
        turn: String,
        #[arg(long, default_value_t = 0)]
        after_seq: u64,
        #[arg(long, default_value_t = 200)]
        limit: usize,
        #[arg(long)]
        follow: bool,
    },
    Cancel {
        id: String,
        turn: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    /// Resume the confirmed native conversation in an interactive Herdr terminal.
    Takeover {
        id: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    Takeovers {
        id: String,
    },
    /// Cancel an interactive invocation using a durable control operation.
    CancelTakeover {
        id: String,
        takeover: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum TaskCommand {
    /// Submit an autonomous development task using the public task JSON schema.
    Submit {
        #[arg(long)]
        file: PathBuf,
    },
    List,
    Status {
        id: String,
    },
    Cancel {
        id: String,
    },
    /// Resume NeedsAttention with explicit instructions or an unchanged budget.
    Resume {
        id: String,
        /// ResumeTask JSON; omitted input keeps the existing repair budget.
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Explicitly remove a finished task's retained managed worktree.
    Cleanup {
        id: String,
        #[arg(long, value_name = "WORKTREE_ID")]
        discard_ignored: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum GateCommand {
    /// Run an exact repo-defined command and record its worktree fingerprint.
    Run {
        project: String,
        #[arg(long)]
        file: PathBuf,
    },
    List {
        project: String,
    },
    Status {
        project: String,
        gate: String,
    },
    Cancel {
        project: String,
        gate: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum ShipCommand {
    /// Commit the exact expected worktree content to an explicit task branch.
    Commit {
        project: String,
        #[arg(long)]
        file: PathBuf,
    },
    CommitStatus {
        project: String,
        operation: String,
    },
    /// Explicitly push verified work and create a pull request from JSON input.
    Create {
        project: String,
        #[arg(long)]
        file: PathBuf,
    },
    Status {
        project: String,
        operation: String,
    },
    /// Explicitly request merge for the exact verified PR head; auto must be false.
    Merge {
        project: String,
        #[arg(long)]
        file: PathBuf,
    },
    MergeStatus {
        project: String,
        operation: String,
    },
}

pub async fn project(state: &Path, command: ProjectCommand) -> Result<()> {
    let value = match command {
        ProjectCommand::Add { id, name, cwd } => {
            safe_id(&id)?;
            let cwd = Machine::running()
                .local_if_windows(&cwd)?
                .canonicalize()
                .context("resolve local project directory")?;
            call(
                state,
                "POST",
                "/v2/projects",
                Some(json!({"id":id,"name":name,"cwd":cwd})),
            )
            .await?
        }
        ProjectCommand::List => call(state, "GET", "/v2/projects", None).await?,
        ProjectCommand::Files { id, prefix } => {
            call(
                state,
                "GET",
                &query(
                    &format!("/v2/projects/{}/files", safe_id(&id)?),
                    &[("prefix", &prefix)],
                ),
                None,
            )
            .await?
        }
        ProjectCommand::File { id, path } => {
            call(
                state,
                "GET",
                &query(
                    &format!("/v2/projects/{}/file", safe_id(&id)?),
                    &[("path", &path)],
                ),
                None,
            )
            .await?
        }
        ProjectCommand::Changes { id } => {
            call(
                state,
                "GET",
                &format!("/v2/projects/{}/changes", safe_id(&id)?),
                None,
            )
            .await?
        }
        ProjectCommand::Context { id, command } => {
            safe_id(&id)?;
            match command {
                None => call(state, "GET", &format!("/v2/projects/{id}/context"), None).await?,
                Some(ContextCommand::Put { file }) => {
                    call(
                        state,
                        "POST",
                        &format!("/v2/projects/{id}/context"),
                        Some(typed_json::<WriteContext>(&file)?),
                    )
                    .await?
                }
                Some(ContextCommand::Search { query: term }) => {
                    call(
                        state,
                        "GET",
                        &query("/v2/context/search", &[("project_id", &id), ("q", &term)]),
                        None,
                    )
                    .await?
                }
            }
        }
        ProjectCommand::Index { id, command } => {
            let path = format!("/v2/projects/{}/repository-index", safe_id(&id)?);
            match command {
                IndexCommand::Refresh => call(state, "POST", &path, None).await?,
                IndexCommand::Search { query: term } => {
                    call(state, "GET", &query(&path, &[("q", &term)]), None).await?
                }
                IndexCommand::Clear => call(state, "POST", &format!("{path}/clear"), None).await?,
            }
        }
        ProjectCommand::Worktree { id, command } => {
            let path = format!("/v2/projects/{}/worktrees", safe_id(&id)?);
            match command {
                WorktreeCommand::List => call(state, "GET", &path, None).await?,
                WorktreeCommand::Create { id, base } => {
                    safe_id(&id)?;
                    call(state, "POST", &path, Some(json!({"id":id,"base":base}))).await?
                }
                WorktreeCommand::Remove { worktree } => {
                    call(
                        state,
                        "POST",
                        &format!("{path}/{}/remove", safe_id(&worktree)?),
                        None,
                    )
                    .await?
                }
            }
        }
    };
    show(value)
}

pub async fn catalog(state: &Path, command: CatalogCommand) -> Result<()> {
    let value = match command {
        CatalogCommand::Export { file } => {
            let value = call(state, "GET", "/v2/catalog", None).await?;
            if let Some(path) = file {
                write_export(&path, &value)?;
                eprintln!("Exported catalog to {}", path.display());
                return Ok(());
            }
            value
        }
        CatalogCommand::Import {
            file,
            expected_revision,
        } => {
            let value = read_json(&file)?;
            let (document, revision) = catalog_import(value, expected_revision)?;
            call(
                state,
                "POST",
                "/v2/catalog",
                Some(json!({"expected_revision":revision,"document":document})),
            )
            .await?
        }
        CatalogCommand::Route { file } => {
            call(
                state,
                "POST",
                "/v2/route",
                Some(typed_json::<RouteRequest>(&file)?),
            )
            .await?
        }
    };
    show(value)
}

/// An install waits for a package or an archive, so it outlasts an ordinary call.
const AGENT_STEP: Duration = Duration::from_secs(15 * 60);

pub async fn agent(state: &Path, command: AgentCommand) -> Result<()> {
    let value = match command {
        AgentCommand::List => call(state, "GET", "/v2/agents", None).await?,
        AgentCommand::Models { id } => {
            let path = format!("/v2/agents/{}/models", safe_id(&id)?);
            call(state, "GET", &path, None).await?
        }
        AgentCommand::Install { id, operation_id } => {
            let path = format!("/v2/agents/{}/install", safe_id(&id)?);
            let body = json!({"operation_id": operation(operation_id)});
            call_within(state, "POST", &path, Some(body), AGENT_STEP).await?
        }
        AgentCommand::SignIn {
            id,
            method,
            account,
            operation_id,
        } => {
            let path = format!("/v2/agents/{}/sign-in", safe_id(&id)?);
            let body = json!({
                "operation_id": operation(operation_id),
                "method_id": method,
                "account_id": account
            });
            call(state, "POST", &path, Some(body)).await?
        }
        AgentCommand::ForwardSignIn { engine, attempt } => {
            return forward_sign_in(state, engine, attempt).await;
        }
        AgentCommand::Update { id, operation_id } => {
            let path = format!("/v2/agents/{}/update", safe_id(&id)?);
            let body = json!({"operation_id": operation(operation_id)});
            call_within(state, "POST", &path, Some(body), AGENT_STEP).await?
        }
        AgentCommand::Probe { id } => {
            let path = format!("/v2/agents/{}/probe", safe_id(&id)?);
            call(state, "POST", &path, None).await?
        }
        AgentCommand::Status { id } => {
            call(state, "GET", &format!("/v2/agents/{}", safe_id(&id)?), None).await?
        }
    };
    show(value)
}

async fn forward_sign_in(
    state: &Path,
    engine: std::net::SocketAddr,
    attempt: uuid::Uuid,
) -> Result<()> {
    let controller = crate::connection(state).await?;
    ensure!(controller.address() == engine, "the engine has changed");
    let mut lease = controller
        .request(
            reqwest::Method::POST,
            "/v2/sign-in-forward",
            Duration::from_secs(120),
        )?
        .json(&attempt)
        .send()
        .await?
        .error_for_status()?;
    let address: std::net::SocketAddr = lease
        .headers()
        .get("x-goblins-callback")
        .context("no sign-in callback")?
        .to_str()?
        .parse()?;
    ensure!(
        address.ip().is_loopback() && address.port() >= 1024 && address.port() != engine.port(),
        "invalid sign-in callback"
    );
    println!("{address}");
    std::io::stdout().flush()?;

    let (finished, result) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = finished.send(relay_callback(address));
    });
    tokio::select! {
        biased;
        ended = lease.chunk() => { ended?; Ok(()) }
        copied = result => Ok(copied??),
    }
}

fn relay_callback(address: std::net::SocketAddr) -> std::io::Result<()> {
    use std::os::fd::AsFd;

    let mut input = std::fs::File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let mut output = std::fs::File::from(std::io::stdout().as_fd().try_clone_to_owned()?);
    let mut first = [0; 8192];
    let count = input.read(&mut first)?;
    if count == 0 {
        return Ok(());
    }
    let mut callback = std::net::TcpStream::connect(address)?;
    callback.write_all(&first[..count])?;
    let mut writer = callback.try_clone()?;
    std::thread::spawn(move || {
        let _ = relay_bytes(&mut input, &mut writer);
        let _ = writer.shutdown(std::net::Shutdown::Write);
    });
    relay_bytes(&mut callback, &mut output)
}

fn relay_bytes(input: &mut impl Read, output: &mut impl Write) -> std::io::Result<()> {
    let mut buffer = [0; 8192];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        output.write_all(&buffer[..count])?;
    }
}

pub async fn chat(state: &Path, command: ChatCommand) -> Result<()> {
    let value = match command {
        ChatCommand::Create { file } => {
            call(
                state,
                "POST",
                "/v2/chats",
                Some(typed_json::<goblinsd::application::CreateChat>(&file)?),
            )
            .await?
        }
        ChatCommand::List => call(state, "GET", "/v2/chats", None).await?,
        ChatCommand::Status { id } => {
            call(state, "GET", &format!("/v2/chats/{}", safe_id(&id)?), None).await?
        }
        ChatCommand::Send {
            id,
            turn_id,
            text,
            file,
        } => {
            safe_id(&turn_id)?;
            let text = prompt_text(text, file)?;
            eprintln!(
                "turn_id={turn_id}; reuse this ID only for the same turn after an uncertain response"
            );
            call(
                state,
                "POST",
                &format!("/v2/chats/{}/turns", safe_id(&id)?),
                Some(json!({"id":turn_id,"text":text})),
            )
            .await?
        }
        ChatCommand::Events {
            id,
            turn,
            after_seq,
            limit,
            follow,
        } => {
            ensure!(
                (1..=1000).contains(&limit),
                "event limit must be between 1 and 1000"
            );
            safe_id(&id)?;
            safe_id(&turn)?;
            if follow {
                return follow_chat(state, &id, &turn, after_seq, limit).await;
            }
            call(
                state,
                "GET",
                &event_path(&id, &turn, after_seq, limit),
                None,
            )
            .await?
        }
        ChatCommand::Cancel {
            id,
            turn,
            operation_id,
        } => {
            call(
                state,
                "POST",
                &format!(
                    "/v2/chats/{}/turns/{}/cancel",
                    safe_id(&id)?,
                    safe_id(&turn)?
                ),
                Some(json!({"operation_id":operation(operation_id)})),
            )
            .await?
        }
        ChatCommand::Takeover { id, operation_id } => {
            call(
                state,
                "POST",
                &format!("/v2/chats/{}/takeover", safe_id(&id)?),
                Some(json!({"operation_id":operation(operation_id)})),
            )
            .await?
        }
        ChatCommand::Takeovers { id } => {
            call(
                state,
                "GET",
                &format!("/v2/chats/{}/takeovers", safe_id(&id)?),
                None,
            )
            .await?
        }
        ChatCommand::CancelTakeover {
            id,
            takeover,
            operation_id,
        } => {
            call(
                state,
                "POST",
                &format!(
                    "/v2/chats/{}/takeovers/{}/cancel",
                    safe_id(&id)?,
                    safe_id(&takeover)?
                ),
                Some(json!({"operation_id":operation(operation_id)})),
            )
            .await?
        }
    };
    show(value)
}

#[derive(Subcommand)]
pub enum PortfolioCommand {
    List,
    Submit {
        #[arg(long)]
        file: PathBuf,
    },
    /// Stop future dispatch; running tasks are not cancelled.
    Stop {
        id: String,
    },
}

pub async fn portfolio(state: &Path, command: PortfolioCommand) -> Result<()> {
    let value = match command {
        PortfolioCommand::List => call(state, "GET", "/v2/portfolio/plans", None).await?,
        PortfolioCommand::Submit { file } => {
            call(
                state,
                "POST",
                "/v2/portfolio/plans",
                Some(typed_json::<goblins_core::portfolio_queue::PlanSpec>(
                    &file,
                )?),
            )
            .await?
        }
        PortfolioCommand::Stop { id } => {
            call(
                state,
                "POST",
                &format!("/v2/portfolio/plans/{}/stop", safe_id(&id)?),
                None,
            )
            .await?
        }
    };
    show(value)
}

#[derive(Subcommand)]
pub enum MobileCommand {
    List,
    Pair {
        #[arg(long)]
        label: String,
        #[arg(long, required = true)]
        project: Vec<String>,
    },
    Revoke {
        id: String,
    },
}

pub async fn mobile(state: &Path, command: MobileCommand) -> Result<()> {
    let value = match command {
        MobileCommand::List => call(state, "GET", "/v2/mobile/devices", None).await?,
        MobileCommand::Pair { label, project } => {
            call(
                state,
                "POST",
                "/v2/mobile/pairing",
                Some(json!({"label":label,"project_ids":project})),
            )
            .await?
        }
        MobileCommand::Revoke { id } => {
            call(
                state,
                "POST",
                &format!("/v2/mobile/devices/{}/revoke", safe_id(&id)?),
                None,
            )
            .await?
        }
    };
    show(value)
}

pub async fn task(state: &Path, command: TaskCommand) -> Result<()> {
    let value = match command {
        TaskCommand::Submit { file } => {
            call(
                state,
                "POST",
                "/v2/tasks",
                Some(typed_json::<goblinsd::application::TaskRequest>(&file)?),
            )
            .await?
        }
        TaskCommand::List => call(state, "GET", "/v2/tasks", None).await?,
        TaskCommand::Status { id } => {
            call(state, "GET", &format!("/v2/tasks/{}", safe_id(&id)?), None).await?
        }
        TaskCommand::Cancel { id } => {
            call(
                state,
                "POST",
                &format!("/v2/tasks/{}/cancel", safe_id(&id)?),
                None,
            )
            .await?
        }
        TaskCommand::Resume { id, file } => {
            call(
                state,
                "POST",
                &format!("/v2/tasks/{}/resume", safe_id(&id)?),
                Some(match file {
                    Some(file) => typed_json::<goblins_core::tasks::ResumeTask>(&file)?,
                    None => json!({"reset_repair_budget":false}),
                }),
            )
            .await?
        }
        TaskCommand::Cleanup {
            id,
            discard_ignored,
        } => {
            let confirmed = match discard_ignored {
                Some(worktree) => format!("?discard_ignored={}", safe_id(&worktree)?),
                None => String::new(),
            };
            call(
                state,
                "POST",
                &format!("/v2/tasks/{}/cleanup{confirmed}", safe_id(&id)?),
                None,
            )
            .await?
        }
    };
    show(value)
}

pub async fn gate(state: &Path, command: GateCommand) -> Result<()> {
    let value = match command {
        GateCommand::Run { project, file } => {
            call(
                state,
                "POST",
                &format!("/v2/projects/{}/gates", safe_id(&project)?),
                Some(typed_json::<RunGate>(&file)?),
            )
            .await?
        }
        GateCommand::List { project } => {
            call(
                state,
                "GET",
                &format!("/v2/projects/{}/gates", safe_id(&project)?),
                None,
            )
            .await?
        }
        GateCommand::Status { project, gate } => {
            call(
                state,
                "GET",
                &format!(
                    "/v2/projects/{}/gates/{}",
                    safe_id(&project)?,
                    safe_id(&gate)?
                ),
                None,
            )
            .await?
        }
        GateCommand::Cancel {
            project,
            gate,
            operation_id,
        } => {
            call(
                state,
                "POST",
                &format!(
                    "/v2/projects/{}/gates/{}/cancel",
                    safe_id(&project)?,
                    safe_id(&gate)?
                ),
                Some(json!({"operation_id":operation(operation_id)})),
            )
            .await?
        }
    };
    show(value)
}

pub async fn ship(state: &Path, command: ShipCommand) -> Result<()> {
    let value = match command {
        ShipCommand::Commit { project, file } => {
            call(
                state,
                "POST",
                &format!("/v2/projects/{}/commit", safe_id(&project)?),
                Some(typed_json::<CommitRequest>(&file)?),
            )
            .await?
        }
        ShipCommand::CommitStatus { project, operation } => {
            call(
                state,
                "GET",
                &format!(
                    "/v2/projects/{}/commit/{}",
                    safe_id(&project)?,
                    safe_id(&operation)?
                ),
                None,
            )
            .await?
        }
        ShipCommand::Create { project, file } => {
            call(
                state,
                "POST",
                &format!("/v2/projects/{}/ship", safe_id(&project)?),
                Some(typed_json::<ShipRequest>(&file)?),
            )
            .await?
        }
        ShipCommand::Status { project, operation } => {
            call(
                state,
                "GET",
                &format!(
                    "/v2/projects/{}/ship/{}",
                    safe_id(&project)?,
                    safe_id(&operation)?
                ),
                None,
            )
            .await?
        }
        ShipCommand::Merge { project, file } => {
            call(
                state,
                "POST",
                &format!("/v2/projects/{}/merge", safe_id(&project)?),
                Some(typed_json::<MergeRequest>(&file)?),
            )
            .await?
        }
        ShipCommand::MergeStatus { project, operation } => {
            call(
                state,
                "GET",
                &format!(
                    "/v2/projects/{}/merge/{}",
                    safe_id(&project)?,
                    safe_id(&operation)?
                ),
                None,
            )
            .await?
        }
    };
    show(value)
}

fn query(path: &str, pairs: &[(&str, &str)]) -> String {
    let encoded = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs.iter().copied())
        .finish();
    format!("{path}?{encoded}")
}

fn read_bytes(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if path == Path::new("-") {
        std::io::stdin()
            .lock()
            .take((limit + 1) as u64)
            .read_to_end(&mut bytes)?;
    } else {
        std::fs::File::open(path)
            .with_context(|| format!("read {}", path.display()))?
            .take((limit + 1) as u64)
            .read_to_end(&mut bytes)?;
    }
    ensure!(bytes.len() <= limit, "input exceeds {limit} bytes");
    Ok(bytes)
}

fn read_json(path: &Path) -> Result<Value> {
    let value: Value =
        serde_json::from_slice(&read_bytes(path, 2 * 1024 * 1024)?).context("parse JSON input")?;
    ensure!(value.is_object(), "request JSON must be an object");
    Ok(value)
}

fn typed_json<T: DeserializeOwned>(path: &Path) -> Result<Value> {
    let value = read_json(path)?;
    let _: T = serde_json::from_value(value.clone()).context("validate request JSON")?;
    Ok(value)
}

fn prompt_text(text: Option<String>, file: Option<PathBuf>) -> Result<String> {
    let text = match (text, file) {
        (Some(text), None) => text,
        (None, Some(path)) => {
            String::from_utf8(read_bytes(&path, 256 * 1024)?).context("prompt file is not UTF-8")?
        }
        _ => bail!("supply exactly one of --text or --file"),
    };
    ensure!(
        !text.trim().is_empty() && text.len() <= 256 * 1024 && !text.contains('\0'),
        "prompt must be nonempty UTF-8 text at most 256 KiB without NUL bytes"
    );
    Ok(text)
}

fn catalog_import(value: Value, override_revision: Option<u64>) -> Result<(CatalogDocument, u64)> {
    let (document, saved_revision) = if let Some(document) = value.get("document") {
        ensure!(
            value.get("schema_version").and_then(Value::as_u64) == Some(1),
            "unsupported catalog snapshot schema"
        );
        (
            document.clone(),
            value.get("revision").and_then(Value::as_u64),
        )
    } else {
        (value, None)
    };
    let revision = override_revision.or(saved_revision).context(
        "plain catalog documents require --expected-revision; export the current catalog first",
    )?;
    Ok((
        serde_json::from_value(document).context("validate catalog document")?,
        revision,
    ))
}

fn write_export(path: &Path, value: &Value) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options
        .open(path)
        .context("create new catalog file (existing files are not overwritten)")?;
    serde_json::to_writer_pretty(&mut output, value)?;
    output.write_all(b"\n")?;
    output.sync_all()?;
    Ok(())
}

fn event_path(id: &str, turn: &str, after_seq: u64, limit: usize) -> String {
    format!("/v2/chats/{id}/turns/{turn}/events?after_seq={after_seq}&limit={limit}")
}

async fn follow_chat(
    state: &Path,
    id: &str,
    turn: &str,
    mut cursor: u64,
    limit: usize,
) -> Result<()> {
    loop {
        let path = event_path(id, turn, cursor, limit);
        let value = tokio::select! {
            signal=tokio::signal::ctrl_c()=>{signal?;return Ok(());},
            value=call(state,"GET",&path,None)=>value?,
        };
        let events = value["events"]
            .as_array()
            .context("controller returned no event list")?;
        for event in events {
            let seq = event["seq"].as_u64().context("event sequence missing")?;
            ensure!(seq > cursor, "event cursor did not advance");
            println!("{}", serde_json::to_string(event)?);
            cursor = seq;
        }
        std::io::stdout().flush()?;
        if events.len() == limit {
            continue;
        }
        let status = call(state, "GET", &format!("/v2/chats/{id}"), None).await?;
        let record = status["chat"]["turns"]
            .as_array()
            .and_then(|turns| {
                turns
                    .iter()
                    .find(|record| record["id"].as_str() == Some(turn))
            })
            .context("turn does not exist")?;
        let current = record["state"].as_str().context("turn state missing")?;
        if ["completed", "failed", "cancelled", "uncertain"].contains(&current) {
            // Query once more after observing completion so the final journal
            // records cannot be missed between the previous two requests.
            let final_page = call(state, "GET", &event_path(id, turn, cursor, limit), None).await?;
            let final_events = final_page["events"]
                .as_array()
                .context("controller returned no final event list")?;
            if !final_events.is_empty() {
                continue;
            }
            eprintln!("turn {turn}: {current}; last_event_seq={cursor}");
            return Ok(());
        }
        tokio::select! {
            signal=tokio::signal::ctrl_c()=>{signal?;return Ok(());},
            _=tokio::time::sleep(Duration::from_millis(500))=>{},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_preserve_multiline_prompts_and_have_bounds() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("prompt.txt");
        let original = "First line\n\nSecond line with trailing spaces  \n";
        std::fs::write(&file, original).unwrap();
        assert_eq!(prompt_text(None, Some(file.clone())).unwrap(), original);
        std::fs::write(&file, vec![b'x'; 256 * 1024 + 1]).unwrap();
        assert!(prompt_text(None, Some(file)).is_err());
    }

    #[test]
    fn catalog_import_keeps_concurrency_revision_and_ignores_runtime_claims() {
        let (document,revision)=catalog_import(json!({"schema_version":1,"revision":7,"document":{},"runtime":{"arbitrary":"ignored"}}),None).unwrap();
        assert_eq!(revision, 7);
        assert!(document.harnesses.is_empty());
        assert!(catalog_import(json!({}), None).is_err());
        assert!(
            catalog_import(
                json!({"schema_version":99,"revision":7,"document":{}}),
                None
            )
            .is_err()
        );
        assert_eq!(catalog_import(json!({}), Some(9)).unwrap().1, 9);
    }

    #[test]
    fn query_values_cannot_create_extra_parameters_or_paths() {
        let path = query("/v2/projects/p/file", &[("path", "dir/a & b?c#d.txt")]);
        let url = url::Url::parse(&format!("http://127.0.0.1{path}")).unwrap();
        assert_eq!(url.path(), "/v2/projects/p/file");
        assert_eq!(
            url.query_pairs().collect::<Vec<_>>(),
            vec![("path".into(), "dir/a & b?c#d.txt".into())]
        );
    }

    #[test]
    fn catalog_exports_never_overwrite_existing_files() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("catalog.json");
        write_export(&path, &json!({"revision":1})).unwrap();
        assert!(write_export(&path, &json!({"revision":2})).is_err());
        assert_eq!(read_json(&path).unwrap()["revision"], 1);
    }

    #[tokio::test]
    async fn mutation_clients_send_exact_bodies_and_controller_authentication() {
        use axum::{
            Json, Router,
            body::Bytes,
            http::{HeaderMap, Method, Uri},
        };
        let (sender, mut received) = tokio::sync::mpsc::unbounded_channel();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new().fallback(
            move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
                let sender = sender.clone();
                async move {
                    let body = if body.is_empty() {
                        Value::Null
                    } else {
                        serde_json::from_slice::<Value>(&body).unwrap()
                    };
                    if uri.path() == goblinsd::engine_challenge::PATH {
                        return Json(json!({"proof": goblinsd::engine_challenge::answer(
                            "fixture-token",
                            body["nonce"].as_str().unwrap(),
                            address,
                        )}));
                    }
                    sender.send((method, uri, headers, body)).unwrap();
                    Json(json!({"accepted":true}))
                }
            },
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let root = tempfile::tempdir().unwrap();
        let info = crate::ConnectionInfo {
            protocol_version: 1,
            address,
            instance: "fixture-token".into(),
            pid: std::process::id(),
        };
        std::fs::set_permissions(
            root.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        goblins_core::controller::write_json(&root.path().join("connection.json"), &info).unwrap();
        chat(
            root.path(),
            ChatCommand::Send {
                id: "chat-1".into(),
                turn_id: "turn-1".into(),
                text: Some("First\n\nSecond  \n".into()),
                file: None,
            },
        )
        .await
        .unwrap();
        let (method, uri, headers, body) = received.recv().await.unwrap();
        assert_eq!(method, Method::POST);
        assert_eq!(uri.path(), "/v2/chats/chat-1/turns");
        assert_eq!(headers["x-goblins-token"], "fixture-token");
        assert_eq!(headers["origin"], format!("http://{address}"));
        assert_eq!(body, json!({"id":"turn-1","text":"First\n\nSecond  \n"}));
        gate(
            root.path(),
            GateCommand::Cancel {
                project: "p".into(),
                gate: "g".into(),
                operation_id: Some("cancel-1".into()),
            },
        )
        .await
        .unwrap();
        let (_, uri, _, body) = received.recv().await.unwrap();
        assert_eq!(uri.path(), "/v2/projects/p/gates/g/cancel");
        assert_eq!(body, json!({"operation_id":"cancel-1"}));
        let file = root.path().join("merge.json");
        let request = json!({"operation_id":"merge-1","ship_operation_id":"ship-1","gate_id":"g","expected_head":"abc123","auto":false,"ready":true});
        std::fs::write(&file, serde_json::to_vec(&request).unwrap()).unwrap();
        ship(
            root.path(),
            ShipCommand::Merge {
                project: "p".into(),
                file,
            },
        )
        .await
        .unwrap();
        let (_, uri, _, body) = received.recv().await.unwrap();
        assert_eq!(uri.path(), "/v2/projects/p/merge");
        assert_eq!(body, request);
        chat(
            root.path(),
            ChatCommand::Takeover {
                id: "chat-1".into(),
                operation_id: Some("manual-1".into()),
            },
        )
        .await
        .unwrap();
        let (_, uri, _, body) = received.recv().await.unwrap();
        assert_eq!(uri.path(), "/v2/chats/chat-1/takeover");
        assert_eq!(body, json!({"operation_id":"manual-1"}));
        for (discard_ignored, query) in [
            (Some("worktree-1"), Some("discard_ignored=worktree-1")),
            (None, None),
        ] {
            task(
                root.path(),
                TaskCommand::Cleanup {
                    id: "task-1".into(),
                    discard_ignored: discard_ignored.map(Into::into),
                },
            )
            .await
            .unwrap();
            let (method, uri, _, body) = received.recv().await.unwrap();
            assert_eq!(method, Method::POST);
            assert_eq!(uri.path(), "/v2/tasks/task-1/cleanup");
            assert_eq!(uri.query(), query);
            assert_eq!(body, Value::Null);
        }
        assert!(
            task(
                root.path(),
                TaskCommand::Cleanup {
                    id: "task-1".into(),
                    discard_ignored: Some("../elsewhere".into()),
                },
            )
            .await
            .is_err()
        );
        chat(
            root.path(),
            ChatCommand::CancelTakeover {
                id: "chat-1".into(),
                takeover: "manual-1".into(),
                operation_id: Some("stop-manual-1".into()),
            },
        )
        .await
        .unwrap();
        let (_, uri, _, body) = received.recv().await.unwrap();
        assert_eq!(uri.path(), "/v2/chats/chat-1/takeovers/manual-1/cancel");
        assert_eq!(body, json!({"operation_id":"stop-manual-1"}));
        task(
            root.path(),
            TaskCommand::Resume {
                id: "task-1".into(),
                file: None,
            },
        )
        .await
        .unwrap();
        let (_, uri, _, body) = received.recv().await.unwrap();
        assert_eq!(uri.path(), "/v2/tasks/task-1/resume");
        assert_eq!(
            body,
            json!({"reset_repair_budget":false}),
            "resuming must not silently authorize a fresh repair budget"
        );
        server.abort();
    }
}
