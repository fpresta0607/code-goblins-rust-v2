use super::{
    AgentError, AgentService, FIRST_ACCOUNT, InstallRecord, InstalledAgent, Result,
    async_agent_process, install, safe_id,
};
use crate::{
    auto_update::Activity,
    harness::{AgentRun, agent_home},
};
use futures_util::future::join_all;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
    process::Stdio,
    time::Duration,
};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

pub(super) const AGENT_PROGRAMS: &str = include_str!("../../catalog/agent-programs.json");
pub const PACKAGE_REGISTRY_URL: &str = "https://registry.npmjs.org";
const MAX_PACKAGE_DOCUMENT: u64 = 1024 * 1024;
const PACKAGE_TIMEOUT: Duration = Duration::from_secs(15);
const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
const KEPT_OUTPUT: u64 = 4 * 1024;
const MAX_ARGUMENTS: usize = 16;
const MAX_VERSION: usize = 64;
const NOT_LISTED: &str = "Goblins has no record of the program this agent's adapter drives, so its version is not checked";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ProgramSpec {
    Adapter {
        name: String,
    },
    Bundled {
        name: String,
        program: String,
        version_arguments: Vec<String>,
        package: Option<String>,
    },
    Package {
        name: String,
        package: String,
    },
    Owner {
        name: String,
        program: String,
        version_arguments: Vec<String>,
        package: Option<String>,
        update_command: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramSource {
    Adapter,
    Bundled,
    Package,
    Owner,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProgram {
    pub agent_id: String,
    pub name: Option<String>,
    pub source: ProgramSource,
    pub adapter_version: String,
    pub installed_version: Option<String>,
    pub installed_unread: Option<String>,
    pub offered_version: Option<String>,
    pub offered_unread: Option<String>,
    pub update_command: Option<Vec<String>>,
    pub read_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramReading {
    pub agent_id: String,
    pub program: std::result::Result<AgentProgram, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramFinding {
    SameAsAdapter,
    Current,
    Update {
        installed: String,
        offered: String,
        update_command: Option<Vec<String>>,
    },
    Unchecked(String),
}

impl ProgramSpec {
    fn name(&self) -> &str {
        match self {
            Self::Adapter { name }
            | Self::Bundled { name, .. }
            | Self::Package { name, .. }
            | Self::Owner { name, .. } => name,
        }
    }

    fn source(&self) -> ProgramSource {
        match self {
            Self::Adapter { .. } => ProgramSource::Adapter,
            Self::Bundled { .. } => ProgramSource::Bundled,
            Self::Package { .. } => ProgramSource::Package,
            Self::Owner { .. } => ProgramSource::Owner,
        }
    }

    fn package(&self) -> Option<&str> {
        match self {
            Self::Adapter { .. } => None,
            Self::Package { package, .. } => Some(package),
            Self::Bundled { package, .. } | Self::Owner { package, .. } => package.as_deref(),
        }
    }

    fn validate(&self, agent_id: &str) -> Result<()> {
        let invalid = |reason: &str| {
            AgentError::Invalid(format!("the agent program catalog, {agent_id}: {reason}"))
        };
        safe_id(agent_id)?;
        if self.name().trim().is_empty() || self.name().len() > 64 {
            return Err(invalid("a program is named in 1-64 characters"));
        }
        if self
            .package()
            .is_some_and(|package| !install::npm_name(package))
        {
            return Err(invalid("its package is not a registry package name"));
        }
        let words = |list: &[String]| {
            list.len() <= MAX_ARGUMENTS
                && list
                    .iter()
                    .all(|word| !word.is_empty() && word.len() <= 256 && !word.contains('\0'))
        };
        match self {
            Self::Adapter { .. } | Self::Package { .. } => Ok(()),
            Self::Bundled {
                program,
                version_arguments,
                ..
            } => {
                if install::inside(program).is_none() {
                    return Err(invalid(
                        "its program is not a path inside the adapter's folder",
                    ));
                }
                if !words(version_arguments) {
                    return Err(invalid("its version arguments are not plain words"));
                }
                Ok(())
            }
            Self::Owner {
                program,
                version_arguments,
                update_command,
                ..
            } => {
                let plain = !program.is_empty()
                    && program.len() <= 64
                    && program
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
                    && !program.starts_with('.');
                if !plain {
                    return Err(invalid("its program is not one plain program name"));
                }
                if !words(version_arguments) {
                    return Err(invalid("its version arguments are not plain words"));
                }
                if update_command.is_empty() || !words(update_command) {
                    return Err(invalid("its update command is not a list of plain words"));
                }
                Ok(())
            }
        }
    }
}

pub(super) fn catalog(document: &str) -> Result<BTreeMap<String, ProgramSpec>> {
    let programs: BTreeMap<String, ProgramSpec> = serde_json::from_str(document)
        .map_err(|error| AgentError::Invalid(format!("the agent program catalog: {error}")))?;
    for (agent_id, spec) in &programs {
        spec.validate(agent_id)?;
    }
    Ok(programs)
}

fn plain_version(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let is_version = !text.is_empty()
        && text.len() <= MAX_VERSION
        && text.as_bytes()[0].is_ascii_digit()
        && text.contains('.')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(&byte));
    is_version.then(|| text.to_owned())
}

pub(super) fn first_version(printed: &str) -> Option<String> {
    printed
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| "()[],;:'\"".contains(c)))
        .find_map(plain_version)
}

pub(super) fn package_version(folder: &Path, package: &str) -> std::result::Result<String, String> {
    if !install::npm_name(package) {
        return Err(format!("{package} is not a registry package name"));
    }
    let manifest = folder
        .join("node_modules")
        .join(package)
        .join("package.json");
    let mut bytes = Vec::new();
    std::fs::File::open(&manifest)
        .map_err(|_| format!("the adapter's folder holds no {package}"))?
        .take(MAX_PACKAGE_DOCUMENT)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{package}'s package.json could not be read: {error}"))?;
    offered_in(&bytes).ok_or_else(|| format!("{package}'s package.json names no version"))
}

pub(super) fn offered_in(document: &[u8]) -> Option<String> {
    let document: serde_json::Value = serde_json::from_slice(document).ok()?;
    plain_version(document["version"].as_str()?)
}

pub(super) async fn run_version(
    mut command: tokio::process::Command,
    limit: Duration,
) -> std::result::Result<String, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => "the program was not found".to_owned(),
        _ => format!("the program could not be started: {error}"),
    })?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err("the program's output could not be read".into());
    };
    let finished = tokio::time::timeout(limit, async {
        let (mut printed, mut complained) = (Vec::new(), Vec::new());
        let (mut stdout, mut stderr) = (stdout.take(KEPT_OUTPUT), stderr.take(KEPT_OUTPUT));
        let (out, err, status) = tokio::join!(
            stdout.read_to_end(&mut printed),
            stderr.read_to_end(&mut complained),
            child.wait()
        );
        out?;
        err?;
        Ok::<_, std::io::Error>((status?, printed, complained))
    })
    .await;
    let (status, printed, complained) = match finished {
        Ok(Ok(finished)) => finished,
        Ok(Err(error)) => return Err(format!("the program's output could not be read: {error}")),
        Err(_) => {
            return Err(format!(
                "the program did not answer within {} seconds",
                limit.as_secs()
            ));
        }
    };
    let printed = String::from_utf8_lossy(&printed);
    let complained = String::from_utf8_lossy(&complained);
    if !status.success() {
        return Err(format!(
            "the program ended with {status}: {}",
            super::failure::plain(complained.trim())
        ));
    }
    first_version(&printed)
        .or_else(|| first_version(&complained))
        .ok_or_else(|| "the program printed no version".into())
}

