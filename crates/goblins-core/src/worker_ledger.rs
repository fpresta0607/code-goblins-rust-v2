//! Durable remote-worker admission primitives. Deliberately not registered as
//! an execution target until worker identity, transport, local/remote writer
//! arbitration and process containment are qualified together. A missed
//! heartbeat never proves a remote process stopped.
use crate::{
    projects::validate_id,
    state::{Result, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

const SCHEMA: &str = include_str!("worker_ledger.sql");
const FRESH_MS: i64 = 30_000;
const LEASE_MS: i64 = 60_000;
const ACTIVE: &str = "state IN ('reserved','dispatched','uncertain')";

fn invalid(message: &str) -> StateError {
    StateError::InvalidInput(message.into())
}
fn check_id(value: &str) -> Result<()> {
    validate_id(value).map_err(|_| invalid("invalid worker, project or operation ID"))
}
fn hex_digest(value: &str, lengths: &[usize]) -> bool {
    lengths.contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Demand {
    pub memory_mib: u32,
    pub disk_mib: u32,
    pub cpu_slots: u16,
}
impl Demand {
    fn validate(&self) -> Result<()> {
        if self.memory_mib == 0 || self.disk_mib == 0 || self.cpu_slots == 0 {
            return Err(invalid(
                "worker reservation must declare nonzero resource demand",
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LeaseRequest {
    pub operation_id: String,
    pub project_id: String,
    pub worker_id: String,
    pub request_digest: String,
    pub source_commit: String,
    pub demand: Demand,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Lease {
    pub fence: i64,
    pub request: LeaseRequest,
    pub state: String,
    pub lease_until_ms: i64,
    pub resolution: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostSample {
    pub observed_at_ms: i64,
    pub free_memory_mib: u32,
    pub free_disk_mib: u32,
    pub free_cpu_slots: u16,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerHostSummary {
    pub id: String,
    pub enabled: bool,
    pub max_jobs: u16,
    pub project_ids: Vec<String>,
    pub sample: Option<HostSample>,
    pub sample_fresh: bool,
    pub active_leases: i64,
    pub uncertain_leases: i64,
}
#[derive(Clone)]
pub struct WorkerLedger(StateStore);

fn read_lease(db: &Connection, id: &str) -> Result<Option<Lease>> {
    Ok(db.query_row("SELECT fence,project_id,worker_id,request_digest,source_commit,memory_mib,disk_mib,cpu_slots,state,lease_until_ms,resolution FROM worker_leases_v1 WHERE operation_id=?1", [id], |r| Ok(Lease {
        fence: r.get(0)?, request: LeaseRequest { operation_id: id.to_owned(), project_id: r.get(1)?, worker_id: r.get(2)?, request_digest: r.get(3)?, source_commit: r.get(4)?, demand: Demand {memory_mib:r.get(5)?,disk_mib:r.get(6)?,cpu_slots:r.get(7)?}},
        state:r.get(8)?,lease_until_ms:r.get(9)?,resolution:r.get(10)?
    })).optional()?)
}
fn expire(db: &Connection, now: i64) -> Result<()> {
    db.execute("UPDATE worker_leases_v1 SET state='uncertain' WHERE state IN ('reserved','dispatched') AND lease_until_ms<=?1", [now])?;
    Ok(())
}

impl WorkerLedger {
    pub async fn open(store: StateStore) -> Result<Self> {
        store
            .call(|db, _| {
                db.execute_batch(SCHEMA)?;
                Ok(())
            })
            .await?;
        Ok(Self(store))
    }
    /// Existing durable ledger records, not authenticated network observations.
    pub async fn inventory(&self, project: String) -> Result<Vec<WorkerHostSummary>> {
        check_id(&project)?;
        self.0.call(move |db,clock| {
            let now=clock.now_ms();
            expire(db,now)?;
            let mut query=db.prepare("SELECT w.id,w.enabled,w.max_jobs,w.last_seen_ms,w.free_memory_mib,w.free_disk_mib,w.free_cpu_slots FROM trusted_workers_v1 w JOIN worker_project_grants_v1 g ON g.worker_id=w.id WHERE g.project_id=?1 ORDER BY w.id LIMIT 128")?;
            let rows=query.query_map([project],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,u16>(2)?,r.get::<_,Option<i64>>(3)?,r.get::<_,Option<u32>>(4)?,r.get::<_,Option<u32>>(5)?,r.get::<_,Option<u16>>(6)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let mut grants=db.prepare("SELECT project_id FROM worker_project_grants_v1 WHERE worker_id=?1 ORDER BY project_id")?;
            rows.into_iter().map(|(id,enabled,max_jobs,seen,mem,disk,cpu)|{
                let sample=match (seen,mem,disk,cpu){
                    (Some(observed_at_ms),Some(free_memory_mib),Some(free_disk_mib),Some(free_cpu_slots))=>Some(HostSample{observed_at_ms,free_memory_mib,free_disk_mib,free_cpu_slots}),
                    _=>None,
                };
                let sample_fresh=enabled && sample.as_ref().is_some_and(|s|s.observed_at_ms<=now && now.saturating_sub(s.observed_at_ms)<=FRESH_MS);
                let project_ids=grants.query_map([&id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                let (active_leases,uncertain_leases)=db.query_row("SELECT count(*),coalesce(sum(CASE WHEN state='uncertain' THEN 1 ELSE 0 END),0) FROM worker_leases_v1 WHERE worker_id=?1 AND state IN ('reserved','dispatched','uncertain')",[&id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?)))?;
                Ok(WorkerHostSummary{id,enabled,max_jobs,project_ids,sample,sample_fresh,active_leases,uncertain_leases})
            }).collect()
        }).await
    }

    /// Owner-only configuration. Grant removal is not a remote kill operation.
    pub async fn register(&self, id: String, max_jobs: u16, projects: Vec<String>) -> Result<()> {
        check_id(&id)?;
        if !(1..=64).contains(&max_jobs) || projects.is_empty() || projects.len() > 64 {
            return Err(invalid("invalid worker capacity or project grants"));
        }
        let mut unique = std::collections::BTreeSet::new();
        for project in &projects {
            check_id(project)?;
            if !unique.insert(project) {
                return Err(invalid("duplicate project grant"));
            }
        }
        drop(unique);
        self.0
            .call(move |db, _| {
                let tx = db.transaction()?;
                tx.execute(
                    "INSERT INTO trusted_workers_v1(id,enabled,max_jobs) VALUES(?1,1,?2)",
                    params![id, max_jobs],
                )?;
                for project in projects {
                    tx.execute(
                        "INSERT INTO worker_project_grants_v1 VALUES(?1,?2)",
                        params![id, project],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
    }
    /// The caller must authenticate the actual worker before calling this.
    /// Preserve observed_at rather than relabeling stale data on arrival.
    pub async fn heartbeat(&self, id: String, sample: HostSample) -> Result<()> {
        check_id(&id)?;
        self.0.call(move |db, clock| {
            let now=clock.now_ms();
            if sample.observed_at_ms<0 || sample.observed_at_ms>now || now.saturating_sub(sample.observed_at_ms)>FRESH_MS {
                return Err(invalid("stale or future worker resource sample"));
            }
            let count=db.execute("UPDATE trusted_workers_v1 SET last_seen_ms=?2,free_memory_mib=?3,free_disk_mib=?4,free_cpu_slots=?5 WHERE id=?1 AND enabled=1 AND (last_seen_ms IS NULL OR last_seen_ms<?2)",params![id,sample.observed_at_ms,sample.free_memory_mib,sample.free_disk_mib,sample.free_cpu_slots])?;
            if count!=1 { return Err(invalid("worker unavailable or sample is not newer")); }
            Ok(())
        }).await
    }
    /// A stable operation ID can only return its original lease; never relaunch
    /// based on that return. Capacity reservation is conservative and separate
    /// from actual resource enforcement on the worker. Paid provisioning is not
    /// supported by this ledger.
    pub async fn reserve(&self, request: LeaseRequest) -> Result<Lease> {
        for id in [
            &request.operation_id,
            &request.project_id,
            &request.worker_id,
        ] {
            check_id(id)?;
        }
        request.demand.validate()?;
        if !hex_digest(&request.request_digest, &[64])
            || !hex_digest(&request.source_commit, &[40, 64])
        {
            return Err(invalid("exact request hash and Git commit are required"));
        }
        self.0.call(move |db, clock| {
            let now=clock.now_ms();
            // Reconcile expiry even when the requested operation is rejected.
            expire(db,now)?;
            let tx=db.transaction()?;
            if let Some(existing)=read_lease(&tx,&request.operation_id)? {
                if existing.request!=request { return Err(invalid("operation ID already bound to different input")); }
                return Ok(existing);
            }
            let sample: Option<(i64,i64,i64,i64)> = tx.query_row("SELECT w.max_jobs,w.free_memory_mib,w.free_disk_mib,w.free_cpu_slots FROM trusted_workers_v1 w JOIN worker_project_grants_v1 g ON g.worker_id=w.id WHERE w.id=?1 AND g.project_id=?2 AND w.enabled=1 AND w.last_seen_ms BETWEEN ?3 AND ?4",params![request.worker_id,request.project_id,now.saturating_sub(FRESH_MS),now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
            let Some((max_jobs,mem,disk,cpu))=sample else { return Err(invalid("worker ungranted, revoked or resource sample unavailable")); };
            let (jobs,held_mem,held_disk,held_cpu):(i64,i64,i64,i64)=tx.query_row(&format!("SELECT count(*),COALESCE(sum(memory_mib),0),COALESCE(sum(disk_mib),0),COALESCE(sum(cpu_slots),0) FROM worker_leases_v1 WHERE worker_id=?1 AND {ACTIVE}"),[&request.worker_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            if jobs>=max_jobs || held_mem.saturating_add(i64::from(request.demand.memory_mib))>mem || held_disk.saturating_add(i64::from(request.demand.disk_mib))>disk || held_cpu.saturating_add(i64::from(request.demand.cpu_slots))>cpu {
                return Err(invalid("worker has insufficient reserved headroom"));
            }
            tx.execute("INSERT INTO worker_leases_v1(operation_id,project_id,worker_id,request_digest,source_commit,memory_mib,disk_mib,cpu_slots,reserved_at_ms,lease_until_ms,state) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'reserved')", params![request.operation_id,request.project_id,request.worker_id,request.request_digest,request.source_commit,request.demand.memory_mib,request.demand.disk_mib,request.demand.cpu_slots,now,now.saturating_add(LEASE_MS)])?;
            let lease=read_lease(&tx,&request.operation_id)?.ok_or_else(||invalid("missing recorded lease"))?;
            tx.commit()?;
            Ok(lease)
        }).await
    }
    /// Mark the durable effect boundary BEFORE attempting transport dispatch.
    /// A repeated call is rejected, not treated as permission to dispatch.
    pub async fn mark_dispatched(
        &self,
        operation: String,
        worker: String,
        fence: i64,
    ) -> Result<()> {
        self.transition(operation, worker, fence, "reserved", "dispatched", None)
            .await
    }
    /// Renew only a confirmed active, unexpired lease from the same worker.
    pub async fn renew(&self, operation: String, worker: String, fence: i64) -> Result<()> {
        check_id(&operation)?;
        check_id(&worker)?;
        self.0.call(move |db,clock| {
            let now=clock.now_ms(); expire(db,now)?;
            let count=db.execute("UPDATE worker_leases_v1 SET lease_until_ms=max(lease_until_ms,?4) WHERE operation_id=?1 AND worker_id=?2 AND fence=?3 AND state='dispatched' AND EXISTS(SELECT 1 FROM trusted_workers_v1 WHERE id=?2 AND enabled=1 AND last_seen_ms BETWEEN ?5 AND ?6)",params![operation,worker,fence,now.saturating_add(LEASE_MS),now.saturating_sub(FRESH_MS),now])?;
            if count!=1 { return Err(invalid("lease is not renewable; reconcile uncertainty")); } Ok(())
        }).await
    }
    /// Completion means a confirmed stopped invocation, not verified code.
    pub async fn finish(
        &self,
        operation: String,
        worker: String,
        fence: i64,
        receipt_digest: String,
    ) -> Result<()> {
        if !hex_digest(&receipt_digest, &[64]) {
            return Err(invalid("exact receipt digest required"));
        }
        self.transition(
            operation,
            worker,
            fence,
            "dispatched",
            "completed",
            Some(receipt_digest),
        )
        .await
    }
    /// Owner-only reconciliation after independent proof of process stop.
    /// The note is evidence reference, not a mechanism that stops a process.
    pub async fn reconcile_stopped(
        &self,
        operation: String,
        worker: String,
        fence: i64,
        evidence: String,
    ) -> Result<()> {
        if evidence.trim().is_empty() || evidence.len() > 2048 {
            return Err(invalid("explicit stopped-process evidence required"));
        }
        self.transition(
            operation,
            worker,
            fence,
            "uncertain",
            "released",
            Some(evidence),
        )
        .await
    }
    pub async fn revoke(&self, worker: String) -> Result<()> {
        check_id(&worker)?;
        self.0.call(move |db,_| {
            let tx=db.transaction()?;
            if tx.execute("UPDATE trusted_workers_v1 SET enabled=0 WHERE id=?1 AND enabled=1",[&worker])?!=1 {return Err(invalid("worker unavailable"));}
            tx.execute("UPDATE worker_leases_v1 SET state='uncertain' WHERE worker_id=?1 AND state IN ('reserved','dispatched')",[worker])?;
            tx.commit()?; Ok(())
        }).await
    }
    pub async fn status(&self, operation: String) -> Result<Option<Lease>> {
        check_id(&operation)?;
        self.0
            .call(move |db, clock| {
                expire(db, clock.now_ms())?;
                read_lease(db, &operation)
            })
            .await
    }
    async fn transition(
        &self,
        operation: String,
        worker: String,
        fence: i64,
        from: &'static str,
        to: &'static str,
        resolution: Option<String>,
    ) -> Result<()> {
        check_id(&operation)?;
        check_id(&worker)?;
        self.0.call(move |db,clock| {
            let now=clock.now_ms();expire(db,now)?;
            let count=db.execute("UPDATE worker_leases_v1 SET state=?5,resolution=?6 WHERE operation_id=?1 AND worker_id=?2 AND fence=?3 AND state=?4 AND (?5='released' OR EXISTS(SELECT 1 FROM trusted_workers_v1 WHERE id=?2 AND enabled=1 AND last_seen_ms BETWEEN ?7 AND ?8))",params![operation,worker,fence,from,to,resolution,now.saturating_sub(FRESH_MS),now])?;
            if count!=1 {return Err(invalid("fenced operation unavailable, stale or already recorded"));} Ok(())
        }).await
    }
}
