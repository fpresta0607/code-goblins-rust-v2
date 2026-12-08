use goblins_core::{
    state::{Clock, StateStore},
    worker_ledger::{Demand, HostSample, LeaseRequest, WorkerLedger},
};
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

#[tokio::test]
async fn inventory_preserves_project_scope_and_expired_writer_count() {
    let root = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(1_000_000)));
    let ledger = WorkerLedger::open(
        StateStore::open_with_clock(root.path().join("state.sqlite"), clock.clone()).unwrap(),
    )
    .await
    .unwrap();
    ledger
        .register("a".into(), 2, vec!["atlas".into()])
        .await
        .unwrap();
    ledger
        .register("b".into(), 2, vec!["other".into()])
        .await
        .unwrap();
    let hosts = ledger.inventory("atlas".into()).await.unwrap();
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].id, "a");
    assert!(!hosts[0].sample_fresh);
    assert_eq!(hosts[0].active_leases, 0);
    assert_eq!(hosts[0].uncertain_leases, 0);
    ledger
        .heartbeat("a".into(), sample(clock.now_ms()))
        .await
        .unwrap();
    let lease = ledger.reserve(request("op", "a", "atlas")).await.unwrap();
    ledger
        .mark_dispatched("op".into(), "a".into(), lease.fence)
        .await
        .unwrap();
    let hosts = ledger.inventory("atlas".into()).await.unwrap();
    assert!(hosts[0].sample_fresh);
    assert_eq!(hosts[0].active_leases, 1);
    assert_eq!(hosts[0].uncertain_leases, 0);
    clock.0.fetch_add(60_001, Ordering::SeqCst);
    let hosts = ledger.inventory("atlas".into()).await.unwrap();
    assert!(!hosts[0].sample_fresh);
    assert_eq!(hosts[0].active_leases, 1);
    assert_eq!(hosts[0].uncertain_leases, 1);
    assert_eq!(
        ledger.status("op".into()).await.unwrap().unwrap().state,
        "uncertain"
    );
}

struct TestClock(AtomicI64);
impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}
fn request(id: &str, worker: &str, project: &str) -> LeaseRequest {
    LeaseRequest {
        operation_id: id.into(),
        worker_id: worker.into(),
        project_id: project.into(),
        request_digest: "a".repeat(64),
        source_commit: "b".repeat(40),
        demand: Demand {
            memory_mib: 256,
            disk_mib: 128,
            cpu_slots: 1,
        },
    }
}
fn sample(now: i64) -> HostSample {
    HostSample {
        observed_at_ms: now,
        free_memory_mib: 1024,
        free_disk_mib: 1024,
        free_cpu_slots: 4,
    }
}

