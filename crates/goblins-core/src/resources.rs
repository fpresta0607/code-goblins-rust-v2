//! Resource measurements and admission policy, independent of a coding harness.
//!
//! Reservations are scheduling estimates, not measurements or OS limits.
//! Memory reservation capacity and observed free-memory headroom are checked
//! separately, so already-used job memory is not subtracted a second time.
//! The default disk check conservatively counts reservations on every volume;
//! callers with a mount-aware ledger can use `admit_scoped` instead.
//!
//! Linux enforcement wraps the *job* submitted to Herdr, never the `hc` client.
//! A successful capability probe only identifies the supported mechanism.
//! systemd must accept the scope before the requested executable can start.
//! These resource limits are not a security sandbox against a hostile job.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Component, Path, PathBuf},
    process::{Output, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use sysinfo::{Disks, System};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt};

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_COMMAND_OUTPUT: usize = 16 * 1024;

#[derive(Debug, Error)]
pub enum ResourceError {
    #[error("invalid resource configuration: {0}")]
    Invalid(String),
    #[error("resource reservation overflow: {0}")]
    Overflow(String),
    #[error("required resource limits are unavailable: {0}")]
    EnforcementUnavailable(String),
    #[error("resource operation failed: {0}")]
    Operation(String),
}

pub type Result<T> = std::result::Result<T, ResourceError>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResourceSnapshot {
    pub measured_at_ms: i64,
    pub total_memory_bytes: Option<u64>,
    pub available_memory_bytes: Option<u64>,
    pub logical_cpus: Option<u32>,
    /// Informational. A single CPU sample does not decide admission.
    pub cpu_usage_percent: Option<f32>,
    pub disk_path: PathBuf,
    pub disk_mount: Option<PathBuf>,
    pub disk_available_bytes: Option<u64>,
    /// A VM/WSL sample describes that environment, not its physical host.
    pub measurement_scope: String,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Reuse this instance so CPU utilization can be calculated between samples.
pub struct ResourceMonitor {
    system: Option<System>,
    disks: Option<Disks>,
    last_cpu_sample: Option<Instant>,
}

impl Default for ResourceMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceMonitor {
    pub fn new() -> Self {
        Self {
            system: System::new().ok(),
            disks: Disks::new().ok(),
            last_cpu_sample: None,
        }
    }

    pub fn snapshot(&mut self, cwd: &Path) -> ResourceSnapshot {
        let mut snapshot = ResourceSnapshot {
            measured_at_ms: now_ms(),
            total_memory_bytes: None,
            available_memory_bytes: None,
            logical_cpus: None,
            cpu_usage_percent: None,
            disk_path: cwd.to_path_buf(),
            disk_mount: None,
            disk_available_bytes: None,
            measurement_scope: "execution_environment".into(),
            notes: Vec::new(),
        };
        if let Some(system) = &mut self.system {
            system.refresh_memory();
            let sample_at = Instant::now();
            let cpu_ready = self.last_cpu_sample.is_some_and(|last| {
                sample_at.duration_since(last) >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL
            });
            if self.last_cpu_sample.is_none() || cpu_ready {
                system.refresh_cpu_usage();
                self.last_cpu_sample = Some(sample_at);
            }
            let total = system.total_memory();
            if total > 0 {
                snapshot.total_memory_bytes = Some(total);
                snapshot.available_memory_bytes = Some(system.available_memory().min(total));
                if let Some(limits) = system.cgroup_limits()
                    && limits.total_memory > 0
                    && limits.total_memory < total
                {
                    snapshot.total_memory_bytes = Some(limits.total_memory);
                    snapshot.available_memory_bytes = Some(
                        limits
                            .free_memory
                            .min(limits.total_memory)
                            .min(system.available_memory()),
                    );
                    snapshot.measurement_scope = "execution_environment_cgroup".into();
                }
            }
            // Rust's available_parallelism accounts for supported affinity and
            // cgroup restrictions; never advertise more than the visible CPUs.
            let visible = u32::try_from(system.cpus().len())
                .ok()
                .filter(|value| *value > 0);
            let permitted = std::thread::available_parallelism()
                .ok()
                .and_then(|value| u32::try_from(value.get()).ok());
            snapshot.logical_cpus = match (visible, permitted) {
                (Some(visible), Some(permitted)) => Some(visible.min(permitted)),
                (value, _) => value,
            };
            if cpu_ready {
                let usage = system.global_cpu_usage();
                if usage.is_finite() && (0.0..=100.0).contains(&usage) {
                    snapshot.cpu_usage_percent = Some(usage);
                }
            }
        } else {
            snapshot
                .notes
                .push("System measurements are unavailable".into());
        }
        let canonical = cwd.canonicalize().ok().filter(|path| path.is_dir());
        if let (Some(disks), Some(path)) = (&mut self.disks, canonical) {
            snapshot.disk_path = path.clone();
            disks.refresh(true);
            if let Some(disk) = disks
                .iter_mut()
                .filter(|disk| matches_filesystem(&path, disk.mount_point()))
                .max_by_key(|disk| {
                    (
                        path.starts_with(disk.mount_point()),
                        disk.mount_point().components().count(),
                    )
                })
                && disk.refresh()
            {
                snapshot.disk_mount = Some(disk.mount_point().to_path_buf());
                snapshot.disk_available_bytes = Some(disk.available_space());
            }
        }
        if snapshot.disk_available_bytes.is_none() {
            snapshot
                .notes
                .push("Available disk space for the project could not be measured".into());
        }
        // Reading a VM's totals cannot establish physical host headroom.
        snapshot.notes.push("Measurements describe the local execution environment; VM/WSL host capacity is separate".into());
        snapshot.measured_at_ms = now_ms();
        snapshot
    }
}

// Match the actual filesystem, rather than accidentally measuring a parent
// volume when an excluded network mount is nested beneath it. Device identity
// also handles macOS APFS firmlinks whose displayed paths are outside the
// underlying data volume's mount-point prefix.
pub const WARN_FLOOR_MULTIPLE: u64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskLevel {
    Ok,
    Warn,
    Hold,
    Unknown,
}

pub fn disk_level(free_bytes: Option<u64>, floor_bytes: u64) -> DiskLevel {
    match free_bytes {
        None => DiskLevel::Unknown,
        Some(free) if free < floor_bytes => DiskLevel::Hold,
        Some(free) if free < floor_bytes.saturating_mul(WARN_FLOOR_MULTIPLE) => DiskLevel::Warn,
        Some(_) => DiskLevel::Ok,
    }
}

pub fn free_bytes_at(path: &Path) -> Option<u64> {
    let path = path.canonicalize().ok()?;
    let disks = Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|disk| matches_filesystem(&path, disk.mount_point()))
        .max_by_key(|disk| {
            (
                path.starts_with(disk.mount_point()),
                disk.mount_point().components().count(),
            )
        })
        .map(|disk| disk.available_space())
}

