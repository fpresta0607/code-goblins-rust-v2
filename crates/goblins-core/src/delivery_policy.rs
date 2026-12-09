//! Owner-managed smart routing and harness-neutral task skills.
//! The catalog remains the authority for capabilities, project and auth scope.
//! Policy never probes a provider, grants a tool, or retries an accepted turn.
use crate::{
    decision_model::DecisionConfig,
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
};

const MAX_POLICY: u64 = 512 * 1024;
const MAX_SKILL_TEXT: usize = 48 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskClass {
    Mechanical,
    Build,
    Debug,
    Deep,
}

/// Classification is deliberately conservative and operates on the task ask,
/// not generated gate/auth/delivery sections. All tasks in this engine ship;
/// a read-only scout is a separate chat, never a low-power code-writing task.
pub fn task_ask(brief: &str) -> String {
    let mut ask = String::new();
    let mut drop = false;
    let mut fence: Option<&str> = None;
    for line in brief.lines() {
        let trimmed = line.trim_start();
        if let Some(marker) = fence {
            if trimmed.starts_with(marker) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
            continue;
        }
        if trimmed.starts_with("~~~") {
            fence = Some("~~~");
            continue;
        }
        if let Some(heading) = line.trim_start().strip_prefix("## ") {
            let heading = heading.trim().to_ascii_lowercase();
            drop = [
                "constraints",
                "verification",
                "authentication",
                "commits",
                "delivery",
                "non-goals",
                "out of scope",
            ]
            .iter()
            .any(|h| heading.starts_with(*h));
        }
        if !drop {
            for (i, part) in line.split('`').enumerate() {
                if i % 2 == 0 {
                    ask.push_str(part);
                    ask.push(' ');
                }
            }
        }
    }
    ask.split_whitespace()
        .filter(|word| !word.contains('/') && !word.contains('\\'))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn classify(brief: &str) -> TaskClass {
    let lower = task_ask(brief).to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split_whitespace()
        .filter(|w| !w.contains('/') && !w.contains('\\'))
        .flat_map(|w| w.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect();
    let has = |needles: &[&str]| needles.iter().any(|w| words.contains(w));
    if has(&[
        "security",
        "vulnerability",
        "vulnerabilities",
        "authentication",
        "authorization",
        "oauth",
        "architecture",
        "architectural",
        "migration",
        "migrations",
        "migrate",
        "billing",
        "payment",
        "payments",
        "stripe",
        "encryption",
        "rescue",
        "complex",
        "deployment",
        "deploy",
    ]) {
        TaskClass::Deep
    } else if has(&[
        "fix",
        "bug",
        "bugs",
        "regression",
        "crash",
        "broken",
        "failing",
    ]) {
        TaskClass::Debug
    } else if words
        .first()
        .is_some_and(|w| ["rename", "typo", "correct"].contains(w))
        || has(&["mechanical", "typos"])
    {
        TaskClass::Mechanical
    } else {
        TaskClass::Build
    }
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
    /// Off by default. Paid decision calls require an explicit owner grant.
    #[serde(default)]
    pub decide: Option<DecisionConfig>,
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
        if let Some(decide) = &self.decide {
            decide.validate()?;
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

    pub fn wanted(&self, class: TaskClass) -> &str {
        match class {
            TaskClass::Deep => &self.escalation_lane,
            TaskClass::Mechanical => self
                .mechanical_lane
                .as_deref()
                .unwrap_or(&self.default_lane),
            _ => &self.default_lane,
        }
    }

    pub fn lead_order(&self, class: TaskClass) -> Vec<String> {
        let wanted = self.wanted(class);
        let mut order = vec![wanted.to_owned()];
        order.extend(self.fallbacks.get(wanted).into_iter().flatten().cloned());
        // Deep tasks never fall down to an unrelated lightweight lane.
        if class != TaskClass::Deep {
            order.extend([self.default_lane.clone(), self.escalation_lane.clone()]);
        }
        unique(order)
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
