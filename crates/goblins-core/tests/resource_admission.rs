use goblins_core::resources::{
    EnforcementCapabilities, EnforcementMode, ResourceError, ResourceMonitor, ResourcePolicy,
    ResourceRequest, ResourceSnapshot, WaitCode, admit, admit_scoped, prepare_launch, scope_name,
    stop_enforced_job,
};
use std::path::PathBuf;

const GIB: u64 = 1024 * 1024 * 1024;
const NOW: i64 = 10_000;
const LAUNCH: &str = "16291c4b-1f60-48d0-b63c-4ea333115c14";

fn snapshot() -> ResourceSnapshot {
    ResourceSnapshot {
        measured_at_ms: NOW,
        total_memory_bytes: Some(32 * GIB),
        available_memory_bytes: Some(24 * GIB),
        logical_cpus: Some(8),
        cpu_usage_percent: Some(25.0),
        disk_path: PathBuf::from("/projects/example"),
        disk_mount: Some(PathBuf::from("/")),
        disk_available_bytes: Some(100 * GIB),
        measurement_scope: "execution_environment".into(),
        notes: Vec::new(),
    }
}

fn request(memory_gib: u64) -> ResourceRequest {
    ResourceRequest {
        memory_bytes: memory_gib * GIB,
        ..ResourceRequest::default()
    }
}

fn limits() -> EnforcementCapabilities {
    EnforcementCapabilities {
        available: true,
        backend: Some("systemd_user_scope".into()),
        reason: None,
        systemd_run: Some("/usr/bin/systemd-run".into()),
        systemctl: Some("/usr/bin/systemctl".into()),
    }
}

#[test]
fn queued_job_becomes_ready_after_reservation_released() {
    let policy = ResourcePolicy {
        memory_budget_bytes: Some(16 * GIB),
        ..ResourcePolicy::default()
    };
    let active = vec![request(8), request(4)];
    let queued = request(6);
    let decision = admit(&snapshot(), &policy, &active, &queued, NOW).unwrap();
    assert!(!decision.ready);
    let reason = decision
        .reasons
        .iter()
        .find(|reason| reason.code == WaitCode::MemoryBudget)
        .unwrap();
    assert_eq!(reason.requested, Some(6 * GIB));
    assert_eq!(reason.available, Some(4 * GIB));
    let after_release = admit(&snapshot(), &policy, &active[1..], &queued, NOW).unwrap();
    assert!(after_release.ready, "{:?}", after_release.reasons);
}

#[test]
fn observed_job_memory_is_not_subtracted_twice() {
    let observed = ResourceSnapshot {
        available_memory_bytes: Some(20 * GIB),
        ..snapshot()
    };
    let decision = admit(
        &observed,
        &ResourcePolicy::default(),
        &[request(12)],
        &request(6),
        NOW,
    )
    .unwrap();
    assert!(decision.ready, "{:?}", decision.reasons);
    assert_eq!(decision.budget.memory_reserved_bytes, 12 * GIB);
    assert_eq!(
        decision.budget.memory_available_for_jobs_bytes,
        Some(12 * GIB)
    );
}

#[test]
fn external_memory_pressure_blocks_even_when_reservation_budget_is_free() {
    let observed = ResourceSnapshot {
        available_memory_bytes: Some(9 * GIB),
        ..snapshot()
    };
    let decision = admit(&observed, &ResourcePolicy::default(), &[], &request(2), NOW).unwrap();
    assert!(!decision.ready);
    assert!(
        decision
            .reasons
            .iter()
            .any(|reason| reason.code == WaitCode::MemoryHeadroom)
    );
    assert!(
        !decision
            .reasons
            .iter()
            .any(|reason| reason.code == WaitCode::MemoryBudget)
    );
}

#[test]
fn all_unknown_required_measurements_fail_closed() {
    let unknown = ResourceSnapshot {
        total_memory_bytes: None,
        available_memory_bytes: None,
        logical_cpus: None,
        disk_available_bytes: None,
        ..snapshot()
    };
    let decision = admit(&unknown, &ResourcePolicy::default(), &[], &request(1), NOW).unwrap();
    assert!(!decision.ready);
    assert!(
        decision
            .reasons
            .iter()
            .all(|reason| reason.code == WaitCode::UnknownMeasurement)
    );
    assert_eq!(decision.reasons.len(), 4);
}

