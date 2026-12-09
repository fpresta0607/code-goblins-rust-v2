use super::Result;
use crate::{environment::Delivery, harness::read_private_bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

const MAX_LOGIN_DESCRIPTOR: usize = 512 * 1024;
pub const LOGIN_COMMAND: &str = "internal-agent-login";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginLaunch {
    pub is_contained: bool,
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub delivered: Delivery,
}

pub async fn login_command(descriptor: &Path) -> Result<Command> {
    let bytes = read_private_bytes(descriptor, MAX_LOGIN_DESCRIPTOR)?;
    std::fs::remove_file(descriptor)?;
    let launch: LoginLaunch = serde_json::from_slice(&bytes)?;
    let owner = launch.delivered.resolve().await?;
    let mut command = super::agent_process(&launch.program);
    if launch.is_contained {
        crate::harness::leave_interrupts_to_the_program(&mut command);
    }
    command.args(&launch.arguments).envs(&launch.environment);
    owner.apply(&mut command);
    Ok(command)
}
