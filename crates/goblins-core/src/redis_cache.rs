//! Native async access to the optional, loopback-only Redis cache.
use anyhow::{Context, Result, ensure};
use redis::{
    Cmd, FromRedisValue, IntoConnectionInfo, ProtocolVersion, RedisConnectionInfo,
    aio::{ConnectionManager, ConnectionManagerConfig},
};
use std::{path::PathBuf, time::Duration};
use tokio::{io::AsyncReadExt, sync::OnceCell};

const COMMAND_TIMEOUT: Duration = Duration::from_millis(350);
const STRAY_TTL_MS: i64 = 60 * 60 * 1000;
const SWEPT_PER_TICK: usize = 100;
const KEY_PATTERN: &str = "goblins:*";

pub(crate) struct Redis {
    port: u16,
    user: Option<String>,
    password_file: Option<PathBuf>,
    connection: OnceCell<ConnectionManager>,
}

impl Redis {
    pub(crate) fn configured() -> Option<Self> {
        let port = std::env::var("GOBLINS_REDIS_PORT").ok()?.parse().ok()?;
        (port != 0).then(|| Self {
            port,
            user: std::env::var("GOBLINS_REDIS_USER").ok(),
            password_file: std::env::var_os("GOBLINS_REDIS_PASSWORD_FILE").map(PathBuf::from),
            connection: OnceCell::new(),
        })
    }

    async fn connect(&self) -> Result<ConnectionManager> {
        let mut settings = RedisConnectionInfo::default()
            .set_protocol(ProtocolVersion::RESP2)
            .set_skip_set_lib_name();
        if let Some(path) = &self.password_file {
            let mut options = tokio::fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let file = options
                .open(path)
                .await
                .context("open Redis password file")?;
            let metadata = file.metadata().await?;
            ensure!(
                metadata.is_file() && metadata.len() <= 4096,
                "invalid Redis password file"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                ensure!(
                    metadata.uid() == unsafe { libc::geteuid() } && metadata.mode() & 0o077 == 0,
                    "Redis password file must be owner-only"
                );
            }
            let mut bytes = Vec::new();
            file.take(4097).read_to_end(&mut bytes).await?;
            ensure!(bytes.len() <= 4096, "Redis password exceeds limit");
            let password = std::str::from_utf8(&bytes)
                .context("Redis password is not UTF-8")?
                .trim_end_matches(['\r', '\n']);
            ensure!(
                !password.is_empty() && !password.contains('\0'),
                "invalid Redis password"
            );
            settings = settings.set_password(password);
        }
        if let Some(user) = &self.user {
            settings = settings.set_username(user);
        }
        let info = ("127.0.0.1", self.port)
            .into_connection_info()?
            .set_redis_settings(settings);
        let client = redis::Client::open(info)?;
        let config = ConnectionManagerConfig::new()
            .set_number_of_retries(0)
            .set_connection_timeout(Some(Duration::from_millis(150)))
            .set_response_timeout(Some(Duration::from_millis(175)))
            .set_pipeline_buffer_size(16);
        Ok(ConnectionManager::new_lazy_with_config(client, config)?)
    }

    pub(crate) async fn request<T: FromRedisValue>(&self, command: &Cmd) -> Result<T> {
        tokio::time::timeout(COMMAND_TIMEOUT, async {
            // Clones share the same multiplexed socket and reconnect state. Redis
            // effects are derived cache writes, never orchestration dispatch.
            let mut connection = self
                .connection
                .get_or_try_init(|| self.connect())
                .await?
                .clone();
            command
                .query_async(&mut connection)
                .await
                .map_err(|error| anyhow::anyhow!("Redis operation failed ({:?})", error.kind()))
        })
        .await
        .context("Redis operation timed out")?
    }

    pub(crate) async fn expire_strays(&self, cursor: Option<&str>) -> Result<Option<String>> {
        let (next, keys): (String, Vec<String>) = self
            .request(
                redis::cmd("SCAN")
                    .arg(cursor.unwrap_or("0"))
                    .arg("MATCH")
                    .arg(KEY_PATTERN)
                    .arg("COUNT")
                    .arg(SWEPT_PER_TICK),
            )
            .await?;
        for key in keys.iter().take(SWEPT_PER_TICK) {
            let ttl: i64 = self.request(redis::cmd("PTTL").arg(key)).await?;
            if ttl == -1 {
                let _: i64 = self
                    .request(redis::cmd("PEXPIRE").arg(key).arg(STRAY_TTL_MS))
                    .await?;
            }
        }
        Ok((next != "0").then_some(next))
    }
}
