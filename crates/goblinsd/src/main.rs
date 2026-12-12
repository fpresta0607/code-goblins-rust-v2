use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use goblins_core::{
    controller::{StateLock, ensure_private_dir},
    resources::{ResourcePolicy, ResourceRequest},
    secrets::read_owner_only,
    session::{SessionService, SessionStartRequest},
    workflow::WorkflowSpec,
};
use goblinsd::control::{self, ConnectionInfo};
use serde_json::{Value, json};
use std::{
    io::{ErrorKind, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const MAX_CONNECTION_RECORD_BYTES: u64 = 64 * 1024;
const NO_ENGINE: &str = "no running controller; start goblinsd serve first";
const ENGINE_BUSY_EXIT: i32 = 75;

mod commands;
mod decide_command;
mod key_client;
mod proven_engine;
mod state_commands;
mod worker_client;

use proven_engine::ProvenEngine;

#[derive(Parser)]
#[command(
    version,
    about = "Goblins: Rust orchestration and resource scheduling over Herdr Core"
)]
struct Args {
    /// Private state directory, separate from your project checkouts.
    #[arg(long, global = true)]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Private provider wrapper launched only through an owned Herdr session.
    #[command(hide = true)]
    InternalHarnessRun { descriptor: PathBuf },
    /// Private interactive provider resume inside an owned Herdr PTY.
    #[command(hide = true)]
    InternalHarnessInteractive { descriptor: PathBuf },
    #[command(hide = true)]
    InternalAgentLogin { descriptor: PathBuf },
    #[command(hide = true)]
    InternalOpenLink { link: String },
    #[command(hide = true, name = "internal-browser-relay")]
    InternalBrowserRelay,
    /// Serve project-scoped MCP over stdio using a private bridge descriptor.
    Mcp {
        #[arg(long)]
        bridge: PathBuf,
    },
    /// Start the local controller and Home. Herdr Core is required.
    Serve {
        #[arg(long, default_value_t = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))]
        listen: SocketAddr,
        /// Path to the pinned hc executable, or hc on PATH.
        #[arg(long, default_value = "hc")]
        hc: PathBuf,
        #[arg(long, default_value = "goblins-v2")]
        hc_session: String,
        /// Resource admission policy JSON. Defaults reserve host headroom.
        #[arg(long)]
        policy: Option<PathBuf>,
        /// Built apps/web directory containing index.html.
        #[arg(long)]
        ui_dist: Option<PathBuf>,
        /// Phone listener address for this run, in place of the one saved in Settings; loopback behind an HTTPS proxy.
        #[arg(long, requires = "mobile_origin")]
        mobile_listen: Option<SocketAddr>,
        /// Exact HTTPS origin the phone opens, for this run, in place of the one saved in Settings.
        #[arg(long, requires = "mobile_listen")]
        mobile_origin: Option<String>,
        /// Separate worker gateway, on loopback behind a trusted HTTPS proxy.
        #[arg(long)]
        worker_listen: Option<SocketAddr>,
    },
    /// Manage a separate authenticated execution-worker identity.
    Worker {
        #[command(subcommand)]
        command: worker_client::WorkerCommand,
    },
    /// Inspect resource headroom, reservations, queue and enforcement capabilities.
    Resources,
    #[command(
        about = "Show the turns, queued messages and jobs the engine is running or has queued"
    )]
    Work,
    /// List agent distributions from the official ACP registry.
    AcpRegistry,
    /// Install agents from the ACP registry and inspect them.
    Agent {
        #[command(subcommand)]
        command: commands::AgentCommand,
    },
    /// Negotiate ACP v1 with an installed adapter on stdio and print its advertised capabilities.
    AcpProbe {
        /// Trusted local executable followed by its exact arguments.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        argv: Vec<String>,
    },
    #[command(about = "Qualify an installed agent and account through the owner controller")]
    AcpQualify {
        #[arg(long)]
        agent: String,
        #[arg(long)]
        agent_version: String,
        #[arg(long)]
        account: String,
        #[arg(long)]
        operation_id: String,
        #[arg(long)]
        allow_provider_call: bool,
    },
    #[command(about = "Exercise the six ACP steps offline in an isolated diagnostic workspace")]
    AcpDiagnose {
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long, default_value_t = 120)]
        timeout_seconds: u64,
        /// Acknowledge possible provider usage and local adapter effects.
        #[arg(long)]
        allow_provider_call: bool,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        argv: Vec<String>,
    },
    #[command(
        about = "Ask an installed agent to read a picture a tool returns, and record whether it can"
    )]
    AcpQualifyPictures {
        #[arg(long, default_value_t = 120)]
        timeout_seconds: u64,
        #[arg(long)]
        allow_provider_call: bool,
        #[arg(long, requires = "agent_version")]
        agent: Option<String>,
        #[arg(long, requires = "agent")]
        agent_version: Option<String>,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        argv: Vec<String>,
    },
    #[command(hide = true)]
    InternalQualificationBridge,
    #[command(hide = true)]
    InternalPictureTool {
        #[arg(long)]
        digits_file: PathBuf,
        #[arg(long)]
        served_file: PathBuf,
    },
    #[command(about = "Serve a goblin screen inside its sandbox")]
    Screen {
        #[arg(long)]
        display: u16,
        #[arg(long)]
        width: u16,
        #[arg(long)]
        height: u16,
    },
    /// Inspect actual runtime capabilities and routing without calling a model.
    Doctor,
    /// Show which dependencies are found, whether a CEO is assigned and how many projects exist.
    Setup,
    #[command(about = "Open Home in the browser with a single-use launch code")]
    Open {
        #[arg(
            long,
            help = "Write the address with its launch code to standard output instead"
        )]
        print: bool,
    },
    /// Register local projects, inspect files, and manage shared context.
    Project {
        #[command(subcommand)]
        command: commands::ProjectCommand,
    },
    /// Ask an owner question, view recorded decisions or answer an open question.
    Question {
        #[command(subcommand)]
        command: commands::QuestionCommand,
    },
    #[command(
        about = "Switch Away, the owner's mode for running the fleet while he is away, and read its return report"
    )]
    Away {
        #[command(subcommand)]
        command: commands::AwayCommand,
    },
    #[command(
        about = "Write a backup of the state directory to a new path; saved keys are left out"
    )]
    Backup {
        #[arg(
            long,
            help = "A path that does not exist yet; the backup is written there"
        )]
        to: PathBuf,
    },
    #[command(
        about = "Restore a backup beside the state directory and swap it in; the replaced state is kept"
    )]
    Restore {
        #[arg(long, help = "The backup directory to restore")]
        from: PathBuf,
        #[arg(
            long,
            help = "Restore on another machine as a new installation that runs beside the original"
        )]
        as_clone: bool,
    },
    #[command(
        about = "List what an uninstall removes and keeps; with --confirm, remove it after a verified backup"
    )]
    Uninstall {
        #[arg(
            long,
            help = "The folder the installer wrote the engine into; found from this program when it runs from there"
        )]
        install_dir: Option<PathBuf>,
        #[arg(
            long,
            help = "Also remove the engine data the backup holds and worktrees with nothing unlanded in them"
        )]
        remove_data: bool,
        #[arg(
            long,
            help = "A new path for the backup taken before anything is removed"
        )]
        backup: Option<PathBuf>,
        #[arg(long, help = "Remove what is listed; without this nothing is removed")]
        confirm: bool,
    },
    #[command(about = "Stop the engine now if quiet or ask it to stop once quiet")]
    Stop {
        #[arg(
            long,
            help = "Stop once quiet; the engine checks every second and answers what it still waits for"
        )]
        when_quiet: bool,
        #[arg(
            long,
            conflicts_with = "when_quiet",
            help = "Stop only if no work is running or queued, otherwise report the work and exit with 75"
        )]
        if_quiet: bool,
    },
    #[command(about = "Measure the decision model against a labelled set within a money budget")]
    Decide {
        #[command(subcommand)]
        command: decide_command::DecideCommand,
    },
    #[command(
        about = "Import a V1 routing table and its decide block into the running engine; without --apply it is a dry run that names every V1 key not carried, the model's price and the projects it would grant"
    )]
    V1Import {
        #[arg(long)]
        from: PathBuf,
        #[arg(long, help = "Write the routing table and the decision model settings")]
        apply: bool,
        #[arg(
            long,
            help = "Apply even a V1 model over the price ceiling or with no listed price; it still runs above a ceiling only once the owner chooses it in Settings"
        )]
        allow_unbounded_model: bool,
    },
    #[command(about = "Save a provider key from a terminal, without opening Home")]
    Key {
        #[command(subcommand)]
        command: key_client::KeyCommand,
    },
    /// Export, import, and explain the integration catalog.
    Catalog {
        #[command(subcommand)]
        command: commands::CatalogCommand,
    },
    /// Use structured native or ACP conversations.
    Chat {
        #[command(subcommand)]
        command: commands::ChatCommand,
    },
    /// Schedule owner-authorized cross-project task graphs.
    Portfolio {
        #[command(subcommand)]
        command: commands::PortfolioCommand,
    },
    /// Issue or revoke project-scoped phone access.
    Mobile {
        #[command(subcommand)]
        command: commands::MobileCommand,
    },
    /// Run the development policy from planning through independent review.
    Task {
        #[command(subcommand)]
        command: commands::TaskCommand,
    },
    /// Run repository verification commands and inspect their freshness receipts.
    Gate {
        #[command(subcommand)]
        command: commands::GateCommand,
    },
    /// Explicit publication actions; no task automatically ships its changes.
    Ship {
        #[command(subcommand)]
        command: commands::ShipCommand,
    },
    /// Start and control persistent Herdr-backed sessions.
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// Coordinate dependency graphs and explicit approval gates.
    Workflow {
        #[command(subcommand)]
        command: WorkflowCommand,
    },
}

