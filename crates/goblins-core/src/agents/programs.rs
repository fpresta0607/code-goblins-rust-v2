use super::{AgentStatus, InstallRecord, InstallState, life};
use crate::state::{StateError, StateStore};
use rusqlite::{OptionalExtension, params};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone)]
pub(crate) struct CurrentProgram {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub replaced_environment: BTreeMap<String, String>,
}

fn agent_and_version(agents: &Path, program: &Path) -> Option<(String, String)> {
    let mut parts = program.strip_prefix(agents).ok()?.components();
    match (parts.next()?, parts.next()?) {
        (Component::Normal(agent), Component::Normal(version)) => {
            Some((agent.to_str()?.to_owned(), version.to_str()?.to_owned()))
        }
        _ => None,
    }
}

struct Versions {
    current: InstallRecord,
    created: InstallRecord,
    last: InstallRecord,
}

async fn versions(
    store: &StateStore,
    agent_id: String,
    created: String,
    last: String,
) -> Result<Option<Versions>, StateError> {
    store
        .call(move |connection, _| {
            let status: Option<String> = connection
                .query_row(
                    "SELECT record FROM agent_status WHERE agent_id=?1",
                    [&agent_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(status) = status else {
                return Ok(None);
            };
            let status: AgentStatus = serde_json::from_str(&status)?;
            let Some(current) = life::catalog_version(&status).map(str::to_owned) else {
                return Ok(None);
            };
            let record = |version: &str| -> Result<Option<InstallRecord>, StateError> {
                let stored: Option<String> = connection
                    .query_row(
                        "SELECT record FROM agent_installs WHERE agent_id=?1 AND version=?2",
                        params![agent_id, version],
                        |row| row.get(0),
                    )
                    .optional()?;
                Ok(stored
                    .map(|stored| serde_json::from_str(&stored))
                    .transpose()?)
            };
            Ok(
                match (record(&current)?, record(&created)?, record(&last)?) {
                    (Some(current), Some(created), Some(last)) => Some(Versions {
                        current,
                        created,
                        last,
                    }),
                    _ => None,
                },
            )
        })
        .await
}

pub(crate) async fn installed_folder(
    store: &StateStore,
    agents: &Path,
    program: &Path,
) -> Result<Option<PathBuf>, StateError> {
    let Some((agent_id, version)) = agent_and_version(agents, program) else {
        return Ok(None);
    };
    let program = program.to_owned();
    store
        .call(move |connection, _| {
            let stored: Option<String> = connection
                .query_row(
                    "SELECT record FROM agent_installs WHERE agent_id=?1 AND version=?2",
                    params![agent_id, version],
                    |row| row.get(0),
                )
                .optional()?;
            let record: Option<InstallRecord> = stored
                .map(|stored| serde_json::from_str(&stored))
                .transpose()?;
            Ok(record
                .filter(|record| {
                    record.state == InstallState::Installed
                        && program.starts_with(&record.directory)
                })
                .map(|record| record.directory))
        })
        .await
}

pub(crate) async fn current_program(
    store: &StateStore,
    agents: &Path,
    created_with: &Path,
    last_ran: &Path,
    resuming: bool,
) -> Result<Option<CurrentProgram>, StateError> {
    let Some((agent_id, created)) = agent_and_version(agents, created_with) else {
        return Ok(None);
    };
    let last = agent_and_version(agents, last_ran)
        .filter(|(agent, _)| *agent == agent_id)
        .map_or_else(|| created.clone(), |(_, version)| version);
    let Some(Versions {
        current,
        created,
        last,
    }) = versions(store, agent_id, created, last).await?
    else {
        return Ok(None);
    };
    let carries_the_session = current
        .report
        .as_ref()
        .is_some_and(|report| report.capabilities.load_session);
    let run = if resuming && current.version != last.version && !carries_the_session {
        last
    } else {
        current
    };
    let Some(executable) = run
        .program
        .clone()
        .filter(|_| run.state == InstallState::Installed && run.version != created.version)
    else {
        return Ok(None);
    };
    Ok(Some(CurrentProgram {
        executable,
        arguments: run.arguments,
        environment: run.environment,
        replaced_environment: created.environment,
    }))
}