#[tokio::test]
async fn expired_and_revoked_workers_cannot_release_or_repeat_a_write() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.sqlite");
    let clock = Arc::new(TestClock(AtomicI64::new(1_000_000)));
    let store = StateStore::open_with_clock(&path, clock.clone()).unwrap();
    let ledger = WorkerLedger::open(store).await.unwrap();
    for id in ["a", "b"] {
        ledger
            .register(id.into(), 2, vec!["atlas".into(), "other".into()])
            .await
            .unwrap();
        ledger
            .heartbeat(id.into(), sample(clock.now_ms()))
            .await
            .unwrap();
    }
    let first = request("op-a", "a", "atlas");
    let lease = ledger.reserve(first.clone()).await.unwrap();
    assert_eq!(ledger.reserve(first.clone()).await.unwrap(), lease);
    assert!(ledger.reserve(request("op-a", "b", "atlas")).await.is_err());
    assert!(ledger.reserve(request("op-b", "b", "atlas")).await.is_err());
    assert!(
        ledger
            .reserve(request("unknown", "b", "not-granted"))
            .await
            .is_err()
    );
    ledger
        .mark_dispatched("op-a".into(), "a".into(), lease.fence)
        .await
        .unwrap();
    assert!(
        ledger
            .mark_dispatched("op-a".into(), "a".into(), lease.fence)
            .await
            .is_err()
    );
    assert!(
        ledger
            .finish("op-a".into(), "b".into(), lease.fence, "c".repeat(64))
            .await
            .is_err()
    );
    clock.0.fetch_add(60_001, Ordering::SeqCst);
    drop(ledger);
    let ledger = WorkerLedger::open(StateStore::open_with_clock(&path, clock.clone()).unwrap())
        .await
        .unwrap();
    ledger
        .heartbeat("b".into(), sample(clock.now_ms()))
        .await
        .unwrap();
    assert_eq!(
        ledger.status("op-a".into()).await.unwrap().unwrap().state,
        "uncertain"
    );
    assert!(ledger.reserve(request("op-b", "b", "atlas")).await.is_err());
    assert!(
        ledger
            .finish("op-a".into(), "a".into(), lease.fence, "c".repeat(64))
            .await
            .is_err()
    );
    ledger
        .reconcile_stopped(
            "op-a".into(),
            "a".into(),
            lease.fence,
            "operator confirmed stopped invocation".into(),
        )
        .await
        .unwrap();
    let second = ledger.reserve(request("op-b", "b", "atlas")).await.unwrap();
    assert!(second.fence > lease.fence);
    ledger
        .mark_dispatched("op-b".into(), "b".into(), second.fence)
        .await
        .unwrap();
    ledger.revoke("b".into()).await.unwrap();
    assert_eq!(
        ledger.status("op-b".into()).await.unwrap().unwrap().state,
        "uncertain"
    );
    assert!(
        ledger
            .renew("op-b".into(), "b".into(), second.fence)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn resource_grants_and_fresh_samples_are_required() {
    let root = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(50_000)));
    let ledger = WorkerLedger::open(
        StateStore::open_with_clock(root.path().join("state.sqlite"), clock.clone()).unwrap(),
    )
    .await
    .unwrap();
    ledger
        .register("a".into(), 1, vec!["atlas".into(), "other".into()])
        .await
        .unwrap();
    assert!(ledger.reserve(request("op", "a", "atlas")).await.is_err());
    assert!(
        ledger
            .heartbeat("a".into(), sample(49_999 - 30_000))
            .await
            .is_err()
    );
    assert!(ledger.heartbeat("a".into(), sample(50_001)).await.is_err());
    ledger.heartbeat("a".into(), sample(50_000)).await.unwrap();
    let mut oversized = request("large", "a", "atlas");
    oversized.demand.memory_mib = 2048;
    assert!(ledger.reserve(oversized).await.is_err());
    let lease = ledger.reserve(request("op", "a", "atlas")).await.unwrap();
    assert!(
        ledger
            .reserve(request("other-op", "a", "other"))
            .await
            .is_err()
    );
    ledger
        .mark_dispatched("op".into(), "a".into(), lease.fence)
        .await
        .unwrap();
    ledger
        .finish("op".into(), "a".into(), lease.fence, "c".repeat(64))
        .await
        .unwrap();
    assert_eq!(
        ledger.status("op".into()).await.unwrap().unwrap().state,
        "completed"
    );
    assert!(
        ledger
            .reserve(request("other-op", "a", "other"))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn enrollment_pins_identity_and_rejects_replay_after_restart() {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use goblins_core::{
        projects::{ProjectService, RegisterProject},
        worker_ledger::{WorkerEnrollment, WorkerMessage, WorkerUpdate, enrollment_challenge},
    };

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.sqlite");
    let store = StateStore::open(&path).unwrap();
    let projects = ProjectService::open(store.clone(), root.path().to_owned())
        .await
        .unwrap();
    projects
        .register(RegisterProject {
            id: "atlas".into(),
            name: "Atlas".into(),
            cwd: root.path().to_owned(),
        })
        .await
        .unwrap();
    let ledger = WorkerLedger::open(store).await.unwrap();
    let key = Ed25519KeyPair::from_seed_unchecked(&[19; 32]).unwrap();
    let wrong_key = Ed25519KeyPair::from_seed_unchecked(&[20; 32]).unwrap();
    let enrollment = WorkerEnrollment {
        worker_id: "worker-a".into(),
        public_key: hex::encode(key.public_key().as_ref()),
        project_ids: vec!["atlas".into()],
        max_jobs: 2,
    };
    let ticket = ledger.issue_enrollment(enrollment).await.unwrap();
    let challenge = enrollment_challenge(&ticket.enrollment_id, &ticket.code);
    assert!(
        ledger
            .redeem_enrollment(
                ticket.enrollment_id.clone(),
                ticket.code.clone(),
                hex::encode(wrong_key.sign(&challenge).as_ref()),
            )
            .await
            .is_err()
    );
    ledger
        .redeem_enrollment(
            ticket.enrollment_id.clone(),
            ticket.code.clone(),
            hex::encode(key.sign(&challenge).as_ref()),
        )
        .await
        .unwrap();
    assert!(
        ledger
            .redeem_enrollment(
                ticket.enrollment_id.clone(),
                ticket.code,
                hex::encode(key.sign(&challenge).as_ref()),
            )
            .await
            .is_err()
    );

    let mut message = WorkerMessage {
        enrollment_id: ticket.enrollment_id,
        sequence: 1,
        update: WorkerUpdate::Heartbeat(sample(goblins_core::state::now_ms())),
    };
    let proof = hex::encode(key.sign(&message.signing_bytes().unwrap()).as_ref());
    let wrong_proof = hex::encode(wrong_key.sign(&message.signing_bytes().unwrap()).as_ref());
    assert!(
        ledger
            .apply_signed_update(message.clone(), wrong_proof)
            .await
            .is_err()
    );
    assert!(
        ledger
            .reserve(request("op", "worker-a", "atlas"))
            .await
            .is_err()
    );
    ledger
        .apply_signed_update(message.clone(), proof.clone())
        .await
        .unwrap();
    let lease = ledger
        .reserve(request("op", "worker-a", "atlas"))
        .await
        .unwrap();
    assert!(
        ledger
            .reserve(request("out-of-scope", "worker-a", "other"))
            .await
            .is_err()
    );

    drop(ledger);
    let ledger = WorkerLedger::open(StateStore::open(path).unwrap())
        .await
        .unwrap();
    assert!(
        ledger
            .apply_signed_update(message.clone(), proof)
            .await
            .is_err()
    );
    ledger
        .mark_dispatched("op".into(), "worker-a".into(), lease.fence)
        .await
        .unwrap();
    message.sequence = 2;
    message.update = WorkerUpdate::Complete {
        operation_id: "op".into(),
        fence: lease.fence,
        receipt_digest: "c".repeat(64),
    };
    let proof = hex::encode(key.sign(&message.signing_bytes().unwrap()).as_ref());
    let mut tampered = message.clone();
    tampered.sequence = 3;
    assert!(
        ledger
            .apply_signed_update(tampered, proof.clone())
            .await
            .is_err()
    );
    ledger.revoke("worker-a".into()).await.unwrap();
    assert!(ledger.apply_signed_update(message, proof).await.is_err());
    assert_eq!(
        ledger.status("op".into()).await.unwrap().unwrap().state,
        "uncertain"
    );
}