#[derive(Subcommand)]
enum WorkflowCommand {
    /// Validate and persist a WorkflowSpec JSON file before queueing its nodes.
    Submit {
        #[arg(long)]
        id: String,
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
    /// Approve one node that is already waiting for human approval.
    Approve {
        id: String,
        node: String,
    },
}

#[derive(Subcommand)]
enum SessionCommand {
    /// Durably queue a command. Arguments after -- are an exact argv vector.
    Start {
        #[arg(long)]
        id: String,
        #[arg(long)]
        cwd: PathBuf,
        /// ResourceRequest JSON; omitted fields use the documented defaults.
        #[arg(long)]
        resources: Option<PathBuf>,
        #[arg(long, default_value_t = 0)]
        priority: i32,
        #[arg(last = true)]
        argv: Vec<String>,
    },
    List,
    Status {
        id: String,
    },
    /// Read a terminal text snapshot; this is not a structured chat transcript.
    Read {
        id: String,
        #[arg(long, default_value_t = 100)]
        lines: usize,
    },
    /// Paste and submit text. Reuse operation-id after an uncertain response.
    Send {
        id: String,
        #[arg(long)]
        text: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    /// Request the terminal's stop key; observed outcome may remain unknown.
    Interrupt {
        id: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    /// Cancel a queued session or end its owned terminal; retained files remain.
    Kill {
        id: String,
        #[arg(long)]
        operation_id: Option<String>,
    },
    /// Follow a fresh Herdr snapshot and live events. Ctrl-C only detaches.
    Events {
        id: String,
    },
    /// Accept an unknown outcome after inspecting the session; never replays the action.
    Acknowledge {
        id: String,
        #[arg(long)]
        operation_id: String,
        #[arg(long)]
        note: String,
    },
}

fn main() -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let result = runtime.block_on(run());
    if result.is_err() {
        runtime.shutdown_background();
    }
    result
}

async fn run() -> Result<()> {
    let mut arguments: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if arguments
        .first()
        .and_then(|program| std::path::Path::new(program).file_name())
        == Some("xdg-open".as_ref())
    {
        arguments.insert(1, "internal-open-link".into());
    }
    let args = Args::parse_from(arguments);
    // A required global clap argument is propagated into every subcommand and
    // can reject a value supplied before the subcommand. Keep the option global
    // and enforce the controller requirement once after command parsing.
    match &args.command {
        Command::AcpRegistry => {
            return show(serde_json::to_value(
                goblinsd::acp_registry::discover().await?,
            )?);
        }
        Command::AcpProbe { argv } => {
            use agent_client_protocol::{
                AcpAgent, Client, schema::ProtocolVersion, v1::schema::InitializeRequest,
            };
            let adapter = AcpAgent::from_args(argv)?;
            let exchange = Client
                .v1()
                .name("goblins")
                .connect_with(adapter, async |connection| {
                    connection
                        .send_request(InitializeRequest::new(ProtocolVersion::V1))
                        .block_task()
                        .await
                });
            let reply = tokio::time::timeout(Duration::from_secs(15), exchange)
                .await
                .context("ACP initialization timed out")??;
            ensure!(
                reply.protocol_version == ProtocolVersion::V1,
                "adapter did not negotiate ACP v1"
            );
            return show(serde_json::to_value(reply)?);
        }
        Command::InternalQualificationBridge => {
            return goblins_core::harness::qualification::proxy();
        }
        Command::AcpQualify {
            agent,
            agent_version,
            account,
            operation_id,
            allow_provider_call,
        } => {
            ensure!(
                *allow_provider_call,
                "qualification requires --allow-provider-call"
            );
            let state_dir = args
                .state_dir
                .as_deref()
                .context("qualification needs --state-dir")?;
            return show(call_within(state_dir,"POST",&format!("/v2/agents/{}/qualify",safe_id(agent)?),
                Some(json!({"operation_id":operation_id,"version":agent_version,"account_id":account,"allow_provider_call":true})),
                Duration::from_secs(180)).await?);
        }
        Command::AcpDiagnose {
            output_dir,
            timeout_seconds,
            allow_provider_call,
            argv,
        } => {
            ensure!(
                *allow_provider_call,
                "qualification requires --allow-provider-call"
            );
            let receipt =
                goblins_core::harness::qualification::diagnose(argv, output_dir, *timeout_seconds)
                    .await?;
            return show(serde_json::to_value(receipt)?);
        }
        Command::AcpQualifyPictures {
            timeout_seconds,
            allow_provider_call,
            agent,
            agent_version,
            argv,
        } => {
            ensure!(
                *allow_provider_call,
                "qualification requires --allow-provider-call; the adapter may use a provider allowance"
            );
            let report =
                goblinsd::acp_qualification::qualify_tool_pictures(argv, *timeout_seconds).await?;
            if let (Some(agent), Some(version)) = (agent, agent_version) {
                let state_dir = args
                    .state_dir
                    .as_deref()
                    .context("recording a qualification needs --state-dir")?;
                call(
                    state_dir,
                    "POST",
                    &format!("/v2/agents/{}/tool-pictures", safe_id(agent)?),
                    Some(json!({
                        "version": version,
                        "passes": report["tool_pictures"]["passes"] == true,
                    })),
                )
                .await?;
            }
            return show(report);
        }
        Command::InternalPictureTool {
            digits_file,
            served_file,
        } => {
            return goblins_core::qualification_picture::serve(digits_file, served_file).await;
        }
        Command::Screen {
            display,
            width,
            height,
        } => {
            if let Err(error) =
                goblins_core::screen_connector::serve(*display, *width, *height).await
            {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Command::InternalHarnessRun { descriptor } => {
            let code = goblins_core::harness::run_wrapper(descriptor).await?;
            std::process::exit(code);
        }
        Command::InternalHarnessInteractive { descriptor } => {
            let code = goblins_core::harness::run_interactive(descriptor).await?;
            std::process::exit(code);
        }
        Command::InternalAgentLogin { descriptor } => {
            use std::os::unix::process::CommandExt;
            let mut login = goblins_core::agents::login_command(descriptor).await?;
            return Err(login.exec().into());
        }
        Command::InternalOpenLink { link } => {
            return Ok(goblins_core::agents::hand_out_link(link)?);
        }
        Command::InternalBrowserRelay => {
            std::process::exit(goblins_core::browser::run_relay().await?);
        }
        Command::Mcp { bridge } => {
            // A provider's terminal interrupt also reaches pipe-based MCP
            // children in its foreground group. The provider controls this
            // connection through stdin EOF; do not tear it down on Ctrl+C
            // while the native application is handling its own interruption.
            // Direct interactive CLI use and SIGTERM retain normal behavior.
            #[cfg(unix)]
            let _interrupt = {
                use std::io::IsTerminal;
                (!std::io::stdin().is_terminal())
                    .then(|| {
                        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
                    })
                    .transpose()?
            };
            return goblins_core::bridge::serve_stdio(bridge.clone()).await;
        }
        _ => {}
    }
    let state_dir = args.state_dir.context("--state-dir is required")?;
    match args.command {
        Command::InternalHarnessRun { .. }
        | Command::InternalHarnessInteractive { .. }
        | Command::InternalAgentLogin { .. }
        | Command::InternalOpenLink { .. }
        | Command::InternalBrowserRelay
        | Command::AcpRegistry
        | Command::AcpProbe { .. }
        | Command::AcpQualify { .. }
        | Command::AcpDiagnose { .. }
        | Command::AcpQualifyPictures { .. }
        | Command::InternalQualificationBridge
        | Command::InternalPictureTool { .. }
        | Command::Screen { .. }
        | Command::Mcp { .. } => unreachable!(),
        Command::Serve {
            listen,
            hc,
            hc_session,
            policy,
            ui_dist,
            mobile_listen,
            mobile_origin,
            worker_listen,
        } => {
            let policy = match policy {
                Some(path) => serde_json::from_slice::<ResourcePolicy>(
                    &std::fs::read(&path).context("read resource policy")?,
                )
                .context("parse resource policy")?,
                None => ResourcePolicy::default(),
            };
            let sessions = SessionService::open(&state_dir, &hc, &hc_session, policy).await?;
            control::serve(
                sessions,
                listen,
                ui_dist,
                mobile_listen.zip(mobile_origin),
                worker_listen,
            )
            .await?;
        }
        Command::Worker { command } => worker_client::run(&state_dir, command).await?,
        Command::Backup { to } => show(state_commands::backup(&state_dir, &to)?)?,
        Command::Restore { from, as_clone } => {
            show(state_commands::restore(&state_dir, &from, as_clone)?)?
        }
        Command::Uninstall {
            install_dir,
            remove_data,
            backup,
            confirm,
        } => show(
            state_commands::uninstall(state_dir, install_dir, remove_data, backup, confirm).await?,
        )?,
        Command::Stop { if_quiet: true, .. } => stop_if_quiet(&state_dir).await?,
        Command::Stop { when_quiet, .. } => {
            ensure!(when_quiet, "choose --when-quiet or --if-quiet");
            show(call(&state_dir, "POST", goblinsd::engine_stop_api::PATH, None).await?)?
        }
        Command::Resources => show(call(&state_dir, "GET", "/v2/resources", None).await?)?,
        Command::Work => show(call(&state_dir, "GET", "/v2/engine/work", None).await?)?,
        Command::Doctor => show(call(&state_dir, "GET", "/v2/doctor", None).await?)?,
        Command::Setup => show(call(&state_dir, "GET", "/v2/setup", None).await?)?,
        Command::Open { print } => {
            let address = connection(&state_dir).await?.address();
            let minted = call(&state_dir, "POST", "/v2/launch-code", None).await?;
            let code = minted["code"]
                .as_str()
                .context("controller gave no launch code")?;
            let home = format!("http://{address}/#launch={code}");
            if print {
                println!("{home}");
            } else {
                goblins_core::child_process::open_in_browser(&home)
                    .context("open Home in the browser")?;
            }
        }
        Command::Agent { command } => commands::agent(&state_dir, command).await?,
        Command::Question { command } => commands::question(&state_dir, command).await?,
        Command::Away { command } => commands::away(&state_dir, command).await?,
        Command::Decide { command } => decide_command::decide(&state_dir, command).await?,
        Command::V1Import {
            from,
            apply,
            allow_unbounded_model,
        } => decide_command::v1_import(&state_dir, &from, apply, allow_unbounded_model).await?,
        Command::Key { command } => key_client::key(&state_dir, command).await?,
        Command::Project { command } => commands::project(&state_dir, command).await?,
        Command::Catalog { command } => commands::catalog(&state_dir, command).await?,
        Command::Chat { command } => commands::chat(&state_dir, command).await?,
        Command::Portfolio { command } => commands::portfolio(&state_dir, command).await?,
        Command::Mobile { command } => commands::mobile(&state_dir, command).await?,
        Command::Task { command } => commands::task(&state_dir, command).await?,
        Command::Gate { command } => commands::gate(&state_dir, command).await?,
        Command::Ship { command } => commands::ship(&state_dir, command).await?,
        Command::Session { command } => session_command(&state_dir, command).await?,
        Command::Workflow { command } => workflow_command(&state_dir, command).await?,
    }
    Ok(())
}

async fn workflow_command(state_dir: &Path, command: WorkflowCommand) -> Result<()> {
    let value = match command {
        WorkflowCommand::Submit { id, file } => {
            safe_id(&id)?;
            let spec: WorkflowSpec =
                serde_json::from_slice(&std::fs::read(file).context("read workflow file")?)
                    .context("parse workflow file")?;
            call(
                state_dir,
                "POST",
                "/v2/workflows",
                Some(json!({"id":id,"spec":spec})),
            )
            .await?
        }
        WorkflowCommand::List => call(state_dir, "GET", "/v2/workflows", None).await?,
        WorkflowCommand::Status { id } => {
            call(
                state_dir,
                "GET",
                &format!("/v2/workflows/{}", safe_id(&id)?),
                None,
            )
            .await?
        }
        WorkflowCommand::Cancel { id } => {
            call(
                state_dir,
                "POST",
                &format!("/v2/workflows/{}/cancel", safe_id(&id)?),
                None,
            )
            .await?
        }
        WorkflowCommand::Approve { id, node } => {
            call(
                state_dir,
                "POST",
                &format!(
                    "/v2/workflows/{}/nodes/{}/approve",
                    safe_id(&id)?,
                    safe_id(&node)?
                ),
                None,
            )
            .await?
        }
    };
    show(value)
}

async fn session_command(state_dir: &Path, command: SessionCommand) -> Result<()> {
    match command {
        SessionCommand::Start {
            id,
            cwd,
            resources,
            priority,
            argv,
        } => {
            safe_id(&id)?;
            let resources = match resources {
                Some(path) => serde_json::from_slice::<ResourceRequest>(
                    &std::fs::read(path).context("read resource request")?,
                )
                .context("parse resource request")?,
                None => ResourceRequest::default(),
            };
            let request = SessionStartRequest {
                id,
                cwd: cwd.canonicalize().context("resolve session directory")?,
                argv,
                resources,
                priority,
            };
            show(
                call(
                    state_dir,
                    "POST",
                    "/v2/sessions",
                    Some(serde_json::to_value(request)?),
                )
                .await?,
            )?;
        }
        SessionCommand::List => show(call(state_dir, "GET", "/v2/sessions", None).await?)?,
        SessionCommand::Status { id } => show(
            call(
                state_dir,
                "GET",
                &format!("/v2/sessions/{}", safe_id(&id)?),
                None,
            )
            .await?,
        )?,
        SessionCommand::Read { id, lines } => show(
            call(
                state_dir,
                "GET",
                &format!("/v2/sessions/{}/read?lines={lines}", safe_id(&id)?),
                None,
            )
            .await?,
        )?,
        SessionCommand::Send {
            id,
            text,
            operation_id,
        } => {
            let operation_id = operation(operation_id);
            show(
                call(
                    state_dir,
                    "POST",
                    &format!("/v2/sessions/{}/send", safe_id(&id)?),
                    Some(json!({"operation_id":operation_id,"text":text})),
                )
                .await?,
            )?;
        }
        SessionCommand::Interrupt { id, operation_id } => {
            let operation_id = operation(operation_id);
            show(
                call(
                    state_dir,
                    "POST",
                    &format!("/v2/sessions/{}/interrupt", safe_id(&id)?),
                    Some(json!({"operation_id":operation_id})),
                )
                .await?,
            )?;
        }
        SessionCommand::Kill { id, operation_id } => {
            let operation_id = operation(operation_id);
            show(
                call(
                    state_dir,
                    "POST",
                    &format!("/v2/sessions/{}/kill", safe_id(&id)?),
                    Some(json!({"operation_id":operation_id})),
                )
                .await?,
            )?;
        }
        SessionCommand::Events { id } => follow_events(state_dir, &id).await?,
        SessionCommand::Acknowledge {
            id,
            operation_id,
            note,
        } => show(
            call(
                state_dir,
                "POST",
                &format!(
                    "/v2/sessions/{}/operations/{}/acknowledge",
                    safe_id(&id)?,
                    safe_id(&operation_id)?
                ),
                Some(json!({"note":note})),
            )
            .await?,
        )?,
    }
    Ok(())
}

fn operation(value: Option<String>) -> String {
    let id = value.unwrap_or_else(|| Uuid::new_v4().to_string());
    eprintln!("operation_id={id}; retain this value when retrying an uncertain response");
    id
}

fn safe_id(id: &str) -> Result<&str> {
    ensure!(
        !id.is_empty()
            && id != "."
            && id != ".."
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)),
        "ID must use letters, numbers, dots, underscores or hyphens"
    );
    Ok(id)
}

fn connection_record(state_dir: &Path) -> Result<Option<ConnectionInfo>> {
    let record = state_dir.join("connection.json");
    if std::fs::symlink_metadata(&record).is_err_and(|error| error.kind() == ErrorKind::NotFound) {
        return Ok(None);
    }
    ensure_private_dir(state_dir).with_context(|| {
        format!(
            "{} is not a private state folder owned by you",
            state_dir.display()
        )
    })?;
    let Some(bytes) = read_owner_only(&record, MAX_CONNECTION_RECORD_BYTES)
        .with_context(|| format!("{} is not a private connection record", record.display()))?
    else {
        return Ok(None);
    };
    let info: ConnectionInfo = serde_json::from_slice(&bytes)?;
    ensure!(
        info.protocol_version == 1 && info.address.ip().is_loopback(),
        "invalid local controller connection file"
    );
    Ok(Some(info))
}

async fn connection(state_dir: &Path) -> Result<ProvenEngine> {
    let info = connection_record(state_dir)?.context(NO_ENGINE)?;
    ProvenEngine::prove(info)
        .await
        .context("the program at the recorded address did not prove it is this Goblins engine, so nothing was sent to it")?
        .context(NO_ENGINE)
}

async fn stop_if_quiet(state_dir: &Path) -> Result<()> {
    let response = connection(state_dir)
        .await?
        .request(
            "POST".parse()?,
            "/v2/engine/stop-if-quiet",
            Duration::from_secs(30),
        )?
        .send()
        .await?;
    let status = response.status();
    let value: Value = response.json().await?;
    if status == reqwest::StatusCode::CONFLICT {
        show(value)?;
        std::process::exit(ENGINE_BUSY_EXIT);
    }
    ensure!(
        status.is_success(),
        "controller refused request ({status}): {value}"
    );
    let mut polled = tokio::time::interval(Duration::from_millis(100));
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            polled.tick().await;
            if StateLock::is_free(state_dir)? {
                return anyhow::Ok(());
            }
        }
    })
    .await
    .context("the engine agreed to stop and is still running after 20 seconds")??;
    let receipt: Uuid = serde_json::from_slice(
        &std::fs::read(state_dir.join("stopped.json"))
            .context("incomplete stop: no drain receipt")?,
    )?;
    ensure!(
        value["stopping"] == json!(receipt),
        "incomplete stop: the engine did not finish draining"
    );
    show(json!({"stopped":true}))
}

