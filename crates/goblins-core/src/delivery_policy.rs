//! Owner-managed smart routing and harness-neutral task skills.
//! The catalog remains the authority for capabilities, project and auth scope.
//! Policy never probes a provider, grants a tool, or retries an accepted turn.
pub use crate::classification::{Assessment, TaskClass, assess, classify, task_ask};
use crate::{
    checking::{CheckingTier, MAX_ACCEPTANCE_CHECKS},
    integrations::{HarnessProtocol, HarnessVendor, RouteCandidate},
    tasks::TaskStepKind,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::Read,
    path::Path,
    sync::OnceLock,
};

const MAX_POLICY: u64 = 512 * 1024;
const MAX_SKILL_TEXT: usize = 48 * 1024;
const TIER_DOCUMENT: &str = include_str!("../policy/tiers.json");
pub const MAX_REPAIRS: u32 = 3;
const MAX_CONTRACT_BYTES: usize = 2048;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierPolicy {
    pub max_changed_lines: Option<u32>,
    pub allows_uncountable_changes: bool,
    pub repairs: u32,
    pub acceptance_checks: Option<CheckCount>,
    pub contract: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckCount {
    pub min: usize,
    pub max: usize,
}

fn parse_tiers(document: &str) -> Result<BTreeMap<CheckingTier, TierPolicy>> {
    let tiers: BTreeMap<CheckingTier, TierPolicy> = serde_json::from_str(document)?;
    ensure!(
        CheckingTier::ALL
            .iter()
            .all(|tier| tiers.contains_key(tier)),
        "the tier policy must describe every tier"
    );
    for (tier, policy) in &tiers {
        ensure!(
            (1..=MAX_REPAIRS).contains(&policy.repairs),
            "the {} tier needs 1 to {MAX_REPAIRS} repairs",
            tier.name()
        );
        ensure!(
            policy.acceptance_checks.as_ref().is_none_or(|count| {
                1 <= count.min && count.min <= count.max && count.max <= MAX_ACCEPTANCE_CHECKS
            }),
            "the {} tier asks for 1 to {MAX_ACCEPTANCE_CHECKS} acceptance checks, the fewest first",
            tier.name()
        );
        ensure!(
            policy.acceptance_checks.is_some() == policy.contract.is_some()
                && policy.contract.as_ref().is_none_or(|text| {
                    !text.trim().is_empty() && text.len() <= MAX_CONTRACT_BYTES
                }),
            "the {} tier writes a contract of at most {MAX_CONTRACT_BYTES} bytes exactly when it asks for acceptance checks",
            tier.name()
        );
    }
    ensure!(
        tiers[&CheckingTier::Critical].allows_uncountable_changes,
        "critical checking must accept uncountable changes"
    );
    for pair in CheckingTier::ALL.windows(2) {
        let (lower, higher) = (&tiers[&pair[0]], &tiers[&pair[1]]);
        ensure!(
            !lower.allows_uncountable_changes || higher.allows_uncountable_changes,
            "a higher tier must still accept uncountable changes"
        );
        ensure!(
            higher.repairs >= lower.repairs,
            "a higher tier never gets fewer repairs"
        );
        ensure!(
            match (lower.max_changed_lines, higher.max_changed_lines) {
                (Some(lower), Some(higher)) => lower < higher,
                (_, None) => true,
                (None, Some(_)) => false,
            },
            "a higher tier holds a larger change"
        );
    }
    Ok(tiers)
}

pub fn tier_policy(tier: CheckingTier) -> &'static TierPolicy {
    static TIERS: OnceLock<BTreeMap<CheckingTier, TierPolicy>> = OnceLock::new();
    &TIERS.get_or_init(|| parse_tiers(TIER_DOCUMENT).expect("the embedded tier policy parses"))
        [&tier]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
}
impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub profile_id: String,
    /// Ordered, explicitly approved alternate accounts for the same vendor/model.
    #[serde(default)]
    pub alternate_profiles: Vec<String>,
    pub model: String,
    #[serde(default)]
    pub effort: Option<Effort>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoleLanes {
    pub implement: Vec<String>,
    pub repair: Vec<String>,
    pub review: Vec<String>,
}

/// Explicitly imported observations, not a claim that live quota APIs exist.
/// Each window applies only to the configured account profile and model.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaObservation {
    pub profile_id: String,
    pub model: String,
    pub window: String,
    pub remaining_percent: u8,
    pub observed_at_ms: i64,
    #[serde(default)]
    pub resets_at_ms: Option<i64>,
}

