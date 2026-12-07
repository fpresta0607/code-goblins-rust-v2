//! Owner-configured SSH terminals. These are not autonomous execution hosts.
//! The operating system owns credentials and host trust; Herdr owns the
//! terminal process; SessionService owns admission and recovery.
use crate::{
    projects::{ProjectService, validate_id},
    resources::ResourceRequest,
    session::{SessionError, SessionRecord, SessionService, SessionStartRequest},
    state::{StateError, StateStore},
};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{net::IpAddr, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;
use uuid::Uuid;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ssh_hosts_v1(
    project_id TEXT NOT NULL REFERENCES projects_v1(id),
    id TEXT NOT NULL,
    profile TEXT NOT NULL CHECK(json_valid(profile)),
    enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
    PRIMARY KEY(project_id,id)
);
CREATE TABLE IF NOT EXISTS ssh_attempts_v1(
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    host_id TEXT NOT NULL,
    request TEXT NOT NULL CHECK(json_valid(request)),
    created_at_ms INTEGER NOT NULL,
    FOREIGN KEY(project_id,host_id) REFERENCES ssh_hosts_v1(project_id,id)
);
CREATE INDEX IF NOT EXISTS ssh_attempts_host_v1
ON ssh_attempts_v1(project_id,host_id,created_at_ms DESC);
CREATE TRIGGER IF NOT EXISTS ssh_attempt_no_update_v1 BEFORE UPDATE ON ssh_attempts_v1
BEGIN SELECT RAISE(ABORT,'SSH attempt identity is immutable'); END;
CREATE TRIGGER IF NOT EXISTS ssh_attempt_no_delete_v1 BEFORE DELETE ON ssh_attempts_v1
BEGIN SELECT RAISE(ABORT,'SSH attempt history is retained'); END;
";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SshProfile {
    pub id: String,
    pub label: String,
    pub hostname: String,
    pub username: String,
    pub port: u16,
}

impl SshProfile {
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.id)?;
        ensure!(
            !self.label.trim().is_empty()
                && self.label.len() <= 80
                && !self.label.chars().any(char::is_control),
            "invalid SSH host label"
        );
        let dns = !self.hostname.is_empty()
            && self.hostname.len() <= 253
            && self.hostname.split('.').all(|part| {
                !part.is_empty()
                    && part.len() <= 63
                    && !part.starts_with('-')
                    && !part.ends_with('-')
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        ensure!(
            dns || self.hostname.parse::<IpAddr>().is_ok(),
            "use a literal hostname or IP address, not SSH options or a URL"
        );
        ensure!(
            !self.username.is_empty()
                && self.username.len() <= 64
                && !self.username.starts_with('-')
                && self
                    .username
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
            "invalid SSH username"
        );
        ensure!(self.port != 0, "invalid SSH port");
        Ok(())
    }

    pub fn terminal_request(&self, id: String, cwd: PathBuf) -> Result<SessionStartRequest> {
        self.validate()?;
        validate_attempt(&id)?;
        // No caller-supplied options, SSH config execution hooks, automatic
        // trust, password prompts, forwarding or connection multiplexing.
        // The host's default known_hosts, public keys and SSH agent are used.
        let mut argv = [
            "/usr/bin/ssh",
            "-F",
            "/dev/null",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "UpdateHostKeys=no",
            "-o",
            "BatchMode=yes",
            "-o",
            "PreferredAuthentications=publickey",
            "-o",
            "PasswordAuthentication=no",
            "-o",
            "KbdInteractiveAuthentication=no",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ForwardX11=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "PermitLocalCommand=no",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "-tt",
            "-l",
        ]
        .map(str::to_owned)
        .to_vec();
        argv.extend([
            self.username.clone(),
            "-p".into(),
            self.port.to_string(),
            self.hostname.clone(),
        ]);
        Ok(SessionStartRequest {
            id,
            cwd,
            argv,
            resources: ResourceRequest {
                memory_bytes: 64 * 1024 * 1024,
                cpu_slots: 1,
                disk_bytes: 0,
                max_processes: 16,
                ..ResourceRequest::default()
            },
            priority: 0,
        })
    }
}

