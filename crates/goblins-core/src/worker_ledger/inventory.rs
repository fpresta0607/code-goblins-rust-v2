use serde::{Deserialize, Serialize};

use super::{FRESH_MS, HostSample, Result, WorkerLedger, check_id, expire};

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

impl WorkerLedger {
    /// Durable worker status scoped to the selected project.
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
}