fn matches_filesystem(path: &Path, mount: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (path.metadata(), mount.metadata()) {
            (Ok(path), Ok(mount)) => path.dev() == mount.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        path.starts_with(mount)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ResourcePolicy {
    pub host_memory_reserve_bytes: u64,
    pub host_memory_reserve_percent: u8,
    pub memory_budget_bytes: Option<u64>,
    pub cpu_slot_budget: Option<u32>,
    pub max_concurrent_jobs: u32,
    pub disk_floor_bytes: u64,
    pub max_snapshot_age_ms: u64,
}

impl Default for ResourcePolicy {
    fn default() -> Self {
        Self {
            host_memory_reserve_bytes: GIB,
            host_memory_reserve_percent: 25,
            memory_budget_bytes: None,
            cpu_slot_budget: None,
            max_concurrent_jobs: 4,
            disk_floor_bytes: GIB,
            max_snapshot_age_ms: 5_000,
        }
    }
}

impl ResourcePolicy {
    pub fn validate(&self) -> Result<()> {
        if self.host_memory_reserve_percent > 100 {
            return Err(ResourceError::Invalid(
                "memory reserve percentage exceeds 100".into(),
            ));
        }
        if self.max_concurrent_jobs == 0 || self.max_snapshot_age_ms == 0 {
            return Err(ResourceError::Invalid(
                "job count and snapshot age must be positive".into(),
            ));
        }
        if self.memory_budget_bytes == Some(0) || self.cpu_slot_budget == Some(0) {
            return Err(ResourceError::Invalid(
                "explicit memory and CPU budgets must be positive".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EnforcementMode {
    #[default]
    AdmissionOnly,
    Required,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceRequest {
    pub memory_bytes: u64,
    pub cpu_slots: u32,
    pub disk_bytes: u64,
    pub max_processes: u32,
    pub enforcement: EnforcementMode,
}

impl Default for ResourceRequest {
    fn default() -> Self {
        Self {
            memory_bytes: 2 * GIB,
            cpu_slots: 1,
            disk_bytes: 256 * MIB,
            max_processes: 512,
            enforcement: EnforcementMode::AdmissionOnly,
        }
    }
}

impl ResourceRequest {
    pub fn validate(&self) -> Result<()> {
        if self.memory_bytes == 0 || self.cpu_slots == 0 || self.max_processes == 0 {
            return Err(ResourceError::Invalid(
                "memory, CPU slots, and process count must be positive".into(),
            ));
        }
        if self.memory_bytes > i64::MAX as u64 || self.disk_bytes > i64::MAX as u64 {
            return Err(ResourceError::Invalid(
                "byte reservations exceed the supported range".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResourceBudget {
    pub host_memory_reserve_bytes: Option<u64>,
    pub memory_budget_bytes: Option<u64>,
    pub memory_reserved_bytes: u64,
    pub memory_available_for_jobs_bytes: Option<u64>,
    pub cpu_slot_budget: Option<u32>,
    pub cpu_slots_reserved: u32,
    pub active_jobs: usize,
    pub max_concurrent_jobs: u32,
    pub disk_reserved_bytes: u64,
    pub disk_available_for_jobs_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WaitCode {
    StaleSnapshot,
    UnknownMeasurement,
    Concurrency,
    MemoryBudget,
    MemoryHeadroom,
    CpuSlots,
    DiskSpace,
    ProjectWriter,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WaitReason {
    pub code: WaitCode,
    pub message: String,
    pub requested: Option<u64>,
    pub available: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Admission {
    pub ready: bool,
    pub reasons: Vec<WaitReason>,
    pub budget: ResourceBudget,
}

/// Conservatively reserves disk capacity across all active jobs, including
/// jobs on other disks. `admit_scoped` removes that deliberate overrestriction.
pub fn admit(
    snapshot: &ResourceSnapshot,
    policy: &ResourcePolicy,
    active: &[ResourceRequest],
    request: &ResourceRequest,
    now_ms: i64,
) -> Result<Admission> {
    let disk_reserved_bytes = active.iter().try_fold(0_u64, |sum, item| {
        sum.checked_add(item.disk_bytes)
            .ok_or_else(|| ResourceError::Overflow("disk bytes".into()))
    })?;
    admit_scoped(
        snapshot,
        policy,
        active,
        request,
        disk_reserved_bytes,
        now_ms,
    )
}

/// Pass all active jobs for CPU/memory accounting, but sum disk reservations
/// only for the filesystem identified by `snapshot.disk_mount` when known.
/// Disk reservations describe *additional future writes*. Reconcile those
/// reservations as files are materialized, or retain a conservative estimate.
pub fn admit_scoped(
    snapshot: &ResourceSnapshot,
    policy: &ResourcePolicy,
    active: &[ResourceRequest],
    request: &ResourceRequest,
    disk_reserved_bytes: u64,
    now_ms: i64,
) -> Result<Admission> {
    policy.validate()?;
    request.validate()?;
    let mut memory_reserved_bytes = 0_u64;
    let mut cpu_slots_reserved = 0_u32;
    for item in active {
        item.validate()?;
        memory_reserved_bytes = memory_reserved_bytes
            .checked_add(item.memory_bytes)
            .ok_or_else(|| ResourceError::Overflow("memory bytes".into()))?;
        cpu_slots_reserved = cpu_slots_reserved
            .checked_add(item.cpu_slots)
            .ok_or_else(|| ResourceError::Overflow("CPU slots".into()))?;
    }
    let mut reasons = Vec::new();
    let age = now_ms
        .checked_sub(snapshot.measured_at_ms)
        .and_then(|age| u64::try_from(age).ok());
    if now_ms < 0
        || snapshot.measured_at_ms < 0
        || age.is_none_or(|age| age > policy.max_snapshot_age_ms)
    {
        reasons.push(WaitReason {
            code: WaitCode::StaleSnapshot,
            message: "Waiting for a fresh resource measurement".into(),
            requested: None,
            available: age,
        });
    }
    if active.len() >= policy.max_concurrent_jobs as usize {
        reasons.push(WaitReason {
            code: WaitCode::Concurrency,
            message: "Waiting for a running job to release a concurrency slot".into(),
            requested: Some(1),
            available: Some(0),
        });
    }
    let total_memory = snapshot.total_memory_bytes.filter(|value| *value > 0);
    let host_reserve = total_memory.map(|total| {
        let percentage =
            (u128::from(total) * u128::from(policy.host_memory_reserve_percent) / 100) as u64;
        policy.host_memory_reserve_bytes.max(percentage).min(total)
    });
    let memory_budget = total_memory.zip(host_reserve).map(|(total, reserve)| {
        policy
            .memory_budget_bytes
            .unwrap_or(total - reserve)
            .min(total - reserve)
    });
    let memory_capacity = memory_budget.map(|budget| budget.saturating_sub(memory_reserved_bytes));
    let memory_headroom = snapshot
        .available_memory_bytes
        .zip(total_memory)
        .filter(|(available, total)| available <= total)
        .zip(host_reserve)
        .map(|((available, _), reserve)| available.saturating_sub(reserve));
    check_capacity(
        &mut reasons,
        WaitCode::MemoryBudget,
        "memory reservation budget",
        request.memory_bytes,
        memory_capacity,
    );
    check_capacity(
        &mut reasons,
        WaitCode::MemoryHeadroom,
        "available memory after the system reserve",
        request.memory_bytes,
        memory_headroom,
    );
    let cpu_budget = snapshot
        .logical_cpus
        .filter(|value| *value > 0)
        .map(|cpus| {
            policy
                .cpu_slot_budget
                .unwrap_or(cpus.saturating_sub(1).max(1))
                .min(cpus)
        });
    check_capacity(
        &mut reasons,
        WaitCode::CpuSlots,
        "CPU reservation slots",
        u64::from(request.cpu_slots),
        cpu_budget.map(|budget| u64::from(budget.saturating_sub(cpu_slots_reserved))),
    );
    let disk_capacity = snapshot.disk_available_bytes.map(|available| {
        available
            .saturating_sub(policy.disk_floor_bytes)
            .saturating_sub(disk_reserved_bytes)
    });
    if let Some(available) = snapshot.disk_available_bytes
        && available < policy.disk_floor_bytes
    {
        reasons.push(WaitReason {
            code: WaitCode::DiskSpace,
            message: "Waiting for the minimum free disk space required by policy".into(),
            requested: Some(policy.disk_floor_bytes),
            available: Some(available),
        });
    } else {
        check_capacity(
            &mut reasons,
            WaitCode::DiskSpace,
            "disk capacity after the free-space reserve",
            request.disk_bytes,
            disk_capacity,
        );
    }
    Ok(Admission {
        ready: reasons.is_empty(),
        reasons,
        budget: ResourceBudget {
            host_memory_reserve_bytes: host_reserve,
            memory_budget_bytes: memory_budget,
            memory_reserved_bytes,
            memory_available_for_jobs_bytes: memory_capacity
                .zip(memory_headroom)
                .map(|(a, b)| a.min(b)),
            cpu_slot_budget: cpu_budget,
            cpu_slots_reserved,
            active_jobs: active.len(),
            max_concurrent_jobs: policy.max_concurrent_jobs,
            disk_reserved_bytes,
            disk_available_for_jobs_bytes: disk_capacity,
        },
    })
}

fn check_capacity(
    reasons: &mut Vec<WaitReason>,
    code: WaitCode,
    label: &str,
    requested: u64,
    available: Option<u64>,
) {
    match available {
        None => reasons.push(WaitReason {
            code: WaitCode::UnknownMeasurement,
            message: format!("Waiting for a measurement of {label}"),
            requested: Some(requested),
            available: None,
        }),
        Some(available) if requested > available => reasons.push(WaitReason {
            code,
            message: format!("Waiting for {label}: {requested} requested, {available} available"),
            requested: Some(requested),
            available: Some(available),
        }),
        Some(_) => {}
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EnforcementCapabilities {
    pub available: bool,
    pub backend: Option<String>,
    pub reason: Option<String>,
    pub systemd_run: Option<PathBuf>,
    pub systemctl: Option<PathBuf>,
}

impl EnforcementCapabilities {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            available: false,
            backend: None,
            reason: Some(reason.into()),
            systemd_run: None,
            systemctl: None,
        }
    }
}

/// Read-only, bounded capability discovery. Does not start a scope, a job, or a
/// systemd manager. A job still must successfully create its own scope at launch.
pub async fn probe_enforcement() -> EnforcementCapabilities {
    if !cfg!(target_os = "linux") {
        return EnforcementCapabilities::unavailable(
            "Hard limits require a Linux execution environment with a systemd user manager; monitoring and admission remain available",
        );
    }
    match probe_systemd().await {
        Ok(capabilities) => capabilities,
        Err(error) => EnforcementCapabilities::unavailable(error.to_string()),
    }
}

async fn probe_systemd() -> Result<EnforcementCapabilities> {
    let systemd_run = find_executable("systemd-run")?;
    let systemctl = find_executable("systemctl")?;
    let version = run_capture(&systemd_run, &["--version".into()]).await?;
    let version_text = String::from_utf8_lossy(&version.stdout);
    let version_number = version_text
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u32>().ok());
    if !version.status.success() || version_number.is_none_or(|version| version < 254) {
        return Err(ResourceError::EnforcementUnavailable("systemd 254 or newer is required to preserve command arguments without environment expansion".into()));
    }
    let group = run_capture(
        &systemctl,
        &[
            "--user".into(),
            "show".into(),
            "--property=ControlGroup".into(),
            "--value".into(),
            "--".into(),
            "-.slice".into(),
        ],
    )
    .await?;
    if !group.status.success() {
        return Err(ResourceError::EnforcementUnavailable(
            "the systemd user manager is not available".into(),
        ));
    }
    let group_text = String::from_utf8_lossy(&group.stdout);
    let group_path = Path::new(group_text.trim());
    if !group_path.is_absolute()
        || group_path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(ResourceError::EnforcementUnavailable(
            "the user manager did not report a valid cgroup path".into(),
        ));
    }
    let controllers = std::fs::read_to_string(
        Path::new("/sys/fs/cgroup")
            .join(
                group_path
                    .strip_prefix("/")
                    .map_err(|error| ResourceError::Operation(error.to_string()))?,
            )
            .join("cgroup.controllers"),
    )
    .map_err(|_| {
        ResourceError::EnforcementUnavailable(
            "the user manager has no readable cgroup v2 controllers".into(),
        )
    })?;
    for required in ["cpu", "memory", "pids"] {
        if !controllers
            .split_whitespace()
            .any(|controller| controller == required)
        {
            return Err(ResourceError::EnforcementUnavailable(format!(
                "the {required} controller is not delegated to the systemd user manager"
            )));
        }
    }
    Ok(EnforcementCapabilities {
        available: true,
        backend: Some("systemd_user_scope".into()),
        reason: None,
        systemd_run: Some(systemd_run),
        systemctl: Some(systemctl),
    })
}

/// A unique launch UUID is persisted before spawning and is never reused for a
/// later run. Display names and task names must not be passed here.
pub fn scope_name(launch_id: &str) -> Result<String> {
    let identity = uuid::Uuid::parse_str(launch_id).map_err(|_| {
        ResourceError::Invalid("resource scope requires a unique launch UUID".into())
    })?;
    let digest = hex::encode(Sha256::digest(identity.as_bytes()));
    Ok(format!("goblins-{}.scope", &digest[..32]))
}

/// Place this returned vector in `terminal.run.argv` so the actual agent and
/// its descendants enter the scope. Never use it around the `hc` transport.
pub fn prepare_launch(
    argv: &[String],
    launch_id: &str,
    request: &ResourceRequest,
    capabilities: &EnforcementCapabilities,
) -> Result<Vec<String>> {
    request.validate()?;
    if argv.is_empty() || argv[0].is_empty() || argv.iter().any(|value| value.contains('\0')) {
        return Err(ResourceError::Invalid(
            "job argv must contain a valid executable and NUL-free arguments".into(),
        ));
    }
    if request.enforcement == EnforcementMode::AdmissionOnly {
        return Ok(argv.to_vec());
    }
    if !capabilities.available || capabilities.backend.as_deref() != Some("systemd_user_scope") {
        return Err(ResourceError::EnforcementUnavailable(
            capabilities
                .reason
                .clone()
                .unwrap_or_else(|| "systemd user scope support is unavailable".into()),
        ));
    }
    let binary = capabilities
        .systemd_run
        .as_ref()
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            ResourceError::EnforcementUnavailable("systemd-run executable is unavailable".into())
        })?;
    let mut wrapped = vec![
        binary.to_string_lossy().into_owned(),
        "--user".into(),
        "--scope".into(),
        "--quiet".into(),
        "--collect".into(),
        "--expand-environment=no".into(),
        format!("--unit={}", scope_name(launch_id)?),
        format!("--property=MemoryMax={}", request.memory_bytes),
        format!(
            "--property=CPUQuota={}%",
            u64::from(request.cpu_slots) * 100
        ),
        format!("--property=TasksMax={}", request.max_processes),
        "--".into(),
    ];
    wrapped.extend_from_slice(argv);
    Ok(wrapped)
}

/// Stop the unique job scope before releasing a required-enforcement
/// reservation. A timeout or unavailable manager leaves ownership unresolved.
/// An already-collected scope is a successful idempotent cleanup.
pub async fn stop_enforced_job(
    launch_id: &str,
    capabilities: &EnforcementCapabilities,
) -> Result<()> {
    let name = scope_name(launch_id)?;
    let binary = capabilities
        .systemctl
        .as_ref()
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            ResourceError::EnforcementUnavailable(
                "systemctl is unavailable for scope cleanup".into(),
            )
        })?;
    let stopped = run_capture(
        binary,
        &["--user".into(), "stop".into(), "--".into(), name.clone()],
    )
    .await?;
    if stopped.status.success() {
        return Ok(());
    }
    let loaded = run_capture(
        binary,
        &[
            "--user".into(),
            "show".into(),
            "--property=LoadState".into(),
            "--value".into(),
            "--".into(),
            name,
        ],
    )
    .await?;
    if String::from_utf8_lossy(&loaded.stdout).trim() == "not-found" {
        return Ok(());
    }
    Err(ResourceError::Operation(
        "the job's systemd scope could not be stopped; retain its resource reservation".into(),
    ))
}

fn find_executable(name: &str) -> Result<PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    for directory in std::env::split_paths(&paths) {
        let candidate = directory.join(name);
        if let Ok(path) = candidate.canonicalize()
            && path.is_file()
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if path
                    .metadata()
                    .map(|metadata| metadata.permissions().mode() & 0o111 == 0)
                    .unwrap_or(true)
                {
                    continue;
                }
            }
            return Ok(path);
        }
    }
    Err(ResourceError::EnforcementUnavailable(format!(
        "{name} is not installed"
    )))
}

async fn run_capture(binary: &Path, args: &[String]) -> Result<Output> {
    let mut command = tokio::process::Command::new(binary);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|error| ResourceError::Operation(format!("{}: {error}", binary.display())))?;
    let stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    let result = tokio::time::timeout(COMMAND_TIMEOUT, async {
        let (status, stdout, stderr) =
            tokio::try_join!(child.wait(), read_bounded(stdout), read_bounded(stderr))?;
        Ok::<_, std::io::Error>(Output {
            status,
            stdout,
            stderr,
        })
    })
    .await;
    match result {
        Ok(Ok(output)) => Ok(output),
        failure => {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(1), child.wait()).await;
            match failure {
                Ok(Err(error)) => Err(ResourceError::Operation(format!(
                    "{}: {error}",
                    binary.display()
                ))),
                Err(_) => Err(ResourceError::Operation(format!(
                    "{} timed out",
                    binary.display()
                ))),
                Ok(Ok(_)) => unreachable!(),
            }
        }
    }
}

async fn read_bounded(reader: impl AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take((MAX_COMMAND_OUTPUT + 1) as u64)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > MAX_COMMAND_OUTPUT {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "systemd command output exceeded its bound",
        ));
    }
    Ok(bytes)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(-1)
}

#[cfg(test)]
mod disk_level_tests {
    use super::*;

    #[test]
    fn disk_level_over_every_threshold() {
        for floor in [0, 1, GIB, 7 * GIB] {
            let warn_below = floor * WARN_FLOOR_MULTIPLE;
            let mut cases = vec![(None, DiskLevel::Unknown), (Some(u64::MAX), DiskLevel::Ok)];
            if floor > 0 {
                cases.extend([
                    (Some(0), DiskLevel::Hold),
                    (Some(floor - 1), DiskLevel::Hold),
                    (Some(floor), DiskLevel::Warn),
                    (Some(warn_below - 1), DiskLevel::Warn),
                    (Some(warn_below), DiskLevel::Ok),
                    (Some(warn_below + 1), DiskLevel::Ok),
                ]);
            } else {
                cases.push((Some(0), DiskLevel::Ok));
            }
            for (free, level) in cases {
                assert_eq!(
                    disk_level(free, floor),
                    level,
                    "free {free:?} floor {floor}"
                );
            }
        }
    }

    #[test]
    fn the_free_space_of_the_state_folder_is_read_from_its_own_disk() {
        let folder = tempfile::tempdir().unwrap();

        let free = free_bytes_at(folder.path());
        let missing = free_bytes_at(&folder.path().join("absent"));

        assert!(free.is_some_and(|bytes| bytes > 0), "{free:?}");
        assert_eq!(missing, None);
    }
}
