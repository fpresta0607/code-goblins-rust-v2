use crate::state::{Result, StateError, StateStore};
use aws_lc_rs::{
    constant_time::verify_slices_are_equal,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const PAIRING_CODE_SYMBOLS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub const PAIRING_CODE_LENGTH: usize = 12;
pub const PAIRING_SELECTOR_LENGTH: usize = 4;
const MAX_ENTERED_CODE_CHARS: usize = 64;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const CODE_LIFETIME_MS: i64 = 10 * 60 * 1000;
const WRONG_TRIES_THAT_VOID_A_CODE: i64 = 5;
const BLIND_FAILURES_THAT_SLOW_PAIRING: i64 = 20;
const BLIND_FAILURE_WINDOW_MS: i64 = 10 * 60 * 1000;
pub const IDLE_LIFETIME_MS: i64 = 7 * DAY_MS;
const ABSOLUTE_LIFETIME_MS: i64 = 30 * DAY_MS;
pub const LAST_SEEN_RESOLUTION_MS: i64 = 60 * 1000;
const MAX_LABEL_BYTES: usize = 128;
const MAX_DEVICE_ROWS: i64 = 1024;
const SECRET_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneKind {
    OwnerPhone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneStatus {
    Pending,
    Paired,
    Revoked,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PhoneDevice {
    pub id: String,
    pub label: String,
    pub kind: PhoneKind,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub idle_expires_at_ms: Option<i64>,
    pub last_seen_at_ms: Option<i64>,
    pub status: PhoneStatus,
    pub push: bool,
}

#[derive(Debug)]
pub struct IssuedCode {
    pub device: PhoneDevice,
    pub code: String,
}

#[derive(Debug)]
pub struct PairedPhone {
    pub device: PhoneDevice,
    pub cookie: String,
    pub key: String,
}

#[derive(Debug)]
pub enum Pairing {
    Paired(PairedPhone),
    Refused,
    Slowed { retry_after_ms: i64 },
}

pub struct PhoneDevices(StateStore);

fn invalid(message: &str) -> StateError {
    StateError::InvalidInput(message.into())
}

fn digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0_u8; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| invalid("the system random source gave no bytes"))?;
    Ok(bytes)
}

fn secret() -> Result<String> {
    Ok(hex::encode(random::<SECRET_BYTES>()?))
}

pub fn is_secret(value: &str) -> bool {
    value.len() == 2 * SECRET_BYTES
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn pairing_code() -> Result<String> {
    let bits = u64::from_be_bytes(random::<8>()?) >> 4;
    Ok((0..PAIRING_CODE_LENGTH)
        .rev()
        .map(|place| {
            let index = usize::try_from((bits >> (5 * place)) & 31).unwrap_or_default();
            char::from(PAIRING_CODE_SYMBOLS[index])
        })
        .collect())
}

fn entered_code(entered: &str) -> Option<String> {
    if entered.chars().count() > MAX_ENTERED_CODE_CHARS {
        return None;
    }
    let code: String = entered
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect();
    let is_code = code.len() == PAIRING_CODE_LENGTH
        && code
            .bytes()
            .all(|symbol| PAIRING_CODE_SYMBOLS.contains(&symbol));
    is_code.then_some(code)
}

type DeviceRow = (
    String,
    String,
    i64,
    i64,
    String,
    Option<i64>,
    bool,
    Option<i64>,
);

fn read_device(db: &Connection, id: &str, now: i64) -> Result<Option<PhoneDevice>> {
    let row: Option<DeviceRow> = db
        .query_row(
            "SELECT id,label,created_at_ms,expires_at_ms,status,last_seen_at_ms,push_subscription IS NOT NULL,
                    voided_at_ms
             FROM mobile_devices_v1 WHERE id=?1 AND kind='owner_phone'",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()?;
    row.map(
        |(id, label, created_at_ms, expires_at_ms, stored, last_seen_at_ms, push, voided_at_ms)| {
            let idle_expires_at_ms =
                last_seen_at_ms.map(|seen| seen.saturating_add(IDLE_LIFETIME_MS));
            let is_over =
                expires_at_ms <= now || idle_expires_at_ms.is_some_and(|idle| idle <= now);
            let status = match stored.as_str() {
                "revoked" if voided_at_ms.is_some() => PhoneStatus::Expired,
                "revoked" => PhoneStatus::Revoked,
                _ if is_over => PhoneStatus::Expired,
                "pending" => PhoneStatus::Pending,
                "paired" => PhoneStatus::Paired,
                _ => return Err(invalid("stored phone status is unknown")),
            };
            Ok(PhoneDevice {
                id,
                label,
                kind: PhoneKind::OwnerPhone,
                created_at_ms,
                expires_at_ms,
                idle_expires_at_ms: idle_expires_at_ms.filter(|_| status == PhoneStatus::Paired),
                last_seen_at_ms,
                status,
                push,
            })
        },
    )
    .transpose()
}

fn void_every_pending_code(db: &Connection, now: i64) -> Result<()> {
    db.execute(
        "UPDATE mobile_devices_v1
         SET status='revoked',pair_hash=NULL,pair_selector=NULL,voided_at_ms=?1,
             expires_at_ms=min(expires_at_ms,?1)
         WHERE kind='owner_phone' AND status='pending'",
        [now],
    )?;
    Ok(())
}

fn wrong_try(db: &Connection, id: &str, now: i64) -> Result<()> {
    db.execute(
        &format!(
            "UPDATE mobile_devices_v1 SET failures=failures+1,
                 status=CASE WHEN failures+1>={WRONG_TRIES_THAT_VOID_A_CODE}
                     THEN 'revoked' ELSE status END,
                 pair_hash=CASE WHEN failures+1>={WRONG_TRIES_THAT_VOID_A_CODE}
                     THEN NULL ELSE pair_hash END,
                 pair_selector=CASE WHEN failures+1>={WRONG_TRIES_THAT_VOID_A_CODE}
                     THEN NULL ELSE pair_selector END,
                 voided_at_ms=CASE WHEN failures+1>={WRONG_TRIES_THAT_VOID_A_CODE}
                     THEN ?2 ELSE voided_at_ms END,
                 expires_at_ms=CASE WHEN failures+1>={WRONG_TRIES_THAT_VOID_A_CODE}
                     THEN min(expires_at_ms,?2) ELSE expires_at_ms END
             WHERE id=?1"
        ),
        params![id, now],
    )?;
    Ok(())
}

fn blind_failure(db: &Connection, now: i64) -> Result<Pairing> {
    db.execute(
        "DELETE FROM phone_pairing_failures_v1 WHERE at_ms<=?1",
        [now.saturating_sub(BLIND_FAILURE_WINDOW_MS)],
    )?;
    let (recent, oldest): (i64, Option<i64>) = db.query_row(
        "SELECT count(*),min(at_ms) FROM phone_pairing_failures_v1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if let (true, Some(oldest)) = (recent >= BLIND_FAILURES_THAT_SLOW_PAIRING, oldest) {
        return Ok(Pairing::Slowed {
            retry_after_ms: oldest
                .saturating_add(BLIND_FAILURE_WINDOW_MS)
                .saturating_sub(now)
                .max(1),
        });
    }
    db.execute(
        "INSERT INTO phone_pairing_failures_v1(at_ms) VALUES(?1)",
        [now],
    )?;
    Ok(Pairing::Refused)
}

impl PhoneDevices {
    pub fn new(store: StateStore) -> Self {
        Self(store)
    }

    pub async fn issue(&self, label: String) -> Result<IssuedCode> {
        let label = label.trim().to_owned();
        if label.is_empty() || label.len() > MAX_LABEL_BYTES || label.chars().any(char::is_control)
        {
            return Err(invalid(
                "a phone needs a label of 1 to 128 bytes without control characters",
            ));
        }
        let code = pairing_code()?;
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let now = clock.now_ms();
                tx.execute(
                    "DELETE FROM mobile_devices_v1 WHERE expires_at_ms<?1",
                    [now.saturating_sub(ABSOLUTE_LIFETIME_MS)],
                )?;
                let rows: i64 =
                    tx.query_row("SELECT count(*) FROM mobile_devices_v1", [], |r| r.get(0))?;
                if rows >= MAX_DEVICE_ROWS {
                    return Err(invalid(
                        "the phone history is full; revoke or let old phones expire first",
                    ));
                }
                void_every_pending_code(&tx, now)?;
                let id = Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO mobile_devices_v1(id,label,scope,created_at_ms,expires_at_ms,status,pair_hash,pair_selector,kind)
                     VALUES(?1,?2,'[]',?3,?4,'pending',?5,?6,'owner_phone')",
                    params![
                        id,
                        label,
                        now,
                        now.saturating_add(CODE_LIFETIME_MS),
                        digest(&code),
                        &code[..PAIRING_SELECTOR_LENGTH]
                    ],
                )?;
                let device =
                    read_device(&tx, &id, now)?.ok_or_else(|| invalid("the pairing was not recorded"))?;
                tx.commit()?;
                Ok(IssuedCode { device, code })
            })
            .await
    }

    pub async fn pair(&self, entered: String) -> Result<Pairing> {
        let code = entered_code(&entered);
        let (cookie, key) = (secret()?, secret()?);
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let now = clock.now_ms();
                let live: Option<(String, String)> = match &code {
                    Some(code) => tx
                        .query_row(
                            "SELECT id,pair_hash FROM mobile_devices_v1
                             WHERE kind='owner_phone' AND status='pending' AND pair_selector=?1
                               AND expires_at_ms>?2",
                            params![&code[..PAIRING_SELECTOR_LENGTH], now],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?,
                    None => None,
                };
                let (Some(code), Some((id, kept))) = (&code, live) else {
                    let outcome = blind_failure(&tx, now)?;
                    tx.commit()?;
                    return Ok(outcome);
                };
                if verify_slices_are_equal(digest(code).as_bytes(), kept.as_bytes()).is_err() {
                    wrong_try(&tx, &id, now)?;
                    tx.commit()?;
                    return Ok(Pairing::Refused);
                }
                tx.execute(
                    "UPDATE mobile_devices_v1 SET status='paired',pair_hash=NULL,pair_selector=NULL,
                         token_hash=?2,key_hash=?3,expires_at_ms=?4,last_seen_at_ms=?5,failures=0
                     WHERE id=?1",
                    params![
                        id,
                        digest(&cookie),
                        digest(&key),
                        now.saturating_add(ABSOLUTE_LIFETIME_MS),
                        now
                    ],
                )?;
                let device = read_device(&tx, &id, now)?
                    .ok_or_else(|| invalid("the phone is missing after pairing"))?;
                tx.commit()?;
                Ok(Pairing::Paired(PairedPhone {
                    device,
                    cookie,
                    key,
                }))
            })
            .await
    }

    pub async fn authenticate(&self, cookie: &str, key: &str) -> Result<Option<PhoneDevice>> {
        if !is_secret(cookie) || !is_secret(key) {
            return Ok(None);
        }
        let (cookie, key) = (digest(cookie), digest(key));
        self.0
            .call(move |db, clock| {
                let now = clock.now_ms();
                let found: Option<(String, i64)> = db
                    .query_row(
                        "SELECT id,last_seen_at_ms FROM mobile_devices_v1
                         WHERE kind='owner_phone' AND status='paired' AND token_hash=?1 AND key_hash=?2
                           AND expires_at_ms>?3 AND last_seen_at_ms>?4",
                        params![cookie, key, now, now.saturating_sub(IDLE_LIFETIME_MS)],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let Some((id, last_seen_at_ms)) = found else {
                    return Ok(None);
                };
                if now.saturating_sub(last_seen_at_ms) >= LAST_SEEN_RESOLUTION_MS {
                    db.execute(
                        "UPDATE mobile_devices_v1 SET last_seen_at_ms=?2 WHERE id=?1",
                        params![id, now],
                    )?;
                }
                read_device(db, &id, now)
            })
            .await
    }

    pub async fn recognizes(&self, cookie: &str) -> Result<bool> {
        if !is_secret(cookie) {
            return Ok(false);
        }
        let cookie = digest(cookie);
        self.0
            .call(move |db, clock| {
                let now = clock.now_ms();
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mobile_devices_v1
                     WHERE kind='owner_phone' AND status='paired' AND token_hash=?1
                       AND expires_at_ms>?2 AND last_seen_at_ms>?3)",
                    params![cookie, now, now.saturating_sub(IDLE_LIFETIME_MS)],
                    |r| r.get(0),
                )?)
            })
            .await
    }

    pub async fn touch(&self, id: String) -> Result<()> {
        self.0
            .call(move |db, clock| {
                db.execute(
                    "UPDATE mobile_devices_v1 SET last_seen_at_ms=?2
                     WHERE id=?1 AND kind='owner_phone' AND status='paired' AND last_seen_at_ms<?2",
                    params![id, clock.now_ms()],
                )?;
                Ok(())
            })
            .await
    }

    pub async fn revoke(&self, id: String) -> Result<Option<PhoneDevice>> {
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                tx.execute(
                    "UPDATE mobile_devices_v1
                     SET status='revoked',pair_hash=NULL,pair_selector=NULL,token_hash=NULL,key_hash=NULL,
                         push_subscription=NULL
                     WHERE id=?1 AND kind='owner_phone'",
                    [&id],
                )?;
                let device = read_device(&tx, &id, clock.now_ms())?;
                tx.commit()?;
                Ok(device)
            })
            .await
    }

    pub async fn list(&self) -> Result<Vec<PhoneDevice>> {
        self.0
            .call(|db, clock| {
                let now = clock.now_ms();
                let ids = db
                    .prepare(
                        "SELECT id FROM mobile_devices_v1 WHERE kind='owner_phone'
                         ORDER BY created_at_ms DESC,id",
                    )?
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                ids.iter()
                    .map(|id| {
                        read_device(db, id, now)?
                            .ok_or_else(|| invalid("a phone record is missing"))
                    })
                    .collect()
            })
            .await
    }
}