pub fn program_finding(
    program: &AgentProgram,
    adapter_version: &str,
    is_newer: impl Fn(&str, &str) -> Option<bool>,
) -> ProgramFinding {
    if program.source == ProgramSource::Adapter {
        return ProgramFinding::SameAsAdapter;
    }
    if program.adapter_version != adapter_version {
        return ProgramFinding::Unchecked(format!(
            "the program was last read beside adapter {}, and the adapter is now {adapter_version}",
            program.adapter_version
        ));
    }
    let Some(installed) = &program.installed_version else {
        return ProgramFinding::Unchecked(
            program
                .installed_unread
                .clone()
                .unwrap_or_else(|| NOT_LISTED.to_owned()),
        );
    };
    let Some(offered) = &program.offered_version else {
        return ProgramFinding::Unchecked(
            program
                .offered_unread
                .clone()
                .unwrap_or_else(|| "nothing reports the version on offer".to_owned()),
        );
    };
    if installed == offered {
        return ProgramFinding::Current;
    }
    match is_newer(offered, installed) {
        Some(true) => ProgramFinding::Update {
            installed: installed.clone(),
            offered: offered.clone(),
            update_command: program.update_command.clone(),
        },
        Some(false) => ProgramFinding::Unchecked(format!(
            "{offered} is on offer, which is not newer than the installed {installed}"
        )),
        None => ProgramFinding::Unchecked(format!(
            "the installed {installed} and the {offered} on offer could not be compared"
        )),
    }
}