impl QuotaObservation {
    fn fresh(&self, now: i64, max_age_seconds: u32) -> bool {
        self.observed_at_ms <= now
            && now.saturating_sub(self.observed_at_ms) <= i64::from(max_age_seconds) * 1000
            && self.resets_at_ms.is_none_or(|reset| now < reset)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct QuotaWindowStatus {
    pub window: String,
    pub remaining_percent: u8,
    pub observed_at_ms: i64,
    pub resets_at_ms: Option<i64>,
    pub fresh: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountQuotaStatus {
    pub profile_id: String,
    pub model: String,
    pub lanes: Vec<String>,
    pub windows: Vec<QuotaWindowStatus>,
    pub minimum_fresh_percent: Option<u8>,
    pub state: &'static str,
    pub start_floor_percent: u8,
    pub require_fresh_quota: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillDefinition {
    pub stages: Vec<TaskStepKind>,
    /// An empty list is intentionally not global. Use ["*"] explicitly.
    pub projects: Vec<String>,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrozenSkill {
    pub name: String,
    pub stages: Vec<TaskStepKind>,
    pub body: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchChoice {
    pub wanted: String,
    pub selected: String,
    pub profile_id: String,
    pub vendor: HarnessVendor,
    pub model: String,
    pub effort: Option<Effort>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchPolicy {
    pub default_lane: String,
    pub escalation_lane: String,
    pub review_lane: String,
    #[serde(default)]
    pub mechanical_lane: Option<String>,
    pub lanes: BTreeMap<String, Lane>,
    #[serde(default)]
    pub fallbacks: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub roles: BTreeMap<String, RoleLanes>,
    #[serde(default = "default_floor")]
    pub start_floor_percent: u8,
    #[serde(default = "default_age")]
    pub quota_max_age_seconds: u32,
    #[serde(default)]
    pub quota: Vec<QuotaObservation>,
    /// Require current evidence before selecting any automatic account.
    #[serde(default)]
    pub require_fresh_quota: bool,
    #[serde(default)]
    pub skills: BTreeMap<String, SkillDefinition>,
    #[serde(default)]
    pub risk_paths: Vec<String>,
}
fn default_floor() -> u8 {
    10
}
fn default_age() -> u32 {
    300
}

pub fn is_known_model(model: &str) -> bool {
    valid_text(model, 256)
        && model.trim() == model
        && !["default", "auto", "unknown"]
            .iter()
            .any(|name| model.eq_ignore_ascii_case(name))
}

fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}
fn valid_text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.contains('\0')
}

impl DispatchPolicy {
    /// Only the private controller directory is accepted, not a repository's
    /// potentially hostile files. Fail closed on malformed owner policy.
    pub fn load(path: &Path) -> Result<Option<Self>> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = match options.open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).context("open private dispatch policy"),
        };
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= MAX_POLICY,
            "dispatch policy is not a bounded regular file"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                metadata.mode() & 0o077 == 0 && metadata.uid() == unsafe { libc::geteuid() },
                "dispatch policy must be owned by the controller user and private (0600)"
            );
        }
        let mut bytes = Vec::new();
        file.take(MAX_POLICY + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_POLICY,
            "dispatch policy exceeds its bound"
        );
        let policy: Self =
            serde_json::from_slice(&bytes).context("invalid dispatch policy JSON")?;
        policy.validate()?;
        Ok(Some(policy))
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.lanes.is_empty() && self.lanes.len() <= 64,
            "provide 1-64 routing lanes"
        );
        ensure!(
            self.start_floor_percent <= 100 && (1..=3600).contains(&self.quota_max_age_seconds),
            "invalid quota reserve or observation age"
        );
        let known = |s: &str| self.lanes.contains_key(s);
        for name in [&self.default_lane, &self.escalation_lane, &self.review_lane]
            .into_iter()
            .chain(self.mechanical_lane.iter())
        {
            ensure!(known(name), "unknown required lane {name}");
        }
        for (name, lane) in &self.lanes {
            ensure!(
                safe_id(name)
                    && safe_id(&lane.profile_id)
                    && valid_text(&lane.model, 256)
                    && lane.model != "default",
                "invalid lane or missing explicit model"
            );
            let unique_profiles: BTreeSet<_> = lane.alternate_profiles.iter().collect();
            ensure!(
                lane.alternate_profiles.len() <= 16
                    && unique_profiles.len() == lane.alternate_profiles.len()
                    && lane
                        .alternate_profiles
                        .iter()
                        .all(|id| safe_id(id) && id != &lane.profile_id),
                "invalid or duplicate alternate account profile"
            );
        }
        for (name, list) in &self.fallbacks {
            ensure!(
                known(name) && list.len() <= 64 && list.iter().all(|n| known(n)),
                "unknown fallback lane"
            );
        }
        for (name, roles) in &self.roles {
            ensure!(known(name), "unknown role lead lane");
            for list in [&roles.implement, &roles.repair, &roles.review] {
                ensure!(
                    list.len() <= 64 && list.iter().all(|n| known(n)),
                    "unknown role lane"
                );
            }
        }
        ensure!(
            self.quota.len() <= 512 && self.skills.len() <= 64 && self.risk_paths.len() <= 64,
            "too many quota observations, skills or risk paths"
        );
        self.risk_paths
            .iter()
            .try_for_each(|pattern| crate::rules::validate_pattern(pattern))?;
        let mut seen = BTreeSet::new();
        for q in &self.quota {
            ensure!(
                safe_id(&q.profile_id)
                    && valid_text(&q.model, 256)
                    && safe_id(&q.window)
                    && q.remaining_percent <= 100
                    && q.observed_at_ms >= 0
                    && q.resets_at_ms.is_none_or(|r| r > q.observed_at_ms),
                "invalid quota observation"
            );
            ensure!(
                seen.insert((&q.profile_id, q.model.to_ascii_lowercase(), &q.window)),
                "duplicate quota observation"
            );
        }
        for (name, skill) in &self.skills {
            ensure!(
                safe_id(name) && !builtin_skills().iter().any(|s| s.name == *name),
                "invalid or reserved skill name"
            );
            ensure!(
                valid_text(&skill.body, 16 * 1024)
                    && !skill.stages.is_empty()
                    && skill.stages.len() <= 4
                    && !skill.stages.contains(&TaskStepKind::Verify),
                "invalid skill body or stage"
            );
            ensure!(
                !skill.projects.is_empty()
                    && skill.projects.len() <= 64
                    && skill.projects.iter().all(|p| p == "*" || safe_id(p)),
                "skill needs explicit project scope"
            );
        }
        Ok(())
    }

    /// Read-only status for the owner. It reports imported measurements, not
    /// provider authentication or an available-credit guarantee.
    pub fn quota_status(&self, now: i64) -> Vec<AccountQuotaStatus> {
        let mut accounts: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for (name, lane) in &self.lanes {
            for profile in std::iter::once(&lane.profile_id).chain(&lane.alternate_profiles) {
                accounts
                    .entry((profile.clone(), lane.model.clone()))
                    .or_default()
                    .push(name.clone());
            }
        }
        accounts
            .into_iter()
            .map(|((profile_id, model), lanes)| {
                let windows: Vec<_> = self
                    .quota
                    .iter()
                    .filter(|q| q.profile_id == profile_id && q.model.eq_ignore_ascii_case(&model))
                    .map(|q| QuotaWindowStatus {
                        window: q.window.clone(),
                        remaining_percent: q.remaining_percent,
                        observed_at_ms: q.observed_at_ms,
                        resets_at_ms: q.resets_at_ms,
                        fresh: q.fresh(now, self.quota_max_age_seconds),
                    })
                    .collect();
                let minimum_fresh_percent = windows
                    .iter()
                    .filter(|q| q.fresh)
                    .map(|q| q.remaining_percent)
                    .min();
                let state = match minimum_fresh_percent {
                    Some(percent)
                        if self.start_floor_percent > 0 && percent <= self.start_floor_percent =>
                    {
                        "at_reserve"
                    }
                    Some(_) => "observed_above_reserve",
                    None if windows.is_empty() => "unknown",
                    None => "stale_or_reset",
                };
                AccountQuotaStatus {
                    profile_id,
                    model,
                    lanes,
                    windows,
                    minimum_fresh_percent,
                    state,
                    start_floor_percent: self.start_floor_percent,
                    require_fresh_quota: self.require_fresh_quota,
                }
            })
            .collect()
    }

    pub fn wanted(&self, assessment: Assessment) -> &str {
        if assessment.escalates() {
            return &self.escalation_lane;
        }
        if let Some((name, _)) = self.lanes.get_key_value(assessment.class.name()) {
            return name;
        }
        if assessment.is_narrow || assessment.class == TaskClass::Mechanical {
            return self
                .mechanical_lane
                .as_deref()
                .unwrap_or(&self.default_lane);
        }
        &self.default_lane
    }

    pub fn lead_order(&self, assessment: Assessment) -> Vec<String> {
        let wanted = self.wanted(assessment);
        let mut order = vec![wanted.to_owned()];
        order.extend(self.fallbacks.get(wanted).into_iter().flatten().cloned());
        if !assessment.escalates() {
            order.extend([self.default_lane.clone(), self.escalation_lane.clone()]);
        }
        unique(order)
    }

    pub fn exclude_build_models(
        &self,
        order: &mut Vec<String>,
        models: &BTreeSet<String>,
    ) -> Result<()> {
        order.retain(|name| {
            self.lanes.get(name).is_some_and(|lane| {
                is_known_model(&lane.model) && !models.contains(&lane.model.to_ascii_lowercase())
            })
        });
        ensure!(
            !order.is_empty(),
            "no independent critique lane has a known model distinct from every build and repair model"
        );
        Ok(())
    }

    pub fn adversary_order(&self) -> Vec<String> {
        let mut order = vec![self.escalation_lane.clone()];
        order.extend(
            self.fallbacks
                .get(&self.escalation_lane)
                .into_iter()
                .flatten()
                .cloned(),
        );
        unique(order)
    }

    pub fn role_order(&self, lead: &DispatchChoice, stage: TaskStepKind) -> Vec<String> {
        let configured = self.roles.get(&lead.selected);
        let names = match stage {
            TaskStepKind::Implement => configured.map(|r| &r.implement),
            TaskStepKind::Repair => configured.map(|r| &r.repair),
            TaskStepKind::Review => configured.map(|r| &r.review),
            _ => None,
        };
        let mut order = names.cloned().unwrap_or_default();
        if stage == TaskStepKind::Review {
            if order.is_empty() {
                order.push(self.review_lane.clone());
                order.extend(
                    self.fallbacks
                        .get(&self.review_lane)
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
            }
        } else {
            order.push(lead.selected.clone());
        }
        unique(order)
    }

    /// Only profiles explicitly named in these owner-approved lanes may opt
    /// into ACP policy routing; this is not an authorization or health receipt.
    pub fn approved_profiles(&self, order: &[String]) -> Result<BTreeSet<String>> {
        let mut profiles = BTreeSet::new();
        for name in order {
            let lane = self.lanes.get(name).context("unknown routing lane")?;
            profiles.insert(lane.profile_id.clone());
            profiles.extend(lane.alternate_profiles.iter().cloned());
        }
        Ok(profiles)
    }

    /// Only pre-dispatch selection. Unknown/stale quota is noted, not treated
    /// as a verified allowance. An independent review cannot use the same
    /// vendor/model as the lead or any writing agent in the provided list.
    pub fn choose(
        &self,
        order: &[String],
        candidates: &[RouteCandidate],
        now: i64,
        exclude: &[DispatchChoice],
    ) -> Result<DispatchChoice> {
        let wanted = order.first().context("empty routing order")?.clone();
        let mut notes = Vec::new();
        for name in order {
            let lane = self.lanes.get(name).context("unknown routing lane")?;
            let Some(primary) = candidates.iter().find(|c| c.profile_id == lane.profile_id) else {
                notes.push(format!(
                    "{name}: primary catalog profile missing; vendor cannot be verified"
                ));
                continue;
            };
            for profile in std::iter::once(&lane.profile_id).chain(&lane.alternate_profiles) {
                let label = format!("{name}/{profile}");
                let Some(candidate) = candidates
                    .iter()
                    .find(|c| &c.profile_id == profile && c.eligible && c.vendor == primary.vendor)
                else {
                    notes.push(format!(
                        "{label}: catalog profile unavailable, ineligible, or wrong vendor"
                    ));
                    continue;
                };
                // ACP confirms the advertised thought_level selector before
                // submitting the prompt. Native Pi cannot qualify effort yet.
                if lane.effort.is_some()
                    && candidate.protocol != HarnessProtocol::Acp
                    && !matches!(
                        candidate.vendor,
                        HarnessVendor::ClaudeCode | HarnessVendor::Codex
                    )
                {
                    notes.push(format!("{label}: effort not qualified for this driver"));
                    continue;
                }
                let offered = &candidate.offered;
                if offered
                    .models
                    .as_ref()
                    .is_some_and(|models| !models.contains(&lane.model))
                {
                    notes.push(format!(
                        "{label}: the agent did not offer the model {}",
                        lane.model
                    ));
                    continue;
                }
                if let (Some(effort), Some(efforts)) =
                    (lane.effort, offered.efforts_for(&lane.model))
                    && !efforts.iter().any(|offered| offered == effort.as_str())
                {
                    notes.push(format!(
                        "{label}: the agent did not offer the effort {}",
                        effort.as_str()
                    ));
                    continue;
                }
                if exclude.iter().any(|c| {
                    c.vendor == candidate.vendor && c.model.eq_ignore_ascii_case(&lane.model)
                }) {
                    notes.push(format!(
                        "{label}: independent reviewer must use a different vendor/model"
                    ));
                    continue;
                }
                let fresh: Vec<_> = self
                    .quota
                    .iter()
                    .filter(|q| {
                        &q.profile_id == profile
                            && q.model.eq_ignore_ascii_case(&lane.model)
                            && q.fresh(now, self.quota_max_age_seconds)
                    })
                    .collect();
                if self.start_floor_percent > 0
                    && let Some(q) = fresh
                        .iter()
                        .find(|q| q.remaining_percent <= self.start_floor_percent)
                {
                    notes.push(format!(
                        "{label}: {} allowance at {}%, below or at {}% reserve",
                        q.window, q.remaining_percent, self.start_floor_percent
                    ));
                    continue;
                }
                if fresh.is_empty() {
                    notes.push(format!("{label}: quota unknown or stale"));
                    if self.require_fresh_quota {
                        continue;
                    }
                } else {
                    notes.push(format!("{label}: imported allowance above reserve"));
                }
                notes.push(format!(
                    "{label}: eligible by catalog and configured policy"
                ));
                return Ok(DispatchChoice {
                    wanted,
                    selected: name.clone(),
                    profile_id: profile.clone(),
                    vendor: candidate.vendor,
                    model: lane.model.clone(),
                    effort: lane.effort,
                    notes,
                });
            }
        }
        bail!("no eligible configured lane: {}", notes.join("; "))
    }
}
pub fn adversary_exclusions(routing: &BTreeMap<String, DispatchChoice>) -> Vec<DispatchChoice> {
    ["plan", "implement", "repair", "review"]
        .into_iter()
        .filter_map(|stage| routing.get(stage).cloned())
        .collect()
}
fn unique(order: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    order
        .into_iter()
        .filter(|n| seen.insert(n.clone()))
        .collect()
}

