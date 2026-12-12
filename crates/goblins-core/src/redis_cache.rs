use crate::state::{Schema, StateStore};
use anyhow::{Context, Result, ensure};
use redis::{
    Cmd, FromRedisValue, IntoConnectionInfo, ProtocolVersion, RedisConnectionInfo,
    aio::{ConnectionManager, ConnectionManagerConfig},
};
use rusqlite::params;
use serde::Serialize;
use std::{path::PathBuf, time::Duration};
use tokio::{io::AsyncReadExt, sync::OnceCell};

const COMMAND_TIMEOUT: Duration = Duration::from_millis(350);
const STRAY_TTL_MS: i64 = 60 * 60 * 1000;
const SWEPT_PER_TICK: usize = 100;
const KEY_PATTERN: &str = "goblins:*";
const SHORTEST_LIFE: Duration = Duration::from_secs(1);
const LONGEST_LIFE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const VECTOR_WRITE: &str = "redis.call('HSET',KEYS[1],'scope',ARGV[1],'embedding',ARGV[3]); return redis.call('PEXPIRE',KEYS[1],ARGV[2])";

pub(crate) const SCHEMA: Schema = Schema {
    module: "redis_cache",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS redis_indexes_v1(name TEXT PRIMARY KEY,model TEXT NOT NULL,dimension INTEGER NOT NULL CHECK(dimension BETWEEN 8 AND 4096),created_at_ms INTEGER NOT NULL,last_used_ms INTEGER NOT NULL);",
    ],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ttl(Duration);

impl Ttl {
    pub(crate) fn new(life: Duration) -> Result<Self> {
        ensure!(
            (SHORTEST_LIFE..=LONGEST_LIFE).contains(&life),
            "a value in Redis lives from one second to seven days, never forever"
        );
        Ok(Self(life))
    }

    fn milliseconds(self) -> u64 {
        u64::try_from(self.0.as_millis()).unwrap_or(u64::MAX)
    }
}

pub(crate) struct VectorIndex<'a> {
    pub(crate) name: &'a str,
    pub(crate) prefix: &'a str,
    pub(crate) model: &'a str,
    pub(crate) dimension: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct RedisFacts {
    pub(crate) version: String,
    pub(crate) has_search: bool,
    pub(crate) maxmemory: u64,
    pub(crate) policy: String,
    pub(crate) used_bytes: u64,
}