#[cfg(unix)]
fn place_program(source: &Path, version: &str) -> Result<()> {
    super::safe_version(version)?;
    let parent = source
        .parent()
        .ok_or_else(|| AgentError::Install("missing program folder".into()))?;
    let name = source
        .file_name()
        .ok_or_else(|| AgentError::Install("missing program name".into()))?;
    let versions = Path::new(".goblins-programs");
    let destination = versions.join(version);
    let root = parent.join(versions);
    crate::controller::private_dir(&root)?;
    std::fs::create_dir(parent.join(&destination))?;
    let target = destination.join(name);
    std::fs::rename(source, parent.join(&target))?;
    std::os::unix::fs::symlink(target, source)?;
    Ok(())
}

impl AgentService {
    #[cfg(unix)]
    pub(super) async fn place_starter(&self, record: &InstallRecord) -> Result<()> {
        let Some(spec) = self.programs.get(&record.agent_id) else {
            return Ok(());
        };
        let source = match spec {
            ProgramSpec::Package { package, .. } => {
                record.directory.join("node_modules").join(package)
            }
            ProgramSpec::Bundled { program, .. } => record.directory.join(
                install::inside(program)
                    .ok_or_else(|| AgentError::Install("invalid bundled program path".into()))?,
            ),
            _ => return Ok(()),
        };
        if !source.try_exists()? {
            return Ok(());
        }
        if source.canonicalize()? != source {
            return Err(AgentError::Install(
                "the starter program path contains a link".into(),
            ));
        }
        let version = match spec {
            ProgramSpec::Package { package, .. } => package_version(&record.directory, package),
            ProgramSpec::Bundled {
                version_arguments, ..
            } => {
                self.reported_version(record, &source, version_arguments)
                    .await
            }
            _ => unreachable!(),
        }
        .map_err(AgentError::Install)?;
        place_program(&source, &version)
    }