#[test]
fn old_future_and_overflowing_timestamps_fail_closed() {
    for measured_at_ms in [NOW - 5_001, NOW + 1, -1, i64::MIN] {
        let observed = ResourceSnapshot {
            measured_at_ms,
            ..snapshot()
        };
        let decision = admit(&observed, &ResourcePolicy::default(), &[], &request(1), NOW).unwrap();
        assert!(!decision.ready);
        assert!(
            decision
                .reasons
                .iter()
                .any(|reason| reason.code == WaitCode::StaleSnapshot)
        );
    }
    let at_boundary = ResourceSnapshot {
        measured_at_ms: NOW - 5_000,
        ..snapshot()
    };
    assert!(
        admit(
            &at_boundary,
            &ResourcePolicy::default(),
            &[],
            &request(1),
            NOW
        )
        .unwrap()
        .ready
    );
}

#[test]
fn zero_or_inconsistent_hardware_measurements_do_not_authorize_work() {
    for observed in [
        ResourceSnapshot {
            total_memory_bytes: Some(0),
            ..snapshot()
        },
        ResourceSnapshot {
            available_memory_bytes: Some(33 * GIB),
            ..snapshot()
        },
        ResourceSnapshot {
            logical_cpus: Some(0),
            ..snapshot()
        },
    ] {
        let decision = admit(&observed, &ResourcePolicy::default(), &[], &request(1), NOW).unwrap();
        assert!(!decision.ready);
        assert!(
            decision
                .reasons
                .iter()
                .any(|reason| reason.code == WaitCode::UnknownMeasurement)
        );
    }
}

#[test]
fn concurrency_and_cpu_slots_are_independent_of_cpu_sample() {
    let policy = ResourcePolicy {
        max_concurrent_jobs: 2,
        cpu_slot_budget: Some(2),
        ..ResourcePolicy::default()
    };
    let active = [request(1), request(1)];
    let observed = ResourceSnapshot {
        cpu_usage_percent: Some(0.0),
        ..snapshot()
    };
    let decision = admit(&observed, &policy, &active, &request(1), NOW).unwrap();
    assert!(!decision.ready);
    assert!(
        decision
            .reasons
            .iter()
            .any(|reason| reason.code == WaitCode::Concurrency)
    );
    assert!(
        decision
            .reasons
            .iter()
            .any(|reason| reason.code == WaitCode::CpuSlots)
    );
    let busy = ResourceSnapshot {
        cpu_usage_percent: Some(100.0),
        ..snapshot()
    };
    assert!(admit(&busy, &policy, &[], &request(1), NOW).unwrap().ready);
}

#[test]
fn explicit_budgets_cannot_claim_more_than_environment_capacity() {
    let policy = ResourcePolicy {
        memory_budget_bytes: Some(u64::MAX),
        cpu_slot_budget: Some(u32::MAX),
        ..ResourcePolicy::default()
    };
    let decision = admit(&snapshot(), &policy, &[], &request(1), NOW).unwrap();
    assert_eq!(decision.budget.memory_budget_bytes, Some(24 * GIB));
    assert_eq!(decision.budget.cpu_slot_budget, Some(8));
}

#[test]
fn scoped_disk_accounting_keeps_other_projects_cpu_and_memory_reservations() {
    let observed = ResourceSnapshot {
        disk_available_bytes: Some(4 * GIB),
        ..snapshot()
    };
    let active = vec![ResourceRequest {
        disk_bytes: 3 * GIB,
        ..request(16)
    }];
    let queued = ResourceRequest {
        disk_bytes: GIB,
        ..request(2)
    };
    let conservative = admit(&observed, &ResourcePolicy::default(), &active, &queued, NOW).unwrap();
    assert!(!conservative.ready);
    assert!(
        conservative
            .reasons
            .iter()
            .any(|reason| reason.code == WaitCode::DiskSpace)
    );
    // The active job is on another filesystem. CPU and memory still count.
    let scoped = admit_scoped(
        &observed,
        &ResourcePolicy::default(),
        &active,
        &queued,
        0,
        NOW,
    )
    .unwrap();
    assert!(scoped.ready, "{:?}", scoped.reasons);
    assert_eq!(scoped.budget.memory_reserved_bytes, 16 * GIB);
    assert_eq!(scoped.budget.cpu_slots_reserved, 1);
    assert_eq!(scoped.budget.disk_reserved_bytes, 0);
}