fn frozen(name: &str, stages: Vec<TaskStepKind>, body: &str) -> FrozenSkill {
    FrozenSkill {
        name: name.into(),
        stages,
        body: body.into(),
        sha256: hex::encode(Sha256::digest(body.as_bytes())),
    }
}
fn builtin_skills() -> Vec<FrozenSkill> {
    use TaskStepKind::*;
    vec![
        frozen(
            "project-check",
            vec![Plan],
            "Inspect the actual project, its existing conventions, relevant code and exact gate. Identify unknowns before proposing changes. Do not fabricate test results.",
        ),
        frozen(
            "implementation-hygiene",
            vec![Implement, Repair],
            "Keep changes narrowly scoped. Inspect your own diff for accidental changes and add regression tests where appropriate. Never weaken gates, certify your own work, or publish. The independent review owns the verdict.",
        ),
        frozen(
            "independent-review",
            vec![Review],
            "Read the actual candidate diff and inspect untracked files listed in status. Look for correctness, security, regression and missing test evidence. Report concrete findings only; never edit the candidate or use mutation tools.",
        ),
    ]
}

/// Project-scoped inventory for the authenticated owner UI. The body stays
/// server-side and is frozen only when the task is admitted.
#[derive(Debug, Clone, Serialize)]
pub struct SkillSummary {
    pub name: String,
    pub stages: Vec<TaskStepKind>,
    pub sha256: String,
    pub automatic: bool,
}