    pub async fn read_program(&self, agent_id: &str) -> Result<AgentProgram> {
        safe_id(agent_id)?;
        let (_, record) = self.active(agent_id).await?;
        let read_at_ms = self.store.now_ms();
        let Some(spec) = self.programs.get(agent_id) else {
            let program = AgentProgram {
                agent_id: agent_id.to_owned(),
                name: None,
                source: ProgramSource::Unknown,
                adapter_version: record.version.clone(),
                installed_version: None,
                installed_unread: Some(NOT_LISTED.to_owned()),
                offered_version: None,
                offered_unread: Some(NOT_LISTED.to_owned()),
                update_command: None,
                read_at_ms,
            };
            self.save_program(&program).await?;
            return Ok(program);
        };
        let installed = match spec {
            ProgramSpec::Adapter { .. } => Ok(record.version.clone()),
            ProgramSpec::Package { package, .. } => package_version(&record.directory, package),
            ProgramSpec::Bundled {
                program,
                version_arguments,
                ..
            } => match install::inside(program) {
                Some(relative) => {
                    self.reported_version(
                        &record,
                        &record.directory.join(relative),
                        version_arguments,
                    )
                    .await
                }
                None => Err("the program is not inside the adapter's folder".into()),
            },
            ProgramSpec::Owner {
                program,
                version_arguments,
                ..
            } => {
                self.reported_version(&record, Path::new(program), version_arguments)
                    .await
            }
        };
        let offered = match (spec, spec.package()) {
            (ProgramSpec::Adapter { .. }, _) => Ok(record.version.clone()),
            (_, Some(package)) => self.offered_version(package).await,
            (_, None) => Err(
                "no package registry lists this program, so nothing reports the version on offer"
                    .into(),
            ),
        };
        let program = AgentProgram {
            agent_id: agent_id.to_owned(),
            name: Some(spec.name().to_owned()),
            source: spec.source(),
            adapter_version: record.version.clone(),
            installed_unread: installed.as_ref().err().cloned(),
            installed_version: installed.ok(),
            offered_unread: offered.as_ref().err().cloned(),
            offered_version: offered.ok(),
            update_command: match spec {
                ProgramSpec::Owner { update_command, .. } => Some(update_command.clone()),
                _ => None,
            },
            read_at_ms,
        };
        self.save_program(&program).await?;
        Ok(program)
    }

    pub async fn read_programs(&self, agents: &[InstalledAgent]) -> Vec<ProgramReading> {
        let stored = self.programs().await.unwrap_or_default();
        join_all(agents.iter().map(|agent| async {
            let program = match self.kept_program(agent, &stored) {
                Some(program) => Ok(program.clone()),
                None => self.read_cold(agent).await,
            };
            ProgramReading {
                agent_id: agent.id.clone(),
                program,
            }
        }))
        .await
    }