async fn call(state_dir: &Path, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
    call_within(state_dir, method, path, body, Duration::from_secs(120)).await
}

async fn call_within(
    state_dir: &Path,
    method: &str,
    path: &str,
    body: Option<Value>,
    limit: Duration,
) -> Result<Value> {
    let mut request = connection(state_dir)
        .await?
        .request(method.parse()?, path, limit)?;
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await?;
    let status = response.status();
    let value: Value = response.json().await?;
    if !status.is_success() {
        bail!("controller refused request ({status}): {value}");
    }
    Ok(value)
}

async fn follow_events(state_dir: &Path, id: &str) -> Result<()> {
    let request = connection(state_dir)
        .await?
        .stream(
            &format!("/v2/sessions/{}/events/stream", safe_id(id)?),
            Duration::from_secs(10),
        )?
        .header("Accept", "text/event-stream");
    let mut response = tokio::time::timeout(Duration::from_secs(30), request.send())
        .await
        .context("event connection timed out")??;
    let status = response.status();
    if !status.is_success() {
        let value: Value = response.json().await?;
        bail!("controller refused event subscription ({status}): {value}");
    }
    ensure!(
        response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|h| h.to_str().ok())
            .is_some_and(|h| h.starts_with("text/event-stream")),
        "controller did not return events"
    );
    let mut parser = EventPrinter::default();
    let mut pending = Vec::new();
    loop {
        tokio::select! {
            signal = tokio::signal::ctrl_c() => { signal?; return Ok(()); }
            chunk = response.chunk() => {
                let Some(chunk) = chunk? else {
                    ensure!(pending.is_empty() && parser.data.is_empty(), "event stream ended in a partial event");
                    return Ok(());
                };
                pending.extend_from_slice(&chunk);
                while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                    ensure!(end <= MAX_EVENT_BYTES, "event line is too large");
                    let line = std::str::from_utf8(&pending[..end]).context("event contains invalid UTF-8")?.trim_end_matches('\r');
                    if let Some(value) = parser.line(line)? {
                        println!("{}", serde_json::to_string(&value)?);
                        std::io::stdout().flush()?;
                    }
                    pending.drain(..=end);
                }
                ensure!(pending.len() <= MAX_EVENT_BYTES, "event line is too large");
            }
        }
    }
}