#[test]
fn disk_floor_blocks_even_zero_future_writes() {
    let observed = ResourceSnapshot {
        disk_available_bytes: Some(GIB - 1),
        ..snapshot()
    };
    let queued = ResourceRequest {
        disk_bytes: 0,
        ..request(1)
    };
    let decision = admit(&observed, &ResourcePolicy::default(), &[], &queued, NOW).unwrap();
    assert!(!decision.ready);
    assert!(
        decision
            .reasons
            .iter()
            .any(|reason| reason.code == WaitCode::DiskSpace)
    );
}

#[test]
fn invalid_requests_and_policies_are_rejected() {
    for queued in [
        ResourceRequest {
            memory_bytes: 0,
            ..request(1)
        },
        ResourceRequest {
            cpu_slots: 0,
            ..request(1)
        },
        ResourceRequest {
            max_processes: 0,
            ..request(1)
        },
        ResourceRequest {
            memory_bytes: u64::MAX,
            ..request(1)
        },
    ] {
        assert!(matches!(
            admit(&snapshot(), &ResourcePolicy::default(), &[], &queued, NOW),
            Err(ResourceError::Invalid(_))
        ));
    }
    for policy in [
        ResourcePolicy {
            max_concurrent_jobs: 0,
            ..ResourcePolicy::default()
        },
        ResourcePolicy {
            host_memory_reserve_percent: 101,
            ..ResourcePolicy::default()
        },
        ResourcePolicy {
            max_snapshot_age_ms: 0,
            ..ResourcePolicy::default()
        },
        ResourcePolicy {
            cpu_slot_budget: Some(0),
            ..ResourcePolicy::default()
        },
    ] {
        assert!(matches!(
            admit(&snapshot(), &policy, &[], &request(1), NOW),
            Err(ResourceError::Invalid(_))
        ));
    }
}

#[test]
fn reservation_addition_overflows_fail_closed() {
    let enormous = ResourceRequest {
        memory_bytes: i64::MAX as u64,
        ..request(1)
    };
    assert!(matches!(
        admit(
            &snapshot(),
            &ResourcePolicy::default(),
            &[enormous.clone(), enormous.clone(), enormous],
            &request(1),
            NOW
        ),
        Err(ResourceError::Overflow(_))
    ));
    let cpu = ResourceRequest {
        cpu_slots: u32::MAX,
        ..request(1)
    };
    assert!(matches!(
        admit(
            &snapshot(),
            &ResourcePolicy::default(),
            &[cpu.clone(), cpu],
            &request(1),
            NOW
        ),
        Err(ResourceError::Overflow(_))
    ));
}

#[test]
fn required_enforcement_preserves_literal_job_arguments_and_limits_actual_job() {
    let argv = vec![
        "/usr/bin/agent".into(),
        "a b".into(),
        "${SECRET}".into(),
        "$(touch never)".into(),
        "`never`".into(),
        "*.rs".into(),
    ];
    let request = ResourceRequest {
        cpu_slots: 2,
        enforcement: EnforcementMode::Required,
        ..request(3)
    };
    let wrapped = prepare_launch(&argv, LAUNCH, &request, &limits()).unwrap();
    assert_eq!(wrapped[0], "/usr/bin/systemd-run");
    assert!(wrapped.iter().any(|arg| arg == "--scope"));
    assert!(wrapped.iter().any(|arg| arg == "--expand-environment=no"));
    assert!(
        wrapped
            .iter()
            .any(|arg| arg == &format!("--property=MemoryMax={}", 3 * GIB))
    );
    assert!(wrapped.iter().any(|arg| arg == "--property=CPUQuota=200%"));
    assert!(wrapped.iter().any(|arg| arg == "--property=TasksMax=512"));
    let delimiter = wrapped.iter().position(|arg| arg == "--").unwrap();
    assert_eq!(&wrapped[delimiter + 1..], argv.as_slice());
    assert!(!wrapped.iter().any(|arg| arg == "hc"));
}

