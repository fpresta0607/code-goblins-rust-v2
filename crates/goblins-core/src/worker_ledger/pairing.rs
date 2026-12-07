use aws_lc_rs::{
    rand::{SecureRandom, SystemRandom},
    signature::{ED25519, UnparsedPublicKey},
};
use rusqlite::{OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    HostSample, Result, StateError, WorkerLedger, check_id, expire, hex_digest, insert_worker,
    invalid, params, record_heartbeat, renew_lease, transition_lease, validate_grants,
};
use serde::{Deserialize, Serialize};

const ENROLLMENT_LIFETIME_MS: i64 = 10 * 60 * 1000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerEnrollment {
    pub worker_id: String,
    pub public_key: String,
    pub project_ids: Vec<String>,
    pub max_jobs: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentTicket {
    pub enrollment_id: String,
    pub code: String,
    pub expires_at_ms: i64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerMessage {
    pub enrollment_id: String,
    pub sequence: i64,
    pub update: WorkerUpdate,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerUpdate {
    Heartbeat(HostSample),
    Renew {
        operation_id: String,
        fence: i64,
    },
    Complete {
        operation_id: String,
        fence: i64,
        receipt_digest: String,
    },
}

impl WorkerMessage {
    pub fn signing_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = b"goblins-worker/update/v1\n".to_vec();
        serde_json::to_writer(&mut bytes, self)?;
        Ok(bytes)
    }
}

pub fn enrollment_challenge(enrollment_id: &str, code: &str) -> Vec<u8> {
    format!("goblins-worker/enroll/v1\n{enrollment_id}\n{code}").into_bytes()
}

fn verify(key: &[u8], bytes: &[u8], signature: &str) -> Result<()> {
    let mut decoded = [0; 64];
    hex::decode_to_slice(signature, &mut decoded).map_err(|_| StateError::WorkerAuthentication)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(bytes, &decoded)
        .map_err(|_| StateError::WorkerAuthentication)
}

impl WorkerLedger {
    pub async fn issue_enrollment(&self, request: WorkerEnrollment) -> Result<EnrollmentTicket> {
        validate_grants(&request.worker_id, request.max_jobs, &request.project_ids)?;
        let mut public_key = [0; 32];
        hex::decode_to_slice(&request.public_key, &mut public_key)
            .map_err(|_| invalid("expected a 32-byte hexadecimal Ed25519 public key"))?;
        let mut secret = [0; 32];
        SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| invalid("worker enrollment randomness unavailable"))?;
        let code = hex::encode(secret);
        let code_hash = Sha256::digest(code.as_bytes());
        self.0.call(move |db, clock| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for project in &request.project_ids {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM projects_v1 WHERE id=?1 AND id NOT IN (SELECT project_id FROM project_archives_v1))",
                    [project], |row| row.get(0),
                )?;
                if !exists {
                    return Err(invalid("worker grants require active registered projects"));
                }
            }
            insert_worker(&tx, &request.worker_id, request.max_jobs, &request.project_ids, false)?;
            let enrollment_id = Uuid::new_v4().to_string();
            let expires_at_ms = clock.now_ms().saturating_add(ENROLLMENT_LIFETIME_MS);
            tx.execute(
                "INSERT INTO worker_enrollments_v1(enrollment_id,worker_id,public_key,code_hash,expires_at_ms) VALUES(?1,?2,?3,?4,?5)",
                params![enrollment_id, request.worker_id, public_key, &code_hash[..], expires_at_ms],
            )?;
            tx.commit()?;
            Ok(EnrollmentTicket { enrollment_id, code, expires_at_ms })
        }).await
    }

    pub async fn redeem_enrollment(
        &self,
        enrollment_id: String,
        code: String,
        signature: String,
    ) -> Result<()> {
        if Uuid::parse_str(&enrollment_id).is_err() || !hex_digest(&code, &[64]) {
            return Err(StateError::WorkerAuthentication);
        }
        let code_hash = Sha256::digest(code.as_bytes());
        self.0.call(move |db, clock| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (worker, public_key): (String, Vec<u8>) = tx.query_row(
                "SELECT worker_id,public_key FROM worker_enrollments_v1 WHERE enrollment_id=?1 AND code_hash=?2 AND expires_at_ms>?3",
                params![enrollment_id, &code_hash[..], clock.now_ms()], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?.ok_or(StateError::WorkerAuthentication)?;
            verify(&public_key, &enrollment_challenge(&enrollment_id, &code), &signature)?;
            tx.execute("UPDATE worker_enrollments_v1 SET code_hash=NULL WHERE enrollment_id=?1", [enrollment_id])?;
            tx.execute("UPDATE trusted_workers_v1 SET enabled=1 WHERE id=?1", [worker])?;
            tx.commit()?;
            Ok(())
        }).await
    }

    pub async fn apply_signed_update(
        &self,
        message: WorkerMessage,
        signature: String,
    ) -> Result<()> {
        if Uuid::parse_str(&message.enrollment_id).is_err() || message.sequence < 1 {
            return Err(StateError::WorkerAuthentication);
        }
        self.0.call(move |db, clock| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (worker, public_key): (String, Vec<u8>) = tx.query_row(
                "SELECT e.worker_id,e.public_key FROM worker_enrollments_v1 e JOIN trusted_workers_v1 w ON w.id=e.worker_id WHERE e.enrollment_id=?1 AND w.enabled=1 AND e.code_hash IS NULL AND e.last_sequence<?2",
                params![message.enrollment_id, message.sequence], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?.ok_or(StateError::WorkerAuthentication)?;
            verify(&public_key, &message.signing_bytes()?, &signature)?;
            let now = clock.now_ms();
            expire(&tx, now)?;
            match message.update {
                WorkerUpdate::Heartbeat(sample) => record_heartbeat(&tx, &worker, &sample, now)?,
                WorkerUpdate::Renew { operation_id, fence } => {
                    check_id(&operation_id)?;
                    renew_lease(&tx, &operation_id, &worker, fence, now)?;
                }
                WorkerUpdate::Complete { operation_id, fence, receipt_digest } => {
                    check_id(&operation_id)?;
                    if !hex_digest(&receipt_digest, &[64]) {
                        return Err(invalid("exact receipt digest required"));
                    }
                    transition_lease(&tx, &operation_id, &worker, fence, ("dispatched", "completed"), Some(&receipt_digest), now)?;
                }
            }
            tx.execute("UPDATE worker_enrollments_v1 SET last_sequence=?2 WHERE enrollment_id=?1", params![message.enrollment_id, message.sequence])?;
            tx.commit()?;
            Ok(())
        }).await
    }
}