const MAX_EVENT_BYTES: usize = 2 * 1024 * 1024;
#[derive(Default)]
struct EventPrinter {
    kind: Option<String>,
    data: String,
}
impl EventPrinter {
    fn line(&mut self, line: &str) -> Result<Option<Value>> {
        if line.is_empty() {
            let kind = self.kind.take().unwrap_or_else(|| "message".into());
            if self.data.is_empty() {
                return Ok(None);
            }
            let data = std::mem::take(&mut self.data);
            let data = data.strip_suffix('\n').unwrap_or(&data);
            let value: Value = serde_json::from_str(data).context("event is not JSON")?;
            return Ok(Some(json!({"event":kind,"data":value})));
        }
        if line.starts_with(':') {
            return Ok(None);
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.kind = Some(value.into()),
            "data" => {
                ensure!(
                    self.data.len() + value.len() < MAX_EVENT_BYTES,
                    "event is too large"
                );
                self.data.push_str(value);
                self.data.push('\n');
            }
            _ => {}
        }
        Ok(None)
    }
}

fn show(value: Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Args, connection_record};
    use clap::{CommandFactory, Parser};
    use goblins_core::controller::write_json;
    use serde_json::json;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        path::Path,
    };

    fn write_record(path: &Path) {
        write_json(
            path,
            &json!({"protocol_version": 1, "address": "127.0.0.1:9", "instance": "fixture-instance", "pid": 1}),
        )
        .unwrap();
    }

    fn engine_written(state: &Path) {
        write_record(&state.join("connection.json"));
    }

    fn readable_by_its_group(state: &Path) {
        engine_written(state);
        fs::set_permissions(
            state.join("connection.json"),
            fs::Permissions::from_mode(0o640),
        )
        .unwrap();
    }

    fn linked_elsewhere(state: &Path) {
        write_record(&state.join("elsewhere.json"));
        symlink(state.join("elsewhere.json"), state.join("connection.json")).unwrap();
    }

    fn in_a_folder_others_can_write(state: &Path) {
        engine_written(state);
        fs::set_permissions(state, fs::Permissions::from_mode(0o777)).unwrap();
    }

    fn without_a_record(_: &Path) {}

    #[test]
    fn only_a_private_record_in_a_private_folder_is_trusted() {
        for (case, arrange, is_trusted) in [
            (
                "written by the engine",
                engine_written as fn(&Path),
                Some(true),
            ),
            ("readable by its group", readable_by_its_group, None),
            ("a link to a record elsewhere", linked_elsewhere, None),
            (
                "in a folder others can write",
                in_a_folder_others_can_write,
                None,
            ),
            ("absent", without_a_record, Some(false)),
        ] {
            let root = tempfile::tempdir().unwrap();
            let state = root.path().join("state");
            fs::create_dir(&state).unwrap();
            fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
            arrange(&state);

            let found = connection_record(&state);

            match (found, is_trusted) {
                (Ok(info), Some(is_trusted)) => assert_eq!(info.is_some(), is_trusted, "{case}"),
                (Err(_), None) => {}
                (found, expected) => panic!(
                    "{case}: {:?} expected {expected:?}",
                    found.map(|info| info.is_some())
                ),
            }
        }
        assert!(
            connection_record(Path::new("/nonexistent/goblins-state"))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn complete_cli_has_consistent_arguments() {
        Args::command().debug_assert();
        assert!(
            Args::try_parse_from([
                "goblinsd",
                "chat",
                "send",
                "chat-1",
                "--turn-id",
                "turn-1",
                "--text",
                "one\ntwo"
            ])
            .is_ok()
        );
        assert!(
            Args::try_parse_from([
                "goblinsd",
                "chat",
                "send",
                "chat-1",
                "--turn-id",
                "turn-1",
                "--text",
                "text",
                "--file",
                "prompt.txt"
            ])
            .is_err()
        );
        assert!(
            Args::try_parse_from(["goblinsd", "mcp", "--bridge", "/private/bridge.json"]).is_ok()
        );
        assert!(Args::try_parse_from(["goblinsd", "key", "save", "openrouter"]).is_ok());
        for no_place_for_a_key in [
            vec!["goblinsd", "key", "save"],
            vec![
                "goblinsd",
                "key",
                "save",
                "openrouter",
                "typed-as-an-argument",
            ],
            vec!["goblinsd", "key", "save", "openrouter", "--key", "x"],
            vec!["goblinsd", "key", "save", "openrouter", "--secret", "x"],
        ] {
            assert!(
                Args::try_parse_from(&no_place_for_a_key).is_err(),
                "{no_place_for_a_key:?}"
            );
        }
        assert!(Args::try_parse_from(["goblinsd", "agent", "install", "codex-acp"]).is_ok());
        assert!(Args::try_parse_from(["goblinsd", "agent", "install"]).is_err());
        assert!(
            Args::try_parse_from([
                "goblinsd",
                "task",
                "cleanup",
                "task-1",
                "--discard-ignored",
                "worktree-1"
            ])
            .is_ok()
        );
        assert!(
            Args::try_parse_from(["goblinsd", "internal-harness-run", "/private/launch.json"])
                .is_ok()
        );
        assert!(
            Args::try_parse_from([
                "goblinsd",
                goblins_core::agents::LOGIN_COMMAND,
                "/private/login.json"
            ])
            .is_ok()
        );
    }

    #[test]
    fn state_directory_is_accepted_before_or_after_nested_commands() {
        for argv in [
            vec!["goblinsd", "--state-dir", "/tmp/goblins-cli", "serve"],
            vec!["goblinsd", "serve", "--state-dir", "/tmp/goblins-cli"],
            vec![
                "goblinsd",
                "--state-dir",
                "/tmp/goblins-cli",
                "session",
                "list",
            ],
            vec![
                "goblinsd",
                "session",
                "list",
                "--state-dir",
                "/tmp/goblins-cli",
            ],
        ] {
            let args = Args::try_parse_from(argv).unwrap();
            assert_eq!(
                args.state_dir.as_deref(),
                Some(Path::new("/tmp/goblins-cli"))
            );
        }
    }
}