#[test]
fn unavailable_hard_limits_never_silently_downgrade() {
    let unavailable = EnforcementCapabilities::unavailable("native macOS admission only");
    let argv = vec!["/usr/bin/agent".into()];
    let required = ResourceRequest {
        enforcement: EnforcementMode::Required,
        ..request(1)
    };
    assert!(matches!(
        prepare_launch(&argv, LAUNCH, &required, &unavailable),
        Err(ResourceError::EnforcementUnavailable(_))
    ));
    assert_eq!(
        prepare_launch(&argv, LAUNCH, &request(1), &unavailable).unwrap(),
        argv
    );
}

#[test]
fn scope_identity_requires_unique_launch_uuid_and_cannot_inject_unit_flags() {
    assert_eq!(
        scope_name(LAUNCH).unwrap(),
        scope_name(&LAUNCH.to_uppercase()).unwrap()
    );
    assert_ne!(
        scope_name(LAUNCH).unwrap(),
        scope_name("26291c4b-1f60-48d0-b63c-4ea333115c14").unwrap()
    );
    assert!(scope_name("task-name").is_err());
    assert!(scope_name("--all").is_err());
    assert!(scope_name("../../user.slice").is_err());
}

#[test]
fn a_monitor_sample_keeps_unknowns_explicit_and_never_claims_physical_host_measurements() {
    let project = tempfile::tempdir().unwrap();
    let sample = ResourceMonitor::new().snapshot(project.path());
    assert!(sample.measured_at_ms > 0);
    assert!(
        sample
            .measurement_scope
            .starts_with("execution_environment")
    );
    assert_eq!(
        sample.cpu_usage_percent, None,
        "first CPU sample has no baseline"
    );
    if let (Some(available), Some(total)) =
        (sample.available_memory_bytes, sample.total_memory_bytes)
    {
        assert!(available <= total);
    }
    let missing = ResourceMonitor::new().snapshot(&project.path().join("does-not-exist"));
    assert_eq!(missing.disk_available_bytes, None);
}

#[cfg(unix)]
fn fake_systemctl(script: &str) -> (tempfile::TempDir, EnforcementCapabilities) {
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        sync::OnceLock,
    };
    static EXECUTABLE_DIRECTORY: OnceLock<tempfile::TempDir> = OnceLock::new();
    let executable_directory = EXECUTABLE_DIRECTORY.get_or_init(|| {
        let dir = tempfile::Builder::new()
            .prefix("goblins-systemctl-peer-")
            .tempdir()
            .unwrap();
        let binary = dir.path().join("systemctl");
        // Only this shared dispatcher is executable. The sourced per-test
        // script is data, so concurrent forks cannot retain an executable's
        // writable descriptor and make another launch fail with ETXTBSY.
        std::fs::write(&binary, "#!/bin/sh\n. \"$0.script\"\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o500)).unwrap();
        dir
    });
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("systemctl");
    std::fs::write(dir.path().join("systemctl.script"), script).unwrap();
    symlink(executable_directory.path().join("systemctl"), &binary).unwrap();
    let capabilities = EnforcementCapabilities {
        systemctl: Some(binary),
        ..limits()
    };
    (dir, capabilities)
}

#[cfg(unix)]
#[tokio::test]
async fn cleanup_releases_an_already_collected_scope_but_keeps_unknown_ownership() {
    let (_dir, collected) =
        fake_systemctl("if [ \"$2\" = show ]; then printf 'not-found\\n'; fi\nexit 5");
    stop_enforced_job(LAUNCH, &collected).await.unwrap();
    let (_dir, unreachable) =
        fake_systemctl("printf 'Failed to connect to user bus\\n' >&2\nexit 1");
    assert!(stop_enforced_job(LAUNCH, &unreachable).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn cleanup_only_addresses_the_unique_scope() {
    let (dir, capabilities) = fake_systemctl("printf '%s\\n' \"$@\" > \"$0.args\"\nexit 0");
    stop_enforced_job(LAUNCH, &capabilities).await.unwrap();
    let args = std::fs::read_to_string(dir.path().join("systemctl.args")).unwrap();
    assert_eq!(
        args,
        format!("--user\nstop\n--\n{}\n", scope_name(LAUNCH).unwrap())
    );
}

#[cfg(unix)]
#[tokio::test]
async fn excessive_manager_output_is_bounded_and_preserves_the_reservation() {
    let (_dir, noisy) = fake_systemctl(
        "while :; do printf 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'; done",
    );
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        stop_enforced_job(LAUNCH, &noisy),
    )
    .await
    .unwrap();
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("exceeded its bound")
    );
}
