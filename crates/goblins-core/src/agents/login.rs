use super::Result;
use crate::{
    environment::Delivery,
    harness::{SandboxedCommand, read_private_bytes},
};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Command};

const MAX_LOGIN_DESCRIPTOR: usize = 512 * 1024;
pub const LOGIN_COMMAND: &str = "internal-agent-login";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginLaunch {
    pub sandboxed: SandboxedCommand,
    pub delivered: Delivery,
}

pub async fn login_command(descriptor: &Path) -> Result<Command> {
    let bytes = read_private_bytes(descriptor, MAX_LOGIN_DESCRIPTOR)?;
    std::fs::remove_file(descriptor)?;
    let launch: LoginLaunch = serde_json::from_slice(&bytes)?;
    let owner = launch.delivered.resolve().await?;
    let sandboxed = launch.sandboxed;
    if sandboxed.is_contained {
        return Ok(sandboxed.launcher(&owner.variables())?);
    }
    let mut command = super::agent_process(&sandboxed.executable);
    command.args(&sandboxed.args).envs(&sandboxed.environment);
    owner.apply(&mut command);
    Ok(command)
}