pub(crate) fn parse_facts(info: &str) -> Result<RedisFacts> {
    let field = |name: &str| {
        info.lines()
            .find_map(|line| line.trim_end().strip_prefix(name)?.strip_prefix(':'))
            .map(str::to_owned)
    };
    let number = |name: &str| -> Result<u64> {
        field(name)
            .with_context(|| format!("Redis did not report {name}"))?
            .parse()
            .with_context(|| format!("Redis reported an invalid {name}"))
    };
    let has_search = info.lines().any(|line| {
        line.starts_with("module:")
            && line.split(',').any(|part| {
                matches!(
                    part.trim_start_matches("module:"),
                    "name=search" | "name=ft"
                )
            })
    });
    Ok(RedisFacts {
        version: field("redis_version").context("Redis did not report its version")?,
        has_search,
        maxmemory: number("maxmemory")?,
        policy: field("maxmemory_policy").context("Redis did not report its eviction policy")?,
        used_bytes: number("used_memory")?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedisAddress {
    pub port: u16,
    pub user: Option<String>,
    pub password_file: Option<PathBuf>,
}

impl RedisAddress {
    pub fn from_environment() -> Option<Self> {
        let port = std::env::var("GOBLINS_REDIS_PORT").ok()?.parse().ok()?;
        (port != 0).then(|| Self {
            port,
            user: std::env::var("GOBLINS_REDIS_USER").ok(),
            password_file: std::env::var_os("GOBLINS_REDIS_PASSWORD_FILE").map(PathBuf::from),
        })
    }
}

pub(crate) struct Redis {
    port: u16,
    user: Option<String>,
    password_file: Option<PathBuf>,
    connection: OnceCell<ConnectionManager>,
}

impl Redis {
    pub(crate) fn configured() -> Option<Self> {
        RedisAddress::from_environment().map(Self::at)
    }

    pub(crate) fn at(address: RedisAddress) -> Self {
        Self {
            port: address.port,
            user: address.user,
            password_file: address.password_file,
            connection: OnceCell::new(),
        }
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

    #[cfg(test)]
    pub(crate) async fn raw<T: FromRedisValue>(&self, command: &Cmd) -> Result<T> {
        self.request(command).await
    }

    pub(crate) async fn read_bytes(&self, key: &str, last_byte: usize) -> Result<Vec<u8>> {
        self.request(redis::cmd("GETRANGE").arg(key).arg(0).arg(last_byte))
            .await
    }

    pub(crate) async fn nearest(
        &self,
        index: &str,
        query: &str,
        vector: &[u8],
        count: usize,
    ) -> Result<Vec<redis::Value>> {
        self.request(
            redis::cmd("FT.SEARCH")
                .arg(index)
                .arg(query)
                .arg(&["SORTBY", "distance", "ASC", "NOCONTENT", "LIMIT", "0"])
                .arg(count)
                .arg(&["DIALECT", "2", "PARAMS", "2", "vec"])
                .arg(vector),
        )
        .await
    }

    async fn request<T: FromRedisValue>(&self, command: &Cmd) -> Result<T> {
        tokio::time::timeout(COMMAND_TIMEOUT, async {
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

    pub(crate) async fn put_value(&self, key: &str, value: &[u8], ttl: Ttl) -> Result<()> {
        self.request::<()>(
            redis::cmd("SET")
                .arg(key)
                .arg(value)
                .arg("PX")
                .arg(ttl.milliseconds()),
        )
        .await
    }

    pub(crate) async fn put_vectors(
        &self,
        key: &str,
        scope: &str,
        vector: &[u8],
        ttl: Ttl,
    ) -> Result<()> {
        let reply: i64 = self
            .request(
                redis::cmd("EVAL")
                    .arg(VECTOR_WRITE)
                    .arg(1)
                    .arg(key)
                    .arg(scope)
                    .arg(ttl.milliseconds())
                    .arg(vector),
            )
            .await?;
        ensure!(reply == 1, "Redis did not set the vector's expiry");
        Ok(())
    }

    pub(crate) async fn ensure_index(
        &self,
        store: &StateStore,
        index: &VectorIndex<'_>,
    ) -> Result<()> {
        let mut info = redis::cmd("FT.INFO");
        info.arg(index.name);
        if self.request::<()>(&info).await.is_err() {
            let facts = self.facts().await?;
            ensure!(
                facts.has_search,
                "Redis {} has no search module; semantic retrieval needs Redis 8",
                facts.version
            );
            let created = self
                .request::<()>(
                    redis::cmd("FT.CREATE")
                        .arg(index.name)
                        .arg(&["ON", "HASH", "PREFIX", "1"])
                        .arg(index.prefix)
                        .arg(&[
                            "SCHEMA",
                            "scope",
                            "TAG",
                            "embedding",
                            "VECTOR",
                            "HNSW",
                            "6",
                            "TYPE",
                            "FLOAT32",
                            "DIM",
                        ])
                        .arg(index.dimension)
                        .arg(&["DISTANCE_METRIC", "COSINE"]),
                )
                .await;
            if created.is_err() {
                self.request::<()>(&info)
                    .await
                    .context("Redis could neither create nor find the vector index")?;
            }
        }
        let name = index.name.to_owned();
        let model = index.model.to_owned();
        let dimension = i64::try_from(index.dimension)?;
        store
            .call(move |db, clock| {
                let now = clock.now_ms();
                db.execute(
                    "INSERT INTO redis_indexes_v1(name,model,dimension,created_at_ms,last_used_ms) VALUES(?1,?2,?3,?4,?4) ON CONFLICT(name) DO UPDATE SET last_used_ms=excluded.last_used_ms",
                    params![name, model, dimension, now],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub(crate) async fn facts(&self) -> Result<RedisFacts> {
        let info: String = self
            .request(redis::cmd("INFO").arg(&["server", "memory", "modules"]))
            .await?;
        parse_facts(&info)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ttl_refuses_zero_and_over_a_week() {
        assert!(Ttl::new(Duration::ZERO).is_err());
        assert!(Ttl::new(Duration::from_millis(999)).is_err());
        assert!(Ttl::new(LONGEST_LIFE + Duration::from_millis(1)).is_err());
        assert_eq!(Ttl::new(SHORTEST_LIFE).unwrap().milliseconds(), 1000);
        assert_eq!(Ttl::new(LONGEST_LIFE).unwrap().milliseconds(), 604_800_000);
    }

    #[test]
    fn facts_read_version_memory_policy_and_search() {
        let info = "# Server\r\nredis_version:8.12.0\r\nredis_mode:standalone\r\n# Memory\r\nused_memory:1048576\r\nmaxmemory:268435456\r\nmaxmemory_policy:volatile-lru\r\n# Modules\r\nmodule:name=search,ver=81200,api=1,filters=0,usedby=[],using=[ReJSON],options=[handle-io-errors]\r\n";
        assert_eq!(
            parse_facts(info).unwrap(),
            RedisFacts {
                version: "8.12.0".into(),
                has_search: true,
                maxmemory: 268_435_456,
                policy: "volatile-lru".into(),
                used_bytes: 1_048_576,
            }
        );
        let without_search = info.replace("name=search", "name=timeseries");
        assert!(!parse_facts(&without_search).unwrap().has_search);
        assert!(parse_facts("redis_version:8.0.0\r\n").is_err());
    }
}