pub fn available_skills(policy: Option<&DispatchPolicy>, project: &str) -> Vec<SkillSummary> {
    let summary = |skill: FrozenSkill, automatic| SkillSummary {
        name: skill.name,
        stages: skill.stages,
        sha256: skill.sha256,
        automatic,
    };
    let mut result: Vec<_> = builtin_skills()
        .into_iter()
        .map(|skill| summary(skill, true))
        .collect();
    if let Some(policy) = policy {
        result.extend(
            policy
                .skills
                .iter()
                .filter(|(_, skill)| skill.projects.iter().any(|p| p == "*" || p == project))
                .map(|(name, skill)| {
                    summary(frozen(name, skill.stages.clone(), &skill.body), false)
                }),
        );
    }
    result
}

pub fn freeze_skills(
    policy: Option<&DispatchPolicy>,
    project: &str,
    requested: &[String],
) -> Result<Vec<FrozenSkill>> {
    ensure!(requested.len() <= 16, "too many requested skills");
    let mut selected = builtin_skills();
    let mut seen: BTreeSet<String> = selected.iter().map(|s| s.name.clone()).collect();
    for name in requested {
        if selected.iter().any(|s| s.name == *name) {
            continue;
        }
        ensure!(seen.insert(name.clone()), "duplicate skill");
        let skill = policy
            .and_then(|p| p.skills.get(name))
            .context("unknown owner-approved skill")?;
        ensure!(
            skill.projects.iter().any(|p| p == "*" || p == project),
            "skill is not approved for this project"
        );
        selected.push(frozen(name, skill.stages.clone(), &skill.body));
    }
    validate_skills(&selected)?;
    Ok(selected)
}