fn validate_attempt(id: &str) -> Result<()> {
    let parsed = id
        .strip_prefix("ssh-")
        .and_then(|v| Uuid::parse_str(v).ok());
    ensure!(
        parsed.is_some_and(|uuid| format!("ssh-{uuid}") == id),
        "expected a stable SSH attempt UUID"
    );
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct SshAttempt {
    pub id: String,
    pub state: String,
    pub session_exists: bool,
}

#[derive(Debug, Serialize)]
pub struct SshHost {
    pub profile: SshProfile,
    pub enabled: bool,
    pub attempts: Vec<SshAttempt>,
}

pub struct SshConnections {
    store: StateStore,
    projects: Arc<ProjectService>,
    sessions: Arc<SessionService>,
    operations: Mutex<()>,
}

impl SshConnections {
    pub async fn open(
        projects: Arc<ProjectService>,
        sessions: Arc<SessionService>,
    ) -> Result<Self> {
        let store = sessions.store.clone();
        store
            .call(|db, _| {
                db.execute_batch(SCHEMA)?;
                Ok(())
            })
            .await?;
        Ok(Self {
            store,
            projects,
            sessions,
            operations: Mutex::new(()),
        })
    }

    pub async fn register(&self, project: &str, profile: SshProfile) -> Result<()> {
        self.projects.get(project).await?;
        profile.validate()?;
        let _guard = self.operations.lock().await;
        let project = project.to_owned();
        let encoded = serde_json::to_string(&profile)?;
        self.store
            .call(move |db, _| {
                let previous: Option<String> = db
                    .query_row(
                        "SELECT profile FROM ssh_hosts_v1 WHERE project_id=?1 AND id=?2",
                        params![project, profile.id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(previous) = previous {
                    if previous != encoded {
                        return Err(StateError::InvalidInput(
                            "SSH host ID already describes a different profile".into(),
                        ));
                    }
                    return Ok(());
                }
                let count: i64 = db.query_row(
                    "SELECT count(*) FROM ssh_hosts_v1 WHERE project_id=?1",
                    [&project],
                    |r| r.get(0),
                )?;
                if count >= 64 {
                    return Err(StateError::InvalidInput("SSH profile limit reached".into()));
                }
                db.execute(
                    "INSERT INTO ssh_hosts_v1 VALUES(?1,?2,?3,1)",
                    params![project, profile.id, encoded],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub async fn list(&self, project: &str) -> Result<Vec<SshHost>> {
        self.projects.get(project).await?;
        let project = project.to_owned();
        let rows = self.store.call(move |db,_| {
            let mut stmt=db.prepare("SELECT id,profile,enabled FROM ssh_hosts_v1 WHERE project_id=?1 ORDER BY id")?;
            let hosts=stmt.query_map([&project],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let mut attempts=db.prepare("SELECT request FROM ssh_attempts_v1 WHERE project_id=?1 AND host_id=?2 ORDER BY created_at_ms DESC,id DESC LIMIT 12")?;
            hosts.into_iter().map(|(id,encoded,enabled)|{
                let profile=serde_json::from_str::<SshProfile>(&encoded)?;
                let rows=attempts.query_map(params![project,id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                let requests=rows.into_iter().map(|s|serde_json::from_str::<SessionStartRequest>(&s)).collect::<serde_json::Result<Vec<_>>>()?;
                Ok((profile,enabled,requests))
            }).collect::<crate::state::Result<Vec<_>>>()
        }).await?;
        let mut hosts = Vec::new();
        for (profile, enabled, requests) in rows {
            let mut attempts = Vec::new();
            for request in requests {
                let (state, session_exists) =
                    match self.sessions.status_matching(&request.id, &request).await {
                        Ok(record) => (record.launch_state, true),
                        Err(SessionError::NotFound(_)) => ("not_admitted".into(), false),
                        Err(SessionError::Conflict(_)) => ("identity_conflict".into(), false),
                        Err(error) => return Err(error.into()),
                    };
                attempts.push(SshAttempt {
                    id: request.id,
                    state,
                    session_exists,
                });
            }
            hosts.push(SshHost {
                profile,
                enabled,
                attempts,
            });
        }
        Ok(hosts)
    }

    pub async fn connect(&self, project: &str, host: &str, id: String) -> Result<SessionRecord> {
        validate_id(host)?;
        validate_attempt(&id)?;
        let project = self.projects.get(project).await?;
        let _guard = self.operations.lock().await;
        let project_id = project.id.clone();
        let host_id = host.to_owned();
        let attempt_id = id.clone();
        let (encoded, enabled, existing) = self
            .store
            .call(move |db, _| {
                let (profile, enabled): (String, bool) = db.query_row(
                    "SELECT profile,enabled FROM ssh_hosts_v1 WHERE project_id=?1 AND id=?2",
                    params![project_id, host_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let existing: Option<(String, String, String)> = db
                    .query_row(
                        "SELECT project_id,host_id,request FROM ssh_attempts_v1 WHERE id=?1",
                        [attempt_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                if existing
                    .as_ref()
                    .is_some_and(|(p, h, _)| p != &project_id || h != &host_id)
                {
                    return Err(StateError::InvalidInput(
                        "SSH attempt belongs to a different project or host".into(),
                    ));
                }
                Ok((profile, enabled, existing.map(|(_, _, request)| request)))
            })
            .await?;
        let request = if let Some(existing) = existing {
            let request: SessionStartRequest = serde_json::from_str(&existing)?;
            match self.sessions.status_matching(&request.id, &request).await {
                Ok(record) => return Ok(record),
                Err(SessionError::NotFound(_)) => {}
                Err(error) => return Err(error.into()),
            }
            ensure!(enabled, "SSH profile is revoked");
            request
        } else {
            ensure!(enabled, "SSH profile is revoked");
            let profile: SshProfile = serde_json::from_str(&encoded)?;
            let request = self
                .sessions
                .normalize_request(profile.terminal_request(id, project.cwd)?)?;
            let encoded = serde_json::to_string(&request)?;
            let attempt = request.id.clone();
            let project_id = project.id;
            let host_id = host.to_owned();
            self.store
                .call(move |db, clock| {
                    db.execute(
                        "INSERT INTO ssh_attempts_v1 VALUES(?1,?2,?3,?4,?5)",
                        params![attempt, project_id, host_id, encoded, clock.now_ms()],
                    )?;
                    Ok(())
                })
                .await?;
            request
        };
        // Only an explicit owner action retries a saved admission intent.
        // SessionService deduplicates it and never repeats an uncertain launch.
        Ok(self.sessions.start(request).await?)
    }

    pub async fn revoke(&self, project: &str, host: &str) -> Result<()> {
        self.projects.get(project).await?;
        validate_id(host)?;
        let _guard = self.operations.lock().await;
        let project = project.to_owned();
        let host = host.to_owned();
        self.store
            .call(move |db, _| {
                let changed = db.execute(
                    "UPDATE ssh_hosts_v1 SET enabled=0 WHERE project_id=?1 AND id=?2",
                    params![project, host],
                )?;
                if changed != 1 {
                    return Err(StateError::InvalidInput("SSH profile not found".into()));
                }
                Ok(())
            })
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_uses_fixed_flags_and_validated_identity() {
        let profile = SshProfile {
            id: "test-host".into(),
            label: "Test host".into(),
            hostname: "host.example".into(),
            username: "worker".into(),
            port: 2222,
        };
        let request = profile
            .terminal_request(format!("ssh-{}", Uuid::new_v4()), "/tmp".into())
            .unwrap();
        for option in [
            "StrictHostKeyChecking=yes",
            "BatchMode=yes",
            "PreferredAuthentications=publickey",
            "ClearAllForwardings=yes",
            "ControlPath=none",
        ] {
            assert!(request.argv.iter().any(|arg| arg == option));
        }
        assert_eq!(request.argv.last().unwrap(), "host.example");
        for value in [
            "-oProxyCommand=bad",
            "user@host",
            "host;echo bad",
            "ssh://host",
        ] {
            let mut invalid = profile.clone();
            invalid.hostname = value.into();
            assert!(invalid.validate().is_err());
        }
        let mut invalid = profile;
        invalid.username = "worker\ncommand".into();
        assert!(invalid.validate().is_err());
    }
}
