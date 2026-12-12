use super::{
    AgentError, AgentService, AgentState, ProgramFinding, Result, async_agent_process,
    program_finding, safe_id,
};
use crate::updates::is_newer;
use serde_json::json;
use std::{path::Path, process::Stdio};

impl AgentService {
    pub async fn update_owner_program(
        &self,
        agent_id: &str,
        operation_id: &str,
        expected: &str,
    ) -> Result<()> {
        safe_id(agent_id)?;
        let _guard = self.mutations.lock().await;
        let request = json!({"version": expected});
        if let Some(outcome) = self
            .recorded(operation_id, agent_id, "program", &request)
            .await?
        {
            return outcome.map(|_| ());
        }
        let (status, _) = self.active(agent_id).await?;
        if status.candidate.is_some() || status.state != AgentState::Ready {
            return Err(AgentError::Conflict(
                "Finish the agent's installation and sign-in first".into(),
            ));
        }
        let reading = self.read_program(agent_id).await?;
        let ProgramFinding::Update {
            offered,
            update_command: Some(command),
            ..
        } = program_finding(&reading, &reading.adapter_version, is_newer)
        else {
            return Err(AgentError::Conflict(
                "No owner program update is available".into(),
            ));
        };
        if offered != expected {
            return Err(AgentError::Conflict(
                "The program offer changed. Check again.".into(),
            ));
        }
        self.begin(operation_id, agent_id, "program", &request)
            .await?;
        let home = self.directory.join(agent_id);
        let result = self
            .chats
            .when_quiet(&home, |active| async move {
                if !active.is_empty() {
                    return Err(AgentError::Conflict(
                        "Finish this agent's work before updating its program".into(),
                    ));
                }
                let ran = self.run_owner_update(&command).await;
                let after = self.read_program(agent_id).await?;
                let probed = self.probe_locked(agent_id).await?;
                ran?;
                if after.installed_version.as_deref() != Some(expected) {
                    return Err(AgentError::Install(
                        "The program did not report the version offered. Check again.".into(),
                    ));
                }
                match probed.state {
                    AgentState::Ready | AgentState::NeedsSignIn => Ok(()),
                    _ => Err(AgentError::Install(
                        "The updated program did not pass its agent check".into(),
                    )),
                }
            })
            .await;
        self.finish(operation_id, result.as_ref().map(|_| request))
            .await?;
        result
    }

    async fn run_owner_update(&self, command: &[String]) -> Result<()> {
        let (name, arguments) = command
            .split_first()
            .ok_or_else(|| AgentError::Invalid("Missing update command".into()))?;
        let executable = if name == "npm" {
            self.config.npm.as_path()
        } else {
            Path::new(name)
        };
        let work = tempfile::tempdir()?;
        let path = std::env::join_paths(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .filter(|folder| folder.is_absolute() && !folder.starts_with(&self.directory)),
        )
        .map_err(|_| AgentError::Install("The update command search path is invalid".into()))?;
        let mut process = async_agent_process(executable);
        process
            .args(arguments)
            .current_dir(work.path())
            .env("PATH", path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let status = tokio::time::timeout(self.config.install_timeout, process.status())
            .await
            .map_err(|_| AgentError::Install("The program update timed out".into()))?
            .map_err(|error| {
                AgentError::Install(format!("The update command could not run: {error}"))
            })?;
        if !status.success() {
            return Err(AgentError::Install(format!(
                "The program update ended with {status}"
            )));
        }
        Ok(())
    }
}