pub fn validate_skills(skills: &[FrozenSkill]) -> Result<()> {
    ensure!(
        skills.len() <= 19 && skills.iter().map(|s| s.body.len()).sum::<usize>() <= MAX_SKILL_TEXT,
        "frozen skills exceed the prompt budget"
    );
    let mut names = BTreeSet::new();
    for skill in skills {
        ensure!(
            safe_id(&skill.name)
                && names.insert(&skill.name)
                && valid_text(&skill.body, 16 * 1024)
                && !skill.stages.is_empty()
                && !skill.stages.contains(&TaskStepKind::Verify)
                && skill.sha256 == hex::encode(Sha256::digest(skill.body.as_bytes())),
            "invalid frozen skill snapshot"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn document() -> Value {
        serde_json::from_str(TIER_DOCUMENT).unwrap()
    }

    #[test]
    fn the_embedded_tier_policy_gives_each_tier_the_budget_of_the_acceptance_table() {
        let budgets = CheckingTier::ALL.map(|tier| tier_policy(tier).repairs);

        assert_eq!(budgets, [1, 2, 3, 3]);
    }

    #[test]
    fn a_tier_policy_that_breaks_the_tier_order_or_bounds_is_refused() {
        let cases: [(&str, Value, &str); 8] = [
            ("/deep", Value::Null, "every tier"),
            ("/standard/repairs", json!(0), "1 to 3 repairs"),
            ("/critical/repairs", json!(4), "1 to 3 repairs"),
            (
                "/standard/acceptance_checks",
                json!({"min": 6, "max": 5}),
                "acceptance checks",
            ),
            (
                "/deep/acceptance_checks",
                json!({"min": 3, "max": MAX_ACCEPTANCE_CHECKS + 1}),
                "acceptance checks",
            ),
            ("/mechanical/contract", json!("Write it."), "contract"),
            ("/deep/repairs", json!(1), "fewer repairs"),
            ("/standard/max_changed_lines", json!(50), "larger change"),
        ];
        for (pointer, value, reason) in cases {
            let mut changed = document();
            match value {
                Value::Null => {
                    changed.as_object_mut().unwrap().remove("deep");
                }
                value => *changed.pointer_mut(pointer).unwrap() = value,
            }

            let refused = parse_tiers(&changed.to_string()).unwrap_err().to_string();

            assert!(refused.contains(reason), "{pointer}: {refused}");
        }
    }

    #[test]
    fn uncountable_changes_stay_eligible_through_critical() {
        for eligibility in [
            [false, false, false, false],
            [true, false, true, true],
            [false, true, false, true],
            [false, false, true, false],
        ] {
            let mut changed = document();
            for (tier, allowed) in CheckingTier::ALL.into_iter().zip(eligibility) {
                changed[tier.name()]["allows_uncountable_changes"] = json!(allowed);
            }

            let result = parse_tiers(&changed.to_string());

            assert!(result.is_err(), "{changed}");
        }
    }

    #[test]
    fn a_lower_tier_without_a_size_limit_under_one_with_a_limit_is_refused() {
        let mut changed = document();
        changed["mechanical"]["max_changed_lines"] = Value::Null;

        let refused = parse_tiers(&changed.to_string()).unwrap_err().to_string();

        assert!(refused.contains("larger change"), "{refused}");
    }
}
