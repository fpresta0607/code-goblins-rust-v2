//! Revocable, project-scoped mobile credentials. Only hashes are persisted.
//! The public gateway never receives the controller's owner token.
use crate::{
    projects::{CEO_HOME_ID, validate_id},
    state::{Result, Schema, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use uuid::Uuid;

pub(crate) const SCHEMA: Schema = Schema {
    module: "mobile",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS mobile_devices_v1 (
                id TEXT PRIMARY KEY, label TEXT NOT NULL, scope TEXT NOT NULL CHECK(json_valid(scope)),
                created_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL,
                status TEXT NOT NULL CHECK(status IN ('pending','paired','revoked')),
                pair_hash TEXT UNIQUE, token_hash TEXT UNIQUE,
                CHECK((status='pending' AND pair_hash IS NOT NULL AND token_hash IS NULL) OR
                      (status='paired' AND pair_hash IS NULL AND token_hash IS NOT NULL) OR
                      (status='revoked' AND pair_hash IS NULL AND token_hash IS NULL))
            );
            CREATE TABLE IF NOT EXISTS mobile_ceo_grants_v1 (
                device_id TEXT PRIMARY KEY REFERENCES mobile_devices_v1(id) ON DELETE CASCADE
            );",
        "ALTER TABLE mobile_devices_v1 ADD COLUMN kind TEXT NOT NULL DEFAULT 'project_grants'
                CHECK(kind IN ('project_grants','owner_phone'));
            ALTER TABLE mobile_devices_v1 ADD COLUMN failures INTEGER NOT NULL DEFAULT 0 CHECK(failures >= 0);
            ALTER TABLE mobile_devices_v1 ADD COLUMN last_seen_at_ms INTEGER;
            ALTER TABLE mobile_devices_v1 ADD COLUMN key_hash TEXT;
            ALTER TABLE mobile_devices_v1 ADD COLUMN push_subscription TEXT
                CHECK(push_subscription IS NULL OR json_valid(push_subscription));
            CREATE UNIQUE INDEX IF NOT EXISTS mobile_devices_key_hash_v1 ON mobile_devices_v1(key_hash);
            CREATE TABLE IF NOT EXISTS phone_pairing_failures_v1 (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INTEGER NOT NULL
            );",
        "ALTER TABLE mobile_devices_v1 ADD COLUMN pair_selector TEXT;
            CREATE UNIQUE INDEX IF NOT EXISTS mobile_devices_pair_selector_v1
                ON mobile_devices_v1(pair_selector) WHERE pair_selector IS NOT NULL;
            ALTER TABLE mobile_devices_v1 ADD COLUMN voided_at_ms INTEGER;",
    ],
};

const PAIR_LIFETIME_MS: i64 = 10 * 60 * 1000;
const DEVICE_LIFETIME_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const MAX_LIVE_DEVICES: i64 = 32;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairRequest {
    pub label: String,
    pub project_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub label: String,
    pub project_ids: Vec<String>,
    /// Explicit portfolio-wide CEO chat grant; never implied by project access.
    #[serde(default)]
    pub portfolio_ceo: bool,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub status: String,
}
impl Device {
    pub fn permits(&self, project: &str) -> bool {
        self.project_ids.iter().any(|id| id == project)
    }
}

#[derive(Debug, Serialize)]
pub struct PairTicket {
    pub device: Device,
    pub code: String,
}

pub struct MobileService(StateStore);

fn invalid(message: &str) -> StateError {
    StateError::InvalidInput(message.into())
}
fn secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
fn hash(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}
fn valid_secret(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
type DeviceRow = (String, String, String, i64, i64, String, bool);

fn read_device(db: &Connection, id: &str, now: i64) -> Result<Option<Device>> {
    let row: Option<DeviceRow> = db.query_row(
        "SELECT d.id,d.label,d.scope,d.created_at_ms,d.expires_at_ms,d.status,EXISTS(SELECT 1 FROM mobile_ceo_grants_v1 g WHERE g.device_id=d.id) FROM mobile_devices_v1 d WHERE d.id=?1 AND d.kind='project_grants'",
        [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)),
    ).optional()?;
    row.map(
        |(id, label, scope, created_at_ms, expires_at_ms, mut status, portfolio_ceo)| {
            if status != "revoked" && expires_at_ms <= now {
                status = "expired".into();
            }
            Ok(Device {
                id,
                label,
                project_ids: serde_json::from_str(&scope)?,
                portfolio_ceo,
                created_at_ms,
                expires_at_ms,
                status,
            })
        },
    )
    .transpose()
}

impl MobileService {
    pub async fn open(store: StateStore) -> Result<Self> {
        Ok(Self(store))
    }

    pub async fn issue(&self, request: PairRequest) -> Result<PairTicket> {
        self.issue_inner(request, false).await
    }

    /// Only the authenticated owner API may select this broader grant.
    pub async fn issue_portfolio_ceo(&self, request: PairRequest) -> Result<PairTicket> {
        self.issue_inner(request, true).await
    }

    async fn issue_inner(
        &self,
        mut request: PairRequest,
        portfolio_ceo: bool,
    ) -> Result<PairTicket> {
        request.label = request.label.trim().to_owned();
        if request.label.is_empty()
            || request.label.len() > 128
            || request.label.chars().any(char::is_control)
            || (!portfolio_ceo && request.project_ids.is_empty())
            || request.project_ids.len() > 32
            || request
                .project_ids
                .iter()
                .any(|id| id == CEO_HOME_ID || validate_id(id).is_err())
            || request.project_ids.iter().collect::<BTreeSet<_>>().len()
                != request.project_ids.len()
        {
            return Err(invalid(
                "pairing requires a device label and up to 32 distinct projects, with at least one project or CEO access",
            ));
        }
        request.project_ids.sort();
        self.0.call(move |db, clock| {
            let tx = db.transaction()?;
            let now = clock.now_ms();
            // Limit persisted history; expiry removes unusable hashes, but
            // revocation history is retained until old rows are pruned.
            tx.execute("DELETE FROM mobile_devices_v1 WHERE expires_at_ms < ?1 AND status IN ('pending','revoked','paired')", [now.saturating_sub(DEVICE_LIFETIME_MS)])?;
            let live: i64 = tx.query_row("SELECT count(*) FROM mobile_devices_v1 WHERE kind='project_grants' AND status<>'revoked' AND expires_at_ms>?1", [now], |r| r.get(0))?;
            let total: i64 = tx.query_row("SELECT count(*) FROM mobile_devices_v1", [], |r| r.get(0))?;
            if live >= MAX_LIVE_DEVICES || total >= 1024 { return Err(invalid("device history or active pairing limit reached")); }
            let id = Uuid::new_v4().to_string();
            let code = secret();
            tx.execute("INSERT INTO mobile_devices_v1(id,label,scope,created_at_ms,expires_at_ms,status,pair_hash) VALUES(?1,?2,?3,?4,?5,'pending',?6)",
                params![id,request.label,serde_json::to_string(&request.project_ids)?,now,now.saturating_add(PAIR_LIFETIME_MS),hash(&code)])?;
            if portfolio_ceo {
                tx.execute("INSERT INTO mobile_ceo_grants_v1(device_id) VALUES(?1)", [&id])?;
            }
            let device = read_device(&tx, &id, now)?.ok_or_else(|| invalid("pairing was not recorded"))?;
            tx.commit()?;
            Ok(PairTicket {device, code})
        }).await
    }

    /// One transaction consumes the one-time code and binds a new device token.
    pub async fn redeem(&self, code: String) -> Result<Option<(Device, String)>> {
        if !valid_secret(&code) {
            return Ok(None);
        }
        self.0.call(move |db, clock| {
            let tx = db.transaction()?;
            let now = clock.now_ms();
            let id: Option<String> = tx.query_row("SELECT id FROM mobile_devices_v1 WHERE kind='project_grants' AND pair_hash=?1 AND status='pending' AND expires_at_ms>?2",
                params![hash(&code),now], |r| r.get(0)).optional()?;
            let Some(id) = id else { return Ok(None); };
            let token = secret();
            tx.execute("UPDATE mobile_devices_v1 SET status='paired',pair_hash=NULL,token_hash=?2,expires_at_ms=?3 WHERE id=?1",
                params![id,hash(&token),now.saturating_add(DEVICE_LIFETIME_MS)])?;
            let device = read_device(&tx, &id, now)?.ok_or_else(|| invalid("device missing after pairing"))?;
            tx.commit()?;
            Ok(Some((device, token)))
        }).await
    }

    pub async fn authenticate(&self, token: String) -> Result<Option<Device>> {
        if !valid_secret(&token) {
            return Ok(None);
        }
        self.0.call(move |db, clock| {
            let now = clock.now_ms();
            let id: Option<String> = db.query_row("SELECT id FROM mobile_devices_v1 WHERE kind='project_grants' AND token_hash=?1 AND status='paired' AND expires_at_ms>?2",
                params![hash(&token),now], |r| r.get(0)).optional()?;
            match id { Some(id) => read_device(db, &id, now), None => Ok(None) }
        }).await
    }

    pub async fn revoke(&self, id: String) -> Result<Device> {
        self.0.call(move |db, clock| {
            let tx = db.transaction()?;
            let now = clock.now_ms();
            tx.execute("UPDATE mobile_devices_v1 SET status='revoked',pair_hash=NULL,token_hash=NULL WHERE id=?1 AND kind='project_grants'", [&id])?;
            let device = read_device(&tx, &id, now)?.ok_or_else(|| invalid("unknown mobile device"))?;
            tx.commit()?;
            Ok(device)
        }).await
    }

    pub async fn list(&self) -> Result<Vec<Device>> {
        self.0
            .call(|db, clock| {
                let now = clock.now_ms();
                let mut stmt =
                    db.prepare("SELECT id FROM mobile_devices_v1 WHERE kind='project_grants' ORDER BY created_at_ms DESC,id")?;
                let ids = stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                ids.into_iter()
                    .map(|id| {
                        read_device(db, &id, now)?.ok_or_else(|| invalid("device record missing"))
                    })
                    .collect()
            })
            .await
    }
}