    fn kept_program<'a>(
        &self,
        agent: &InstalledAgent,
        stored: &'a [AgentProgram],
    ) -> Option<&'a AgentProgram> {
        let now_ms = self.store.now_ms();
        let max_age_ms =
            i64::try_from(self.config.registry_max_age.as_millis()).unwrap_or(i64::MAX);
        stored.iter().find(|program| {
            program.agent_id == agent.id
                && program.adapter_version == agent.version
                && (0..max_age_ms).contains(&now_ms.saturating_sub(program.read_at_ms))
        })
    }

    async fn read_cold(&self, agent: &InstalledAgent) -> std::result::Result<AgentProgram, String> {
        let one_at_a_time = self
            .program_reads
            .lock()
            .await
            .entry(agent.id.clone())
            .or_default()
            .clone();
        let _reading = one_at_a_time.lock().await;
        let stored = self.programs().await.unwrap_or_default();
        if let Some(program) = self.kept_program(agent, &stored) {
            return Ok(program.clone());
        }
        self.read_program(&agent.id)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn programs(&self) -> Result<Vec<AgentProgram>> {
        Ok(self
            .store
            .call(|connection, _| {
                let mut statement =
                    connection.prepare("SELECT record FROM agent_programs_v1 ORDER BY agent_id")?;
                let rows = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows.iter()
                    .map(|row| Ok(serde_json::from_str(row)?))
                    .collect()
            })
            .await?)
    }

    pub async fn activity(&self) -> Result<Activity> {
        let mut agents_in_a_turn = BTreeSet::new();
        for status in self.statuses().await? {
            let home = self.directory.join(&status.id);
            let active = self
                .chats
                .when_quiet(&home, |active| async move { Ok::<_, AgentError>(active) })
                .await?;
            if !active.is_empty() {
                agents_in_a_turn.insert(status.id);
            }
        }
        Ok(Activity { agents_in_a_turn })
    }

    async fn save_program(&self, program: &AgentProgram) -> Result<()> {
        let encoded = serde_json::to_string(program)?;
        let agent_id = program.agent_id.clone();
        Ok(self
            .store
            .call(move |connection, _| {
                connection.execute(
                    "INSERT INTO agent_programs_v1(agent_id,record) VALUES(?1,?2)
                     ON CONFLICT(agent_id) DO UPDATE SET record=excluded.record",
                    params![agent_id, encoded],
                )?;
                Ok(())
            })
            .await?)
    }

    async fn offered_version(&self, package: &str) -> std::result::Result<String, String> {
        let url = format!(
            "{}/{package}/latest",
            self.config.package_registry_url.trim_end_matches('/')
        );
        let file = self.directory.join(format!(".registry-{}", Uuid::new_v4()));
        let fetched = tokio::time::timeout(
            PACKAGE_TIMEOUT,
            self.config.fetch.fetch(&url, &file, MAX_PACKAGE_DOCUMENT),
        )
        .await;
        let document = match fetched {
            Ok(Ok(())) => std::fs::read(&file).map_err(|error| error.to_string()),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err(format!(
                "it did not answer within {} seconds",
                PACKAGE_TIMEOUT.as_secs()
            )),
        };
        let _ = std::fs::remove_file(&file);
        let document =
            document.map_err(|error| format!("the package registry was not read: {error}"))?;
        offered_in(&document)
            .ok_or_else(|| format!("the package registry names no version of {package}"))
    }

    async fn reported_version(
        &self,
        record: &InstallRecord,
        program: &Path,
        arguments: &[String],
    ) -> std::result::Result<String, String> {
        self.sandboxed().map_err(|error| error.to_string())?;
        let mounts = self
            .chats
            .tool_mounts()
            .await
            .map_err(|error| error.to_string())?;
        let launch = self
            .chats
            .sandbox()
            .agent_launch(
                &self.directory,
                self.chats.wrapper_program(),
                &mounts,
                AgentRun {
                    is_terminal: false,
                    agent: &record.agent_id,
                    account: FIRST_ACCOUNT,
                    version: &record.directory,
                    program,
                    arguments,
                    environment: &BTreeMap::new(),
                },
            )
            .map_err(|error| error.to_string())?;
        let mut command = if launch.is_contained {
            tokio::process::Command::from(launch.launcher(&[]).map_err(|error| error.to_string())?)
        } else {
            let mut command = async_agent_process(&launch.executable);
            command.args(&launch.args).envs(&launch.environment);
            command
        };
        command.current_dir(agent_home(&self.directory, &record.agent_id, FIRST_ACCOUNT));
        run_version(command, VERSION_TIMEOUT).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(offered: &str, installed: &str) -> Option<bool> {
        let parts = |text: &str| {
            text.split('.')
                .map(|part| part.parse::<u64>().ok())
                .collect::<Option<Vec<u64>>>()
        };
        Some(parts(offered)? > parts(installed)?)
    }

    fn program(
        source: ProgramSource,
        installed: Option<&str>,
        offered: Option<&str>,
    ) -> AgentProgram {
        AgentProgram {
            agent_id: "codex-acp".into(),
            name: Some("Codex".into()),
            source,
            adapter_version: "2.13.0".into(),
            installed_version: installed.map(str::to_owned),
            installed_unread: installed.is_none().then(|| "not read".to_owned()),
            offered_version: offered.map(str::to_owned),
            offered_unread: offered.is_none().then(|| "offline".to_owned()),
            update_command: None,
            read_at_ms: 1,
        }
    }

    #[test]
    fn the_shipped_catalog_reads_and_names_every_starter_agent() {
        let programs = catalog(AGENT_PROGRAMS).unwrap();
        let seeded: Vec<String> = crate::integrations::seeded_agents()
            .unwrap()
            .into_iter()
            .map(|agent| agent.id)
            .collect();

        for agent_id in &seeded {
            assert!(programs.contains_key(agent_id), "{agent_id}");
        }
        for (agent_id, spec) in &programs {
            if let ProgramSpec::Owner { update_command, .. } = spec {
                assert!(!update_command.is_empty(), "{agent_id}");
            }
        }
    }

    #[test]
    fn a_catalog_entry_outside_the_rules_is_refused() {
        for (case, document) in [
            (
                "an unknown kind",
                r#"{"a": {"kind": "guessed", "name": "A"}}"#,
            ),
            (
                "an unknown field",
                r#"{"a": {"kind": "adapter", "name": "A", "version": "1.0.0"}}"#,
            ),
            (
                "an empty name",
                r#"{"a": {"kind": "adapter", "name": " "}}"#,
            ),
            (
                "a bad agent id",
                r#"{"../a": {"kind": "adapter", "name": "A"}}"#,
            ),
            (
                "a bad package",
                r#"{"a": {"kind": "package", "name": "A", "package": "Not/A/Package"}}"#,
            ),
            (
                "a program outside the folder",
                r#"{"a": {"kind": "bundled", "name": "A", "program": "../claude", "version_arguments": ["--version"], "package": null}}"#,
            ),
            (
                "an owner program with a path",
                r#"{"a": {"kind": "owner", "name": "A", "program": "/usr/bin/pi", "version_arguments": ["--version"], "package": null, "update_command": ["pi", "update"]}}"#,
            ),
            (
                "no update command",
                r#"{"a": {"kind": "owner", "name": "A", "program": "pi", "version_arguments": ["--version"], "package": null, "update_command": []}}"#,
            ),
        ] {
            assert!(catalog(document).is_err(), "{case}");
        }
    }

    #[test]
    fn a_version_is_the_first_word_that_reads_as_one() {
        for (printed, expected) in [
            ("2.1.337 (Claude Code)", Some("2.1.337")),
            ("v1.9.1\n", Some("1.9.1")),
            ("codex-cli 0.172.0", Some("0.172.0")),
            ("pi version (1.0.0-beta.2)", Some("1.0.0-beta.2")),
            ("no version here", None),
            ("build 42", None),
            ("", None),
        ] {
            assert_eq!(first_version(printed).as_deref(), expected, "{printed}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_keeps_its_own_version_and_cannot_replace_an_existing_folder() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("cli");
        std::fs::write(&file, "first").unwrap();
        assert!(place_program(&file, "../elsewhere").is_err());
        place_program(&file, "2.4.1-3").unwrap();
        let retained = folder.path().join(".goblins-programs/2.4.1-3/cli");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "first");
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, "second").unwrap();
        assert!(place_program(&file, "2.4.1-3").is_err());
        assert_eq!(std::fs::read_to_string(&retained).unwrap(), "first");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
        place_program(&file, "2.4.1-4").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
        assert_eq!(std::fs::read_to_string(&retained).unwrap(), "first");
    }

    #[test]
    fn the_installed_version_comes_from_the_package_in_the_adapters_folder() {
        let folder = tempfile::tempdir().unwrap();
        let package = folder.path().join("node_modules/@openai/codex");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("package.json"),
            r#"{"name": "@openai/codex", "version": "0.172.0"}"#,
        )
        .unwrap();

        assert_eq!(
            package_version(folder.path(), "@openai/codex").as_deref(),
            Ok("0.172.0")
        );
        assert!(package_version(folder.path(), "@openai/other").is_err());
        assert!(package_version(folder.path(), "../../etc").is_err());
    }

    #[test]
    fn the_offered_version_is_the_registry_documents_own() {
        assert_eq!(
            offered_in(br#"{"name": "pi", "version": "1.9.1"}"#).as_deref(),
            Some("1.9.1")
        );
        for document in [&br#"{"version": "latest"}"#[..], b"{}", b"not json"] {
            assert_eq!(offered_in(document), None);
        }
    }

    async fn script_version(body: &str) -> std::result::Result<String, String> {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("program");
        crate::support::write_executable(&script, format!("#!/bin/sh\n{body}\n"), "700");
        run_version(async_agent_process(&script), Duration::from_secs(2)).await
    }

    #[tokio::test]
    async fn a_version_command_is_read_from_its_output_and_a_failure_says_why() {
        assert_eq!(
            script_version("echo 'v1.9.1'").await.as_deref(),
            Ok("1.9.1")
        );
        assert_eq!(
            script_version("echo 'pi 2.0.0' >&2").await.as_deref(),
            Ok("2.0.0")
        );
        let failed = script_version("echo 'no config' >&2; exit 3")
            .await
            .unwrap_err();
        assert!(failed.contains("no config"), "{failed}");
        let silent = script_version("echo ready").await.unwrap_err();
        assert!(silent.contains("no version"), "{silent}");
        let hung = script_version("exec sleep 30").await.unwrap_err();
        assert!(hung.contains("did not answer"), "{hung}");
        let missing = run_version(
            async_agent_process("/nonexistent/goblins-program"),
            Duration::from_secs(2),
        )
        .await
        .unwrap_err();
        assert!(missing.contains("not found"), "{missing}");
    }

    #[test]
    fn a_current_adapter_never_makes_its_program_current() {
        let behind = program(ProgramSource::Package, Some("0.172.0"), Some("0.177.1"));
        let unread = program(ProgramSource::Owner, None, Some("1.9.1"));
        let offline = program(ProgramSource::Bundled, Some("2.1.337"), None);
        let unknown = program(ProgramSource::Unknown, None, None);

        assert_eq!(
            program_finding(&behind, "2.13.0", numbered),
            ProgramFinding::Update {
                installed: "0.172.0".into(),
                offered: "0.177.1".into(),
                update_command: None,
            }
        );
        for unchecked in [&unread, &offline, &unknown] {
            assert!(
                matches!(
                    program_finding(unchecked, "2.13.0", numbered),
                    ProgramFinding::Unchecked(_)
                ),
                "{unchecked:?}"
            );
        }
    }

    #[test]
    fn only_an_adapter_that_is_its_own_program_follows_the_adapter() {
        let same = program(ProgramSource::Adapter, Some("0.72.1"), Some("0.72.1"));
        let equal = program(ProgramSource::Package, Some("0.177.1"), Some("0.177.1"));

        assert_eq!(
            program_finding(&same, "2.13.0", numbered),
            ProgramFinding::SameAsAdapter
        );
        assert_eq!(
            program_finding(&equal, "2.13.0", numbered),
            ProgramFinding::Current
        );
    }

    #[test]
    fn a_reading_from_another_adapter_version_or_an_older_offer_is_unchecked() {
        let behind = program(ProgramSource::Package, Some("0.172.0"), Some("0.177.1"));
        let older = program(ProgramSource::Package, Some("0.177.1"), Some("0.172.0"));
        let unreadable = program(ProgramSource::Package, Some("0.177.1"), Some("0.178.0-rc"));

        let moved = program_finding(&behind, "2.14.0", numbered);

        assert!(
            matches!(&moved, ProgramFinding::Unchecked(reason) if reason.contains("2.14.0")),
            "{moved:?}"
        );
        for unchecked in [&older, &unreadable] {
            assert!(matches!(
                program_finding(unchecked, "2.13.0", numbered),
                ProgramFinding::Unchecked(_)
            ));
        }
    }

    #[test]
    fn an_owner_installed_program_carries_its_own_update_command() {
        let mut owned = program(ProgramSource::Owner, Some("1.8.0"), Some("1.9.1"));
        owned.update_command = Some(vec!["npm".into(), "install".into()]);

        let finding = program_finding(&owned, "2.13.0", numbered);

        assert!(
            matches!(&finding, ProgramFinding::Update { update_command: Some(command), .. } if command[0] == "npm"),
            "{finding:?}"
        );
    }
}
