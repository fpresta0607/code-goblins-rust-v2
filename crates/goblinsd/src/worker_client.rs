use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use clap::Subcommand;
use goblins_core::{
    controller::{Controller, private_dir, write_json},
    resources::ResourceMonitor,
    worker_ledger::{
        EnrollmentTicket, HostSample, WorkerMessage, WorkerUpdate, enrollment_challenge,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

#[derive(Subcommand)]
pub enum WorkerCommand {
    /// Create or inspect the machine's worker identity. Only the public key is printed.
    Identity,
    /// Create a private, single-use invitation on the controller.
    Invite {
        #[arg(long)]
        worker_id: String,
        #[arg(long)]
        public_key: String,
        #[arg(long, required = true)]
        project: Vec<String>,
        #[arg(long, default_value_t = 1)]
        max_jobs: u16,
    },
    /// Pair using the locally stored key and an invitation file.
    Pair {
        #[arg(long)]
        controller: Url,
        #[arg(long)]
        ticket: PathBuf,
    },
    /// Send a signed capacity sample from the worker's execution environment.
    Heartbeat {
        #[arg(long)]
        checkout: PathBuf,
    },
    /// Revoke a worker's grants and retain its uncertain reservations.
    Revoke { worker_id: String },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    controller: String,
    enrollment_id: String,
    sequence: i64,
}

pub async fn run(state_dir: &Path, command: WorkerCommand) -> Result<()> {
    match command {
        WorkerCommand::Invite {
            worker_id,
            public_key,
            project,
            max_jobs,
        } => {
            let value = super::call(
                state_dir,
                "POST",
                "/v2/workers/enrollments",
                Some(json!({
                    "worker_id": worker_id, "public_key": public_key,
                    "project_ids": project, "max_jobs": max_jobs,
                })),
            )
            .await?;
            let ticket: EnrollmentTicket = serde_json::from_value(value)
                .map_err(|_| anyhow::anyhow!("controller returned an invalid enrollment ticket"))?;
            let directory = state_dir.join("worker-invitations");
            private_dir(&directory)?;
            let id = uuid::Uuid::parse_str(&ticket.enrollment_id)?;
            let path = directory.join(format!("{id}.json"));
            write_json(&path, &ticket)?;
            super::show(json!({"ticket_path":path,"expires_at_ms":ticket.expires_at_ms}))?;
        }
        WorkerCommand::Revoke { worker_id } => {
            let id = super::safe_id(&worker_id)?;
            super::show(
                super::call(state_dir, "POST", &format!("/v2/workers/{id}/revoke"), None).await?,
            )?;
        }
        WorkerCommand::Identity => {
            let state = Controller::open(&state_dir.join("worker-client"))?;
            let key = identity(&state.state_dir, true)?;
            super::show(json!({"public_key":hex::encode(key.public_key().as_ref())}))?;
        }
        WorkerCommand::Pair { controller, ticket } => {
            ensure!(
                controller.scheme() == "https"
                    && controller.host_str().is_some()
                    && controller.username().is_empty()
                    && controller.password().is_none()
                    && controller.path() == "/"
                    && controller.query().is_none()
                    && controller.fragment().is_none(),
                "worker controller must be an HTTPS origin"
            );
            let state = Controller::open(&state_dir.join("worker-client"))?;
            let key = identity(&state.state_dir, false)?;
            let ticket: EnrollmentTicket = serde_json::from_slice(&std::fs::read(ticket)?)
                .map_err(|_| anyhow::anyhow!("invalid enrollment ticket"))?;
            let path = state.state_dir.join("binding.json");
            if path.exists() {
                let previous: Binding = serde_json::from_slice(&std::fs::read(&path)?)?;
                ensure!(
                    previous.controller == controller.as_str()
                        && previous.enrollment_id == ticket.enrollment_id,
                    "worker state already belongs to a different enrollment"
                );
            } else {
                write_json(
                    &path,
                    &Binding {
                        controller: controller.to_string(),
                        enrollment_id: ticket.enrollment_id.clone(),
                        sequence: 0,
                    },
                )?;
            }
            let signature = key.sign(&enrollment_challenge(&ticket.enrollment_id, &ticket.code));
            post(&client()?, &controller, "v1/pair", json!({
                "enrollment_id":ticket.enrollment_id,"code":ticket.code,"signature":hex::encode(signature.as_ref()),
            })).await?;
            super::show(json!({"enrollment_id":ticket.enrollment_id,"paired":true}))?;
        }
        WorkerCommand::Heartbeat { checkout } => {
            const MIB: u64 = 1024 * 1024;
            let state = Controller::open(&state_dir.join("worker-client"))?;
            let key = identity(&state.state_dir, false)?;
            let path = state.state_dir.join("binding.json");
            let mut binding: Binding =
                serde_json::from_slice(&std::fs::read(&path).context("pair the worker first")?)?;
            let controller = Url::parse(&binding.controller)?;
            let client = client()?;
            // The controller timestamp precedes the sample, even when host clocks disagree.
            let observed_at_ms: i64 = client
                .get(controller.join("v1/clock")?)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let snapshot = ResourceMonitor::new().snapshot(&checkout);
            let sample = HostSample {
                observed_at_ms,
                free_memory_mib: (snapshot
                    .available_memory_bytes
                    .context("worker memory unavailable")?
                    / MIB)
                    .min(u64::from(u32::MAX)) as u32,
                free_disk_mib: (snapshot
                    .disk_available_bytes
                    .context("worker checkout disk space unavailable")?
                    / MIB)
                    .min(u64::from(u32::MAX)) as u32,
                free_cpu_slots: snapshot
                    .logical_cpus
                    .context("worker CPU capacity unavailable")?
                    .min(u32::from(u16::MAX)) as u16,
            };
            binding.sequence = binding
                .sequence
                .checked_add(1)
                .context("worker sequence exhausted")?;
            let message = WorkerMessage {
                enrollment_id: binding.enrollment_id.clone(),
                sequence: binding.sequence,
                update: WorkerUpdate::Heartbeat(sample),
            };
            let signature = key.sign(&message.signing_bytes()?);
            // Save the sequence before sending so a restart cannot reuse it.
            write_json(&path, &binding)?;
            post(
                &client,
                &controller,
                "v1/update",
                json!({
                    "message":message,"signature":hex::encode(signature.as_ref()),
                }),
            )
            .await?;
            super::show(json!({"enrollment_id":binding.enrollment_id,"heartbeat":true}))?;
        }
    }
    Ok(())
}

fn identity(directory: &Path, should_create: bool) -> Result<Ed25519KeyPair> {
    let path = directory.join("identity.json");
    if should_create && !path.exists() {
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow::anyhow!("generate worker signing key"))?;
        write_json(&path, &hex::encode(key.as_ref()))?;
    }
    let encoded: String =
        serde_json::from_slice(&std::fs::read(path).context("create the worker identity first")?)
            .map_err(|_| anyhow::anyhow!("invalid worker identity file"))?;
    let decoded =
        hex::decode(encoded).map_err(|_| anyhow::anyhow!("invalid worker identity encoding"))?;
    Ed25519KeyPair::from_pkcs8(&decoded).map_err(|_| anyhow::anyhow!("load worker signing key"))
}

fn client() -> Result<reqwest_registry::Client> {
    Ok(reqwest_registry::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest_registry::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?)
}

async fn post(
    client: &reqwest_registry::Client,
    controller: &Url,
    route: &str,
    body: Value,
) -> Result<()> {
    let status = client
        .post(controller.join(route)?)
        .json(&body)
        .send()
        .await?
        .status();
    if status != reqwest_registry::StatusCode::NO_CONTENT {
        bail!("worker gateway rejected {route} ({status})");
    }
    Ok(())
}
