use crate::state::{Result, Schema, StateError, StateStore};
use rusqlite::{OptionalExtension, params};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

pub(crate) const SCHEMA: Schema = Schema {
    module: "phone",
    migrations: &["CREATE TABLE IF NOT EXISTS phone_listener_v1(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            origin TEXT NOT NULL,
            port INTEGER NOT NULL CHECK(port BETWEEN 1024 AND 65535));"],
};

pub const DEFAULT_PORT: u16 = 47100;
const LOWEST_PORT: u16 = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneSettings {
    address: SocketAddr,
    origin: String,
}

fn invalid(message: String) -> StateError {
    StateError::InvalidInput(message)
}

fn https_origin(origin: &str) -> Result<String> {
    let refused = || {
        invalid(
            "the phone address must be an https origin without a user, path, query or fragment"
                .into(),
        )
    };
    let url = url::Url::parse(origin.trim()).map_err(|_| refused())?;
    if url.scheme() != "https"
        || url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(refused());
    }
    Ok(url.origin().ascii_serialization())
}

impl PhoneSettings {
    pub fn on_port(origin: &str, port: u16) -> Result<Self> {
        Self::at(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
            origin,
        )
    }

    pub fn at(address: SocketAddr, origin: &str) -> Result<Self> {
        if !address.ip().is_loopback() {
            return Err(invalid(format!(
                "the phone listener binds only to a loopback address, not {}",
                address.ip()
            )));
        }
        if address.port() < LOWEST_PORT {
            return Err(invalid(format!(
                "port {} is reserved; choose one from {LOWEST_PORT} to 65535",
                address.port()
            )));
        }
        Ok(Self {
            address,
            origin: https_origin(origin)?,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn host(&self) -> &str {
        self.origin.trim_start_matches("https://")
    }
}

pub struct PhoneSettingsStore(StateStore);

impl PhoneSettingsStore {
    pub fn new(store: StateStore) -> Self {
        Self(store)
    }

    pub async fn saved(&self) -> Result<Option<PhoneSettings>> {
        let saved: Option<(String, u16)> = self
            .0
            .call(|db, _| {
                Ok(db
                    .query_row(
                        "SELECT origin,port FROM phone_listener_v1 WHERE singleton=1",
                        [],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?)
            })
            .await?;
        saved
            .map(|(origin, port)| PhoneSettings::on_port(&origin, port))
            .transpose()
    }

    pub async fn save(&self, settings: &PhoneSettings) -> Result<()> {
        let origin = settings.origin.clone();
        let port = settings.address.port();
        self.0
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO phone_listener_v1(singleton,origin,port) VALUES(1,?1,?2)
                     ON CONFLICT(singleton) DO UPDATE SET origin=excluded.origin,port=excluded.port",
                    params![origin, port],
                )?;
                Ok(())
            })
            .await
    }
}
