//! Checking tiers: how much verification a change earns. The tier is derived
//! from the task class, the changed paths and size, and can only be raised.

use crate::{
    delivery_policy::{TaskClass, tier_policy},
    tasks::TaskStepKind,
};
use serde::{Deserialize, Serialize};
use std::{cell::Cell, ops::RangeInclusive};

pub const MAX_ACCEPTANCE_CHECKS: usize = 32;
const GLOBSTAR: &[u8] = b"**";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckingTier {
    Mechanical,
    Standard,
    Deep,
    Critical,
}

impl CheckingTier {
    pub const ALL: [Self; 4] = [Self::Mechanical, Self::Standard, Self::Deep, Self::Critical];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mechanical => "mechanical",
            Self::Standard => "standard",
            Self::Deep => "deep",
            Self::Critical => "critical",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStage {
    ProjectChecks,
    AcceptanceFirst,
    IndependentReview,
    ProductTest,
    SecurityReview,
    AdversarialTest,
    MergeTrain,
    OwnerApproval,
}

pub struct TierInput<'a> {
    pub class: TaskClass,
    pub changed_paths: &'a [String],
    pub changed_lines: u32,
    pub is_user_facing: bool,
    pub is_public_interface: bool,
    pub project_risk_paths: &'a [String],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TierDecision {
    pub tier: CheckingTier,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TierRequest {
    pub classes: Vec<TaskClass>,
    pub touches: Vec<String>,
    pub floor: Option<CheckingTier>,
    pub risk_paths: Vec<String>,
    pub parent: Option<String>,
}

impl TierRequest {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTier {
    pub tier: CheckingTier,
    pub reasons: Vec<String>,
    #[serde(default)]
    pub raises: Vec<TierRaise>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SkippedStage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedStage {
    pub stage: CheckStage,
    pub reason: String,
}

pub const NO_PRODUCT_REASON: &str = "no built product to test";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierRaise {
    pub from: CheckingTier,
    pub to: CheckingTier,
    pub reasons: Vec<String>,
    pub gate_id: String,
}

impl TaskTier {
    pub fn raise(&mut self, decision: TierDecision, gate_id: &str) {
        if decision.tier > self.tier {
            self.raises.push(TierRaise {
                from: self.tier,
                to: decision.tier,
                reasons: decision.reasons,
                gate_id: gate_id.into(),
            });
            self.tier = decision.tier;
        }
    }
}

struct RiskSignal {
    name: &'static str,
    words: &'static [&'static str],
}

const SECRET_SIGNAL: &str = "secrets or credentials";
const RISK_SIGNALS: &[RiskSignal] = &[
    RiskSignal {
        name: "sign-in or authentication",
        words: &[
            "auth",
            "authn",
            "authz",
            "authentication",
            "authorization",
            "oauth",
            "oidc",
            "saml",
            "sso",
            "signin",
            "signup",
            "login",
            "logout",
            "password",
            "passwd",
            "jwt",
            "mfa",
            "2fa",
        ],
    },
    RiskSignal {
        name: "payments or billing",
        words: &[
            "payment",
            "payments",
            "billing",
            "stripe",
            "paypal",
            "checkout",
            "invoice",
            "invoices",
            "subscription",
            "subscriptions",
        ],
    },
    RiskSignal {
        name: "database migration",
        words: &["migration", "migrations", "migrate", "sql"],
    },
    RiskSignal {
        name: SECRET_SIGNAL,
        words: &[
            "secret",
            "secrets",
            "credential",
            "credentials",
            "apikey",
            "idrsa",
        ],
    },
    RiskSignal {
        name: "infrastructure or data deletion",
        words: &[
            "terraform",
            "tf",
            "infra",
            "infrastructure",
            "k8s",
            "kubernetes",
            "helm",
            "pulumi",
            "cloudformation",
            "ansible",
            "destroy",
            "purge",
            "wipe",
            "truncate",
            "teardown",
        ],
    },
    RiskSignal {
        name: "publication or deploy",
        words: &[
            "deploy",
            "deployment",
            "deployments",
            "release",
            "releases",
            "publish",
            "publisher",
            "publication",
            "workflows",
            "dockerfile",
            "vercel",
            "netlify",
        ],
    },
    RiskSignal {
        name: "production configuration",
        words: &["prod", "production"],
    },
];

const KEY_EXTENSIONS: &[&str] = &["pem", "key", "p12", "pfx", "jks", "keystore", "ppk"];
const DOC_EXTENSIONS: &[&str] = &["md", "mdx", "txt", "rst", "adoc"];
const CONFIG_EXTENSIONS: &[&str] = &["toml", "yaml", "yml", "json", "ini", "cfg", "conf"];
const CONFIG_FILES: &[&str] = &[".gitignore", ".gitattributes", ".editorconfig"];
const MODULE_CONTAINERS: &[&str] = &["crates", "apps", "packages", "services", "libs"];

fn normalize(path: &str) -> String {
    let lower = path.to_ascii_lowercase().replace('\\', "/");
    lower
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_owned()
}

fn extension(segment: &str) -> Option<&str> {
    segment.rsplit_once('.').map(|(_, extension)| extension)
}

fn has_word(segment: &str, words: &[&str]) -> bool {
    let tokens: Vec<&str> = segment
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    tokens.iter().any(|token| words.contains(token))
        || tokens
            .windows(2)
            .any(|pair| words.contains(&format!("{}{}", pair[0], pair[1]).as_str()))
}

fn path_signals(path: &str) -> Vec<&'static str> {
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let mut signals: Vec<&'static str> = RISK_SIGNALS
        .iter()
        .filter(|signal| {
            segments
                .iter()
                .any(|segment| has_word(segment, signal.words))
        })
        .map(|signal| signal.name)
        .collect();
    let is_env_file = segments.iter().any(|segment| {
        *segment == ".env" || (segment.starts_with(".env.") && !segment.ends_with(".example"))
    });
    let is_key_file = segments
        .last()
        .and_then(|name| extension(name))
        .is_some_and(|extension| KEY_EXTENSIONS.contains(&extension));
    if (is_env_file || is_key_file) && !signals.contains(&SECRET_SIGNAL) {
        signals.push(SECRET_SIGNAL);
    }
    signals
}

fn wildcard<P, T>(
    pattern: &[P],
    text: &[T],
    is_star: impl Fn(&P) -> bool,
    matches: impl Fn(&P, &T) -> Option<bool>,
    work: &Cell<u64>,
) -> Option<bool> {
    let (mut at_pattern, mut at_text) = (0, 0);
    let mut resume: Option<(usize, usize)> = None;
    while at_text < text.len() {
        work.set(work.get().checked_sub(1)?);
        let element = pattern.get(at_pattern);
        if element.is_some_and(&is_star) {
            resume = Some((at_pattern + 1, at_text));
            at_pattern += 1;
        } else if let Some(element) = element
            && matches(element, &text[at_text])?
        {
            at_pattern += 1;
            at_text += 1;
        } else if let Some((after_star, from)) = resume {
            at_pattern = after_star;
            at_text = from + 1;
            resume = Some((after_star, from + 1));
        } else {
            return Some(false);
        }
    }
    Some(pattern[at_pattern..].iter().all(is_star))
}

/// `*` and `?` stay within a path segment; `**` as a whole segment crosses segments.
pub(crate) fn covers_within(pattern: &str, path: &str, work: &Cell<u64>) -> Option<bool> {
    let pattern: Vec<&[u8]> = pattern
        .split('/')
        .map(str::as_bytes)
        .chain([GLOBSTAR])
        .collect();
    let path: Vec<&[u8]> = path.split('/').map(str::as_bytes).collect();
    wildcard(
        &pattern,
        &path,
        |segment| *segment == GLOBSTAR,
        |segment, name| {
            wildcard(
                segment,
                name,
                |byte| *byte == b'*',
                |want, have| Some(*want == b'?' || want == have),
                work,
            )
        },
        work,
    )
}

pub(crate) fn covers(pattern: &str, path: &str) -> bool {
    covers_within(pattern, path, &Cell::new(u64::MAX)) == Some(true)
}

fn is_documentation(path: &str) -> bool {
    path.starts_with("docs/") || extension(path).is_some_and(|ext| DOC_EXTENSIONS.contains(&ext))
}

fn is_configuration(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    CONFIG_FILES.contains(&name)
        || extension(name).is_some_and(|ext| CONFIG_EXTENSIONS.contains(&ext))
}

fn module_of(path: &str) -> Option<String> {
    let segments: Vec<&str> = path.split('/').collect();
    match segments.as_slice() {
        [] | [_] => None,
        [container, name, _, ..] if MODULE_CONTAINERS.contains(container) => {
            Some(format!("{container}/{name}"))
        }
        [first, ..] => Some((*first).to_owned()),
    }
}

pub fn decide(input: &TierInput) -> TierDecision {
    let decision = decide_by_change(input);
    let floor = input.class.minimum_tier();
    if floor > decision.tier {
        return TierDecision {
            tier: floor,
            reasons: vec![format!(
                "the {} class asks for {} checking at least",
                input.class.name(),
                floor.name()
            )],
        };
    }
    decision
}

fn decide_by_change(input: &TierInput) -> TierDecision {
    let paths: Vec<String> = input
        .changed_paths
        .iter()
        .map(|path| normalize(path))
        .collect();
    let patterns: Vec<String> = input
        .project_risk_paths
        .iter()
        .map(|pattern| normalize(pattern))
        .collect();

    let mut risks = Vec::new();
    for path in &paths {
        for signal in path_signals(path) {
            risks.push(format!("risk path {path}: {signal}"));
        }
        for pattern in &patterns {
            if covers(pattern, path) {
                risks.push(format!("risk path {path}: project pattern {pattern}"));
            }
        }
    }
    if !risks.is_empty() {
        return TierDecision {
            tier: CheckingTier::Critical,
            reasons: risks,
        };
    }

    let mut reasons = Vec::new();
    if let Some(limit) = tier_policy(CheckingTier::Standard).max_changed_lines
        && input.changed_lines > limit
    {
        reasons.push(format!(
            "large diff: {} lines exceeds the standard tier's limit of {limit}",
            input.changed_lines
        ));
    }
    if input.is_public_interface {
        reasons.push("public interface change".into());
    }
    if input.is_user_facing {
        reasons.push("user-facing flow".into());
    }
    let mut modules: Vec<String> = paths
        .iter()
        .filter(|path| !is_documentation(path))
        .filter_map(|path| module_of(path))
        .collect();
    modules.sort();
    modules.dedup();
    if modules.len() > 1 {
        reasons.push(format!("work across modules: {}", modules.join(", ")));
    }
    if !reasons.is_empty() {
        return TierDecision {
            tier: CheckingTier::Deep,
            reasons,
        };
    }

    let mechanical_limit = tier_policy(CheckingTier::Mechanical).max_changed_lines;
    let is_small = mechanical_limit.is_some_and(|limit| input.changed_lines <= limit);
    let limit = mechanical_limit.unwrap_or_default();
    let is_docs_or_config = !paths.is_empty()
        && paths
            .iter()
            .all(|path| is_documentation(path) || is_configuration(path));
    if is_small && is_docs_or_config {
        return TierDecision {
            tier: CheckingTier::Mechanical,
            reasons: vec![format!("docs or config change of {limit} lines or fewer")],
        };
    }
    if is_small && input.class == TaskClass::Mechanical {
        return TierDecision {
            tier: CheckingTier::Mechanical,
            reasons: vec![format!("exact transformation of {limit} lines or fewer")],
        };
    }
    let mut reasons = vec!["ordinary change with no risk path".into()];
    if input.changed_lines > limit && (is_docs_or_config || input.class == TaskClass::Mechanical) {
        reasons.push(format!(
            "{} lines exceeds the mechanical tier's limit of {limit}",
            input.changed_lines
        ));
    }
    TierDecision {
        tier: CheckingTier::Standard,
        reasons,
    }
}

pub fn decide_for_classes(
    class: TaskClass,
    other_classes: &[TaskClass],
    changed_paths: &[String],
    changed_lines: u32,
    risk_paths: &[String],
) -> TierDecision {
    let decide_class = |class| {
        decide(&TierInput {
            class,
            changed_paths,
            changed_lines,
            is_user_facing: false,
            is_public_interface: false,
            project_risk_paths: risk_paths,
        })
    };
    let mut highest = decide_class(class);
    for other in other_classes {
        let decision = decide_class(*other);
        if decision.tier > highest.tier {
            highest = decision;
        } else if decision.tier == highest.tier {
            for reason in decision.reasons {
                if !highest.reasons.contains(&reason) {
                    highest.reasons.push(reason);
                }
            }
        }
    }
    highest
}

pub fn tier_at_creation(
    class: TaskClass,
    other_classes: &[TaskClass],
    claimed_paths: &[String],
    floor: Option<CheckingTier>,
    risk_paths: &[String],
) -> TaskTier {
    let decision = decide_for_classes(class, other_classes, claimed_paths, 0, risk_paths);
    let mut tier = TaskTier {
        tier: decision.tier,
        reasons: decision.reasons,
        raises: Vec::new(),
        skipped: Vec::new(),
    };
    if let Some(floor) = floor
        && floor > tier.tier
    {
        tier.tier = floor;
        tier.reasons
            .push(format!("the playbook's floor is {}", floor.name()));
    }
    tier
}

pub fn stages(tier: CheckingTier) -> &'static [CheckStage] {
    use CheckStage::*;
    match tier {
        CheckingTier::Mechanical => &[ProjectChecks],
        CheckingTier::Standard => &[AcceptanceFirst, ProjectChecks, IndependentReview],
        CheckingTier::Deep => &[
            AcceptanceFirst,
            ProjectChecks,
            IndependentReview,
            ProductTest,
            MergeTrain,
        ],
        CheckingTier::Critical => &[
            AcceptanceFirst,
            ProjectChecks,
            IndependentReview,
            ProductTest,
            SecurityReview,
            AdversarialTest,
            MergeTrain,
            OwnerApproval,
        ],
    }
}

fn agent_stage(stage: CheckStage) -> Option<TaskStepKind> {
    match stage {
        CheckStage::IndependentReview => Some(TaskStepKind::Review),
        CheckStage::ProductTest => Some(TaskStepKind::ProductTest),
        CheckStage::SecurityReview => Some(TaskStepKind::SecurityReview),
        CheckStage::AdversarialTest => Some(TaskStepKind::AdversarialTest),
        CheckStage::ProjectChecks
        | CheckStage::AcceptanceFirst
        | CheckStage::MergeTrain
        | CheckStage::OwnerApproval => None,
    }
}

pub fn next_tier_stage(
    tier: CheckingTier,
    skipped: &[SkippedStage],
    passed: &[TaskStepKind],
) -> Option<TaskStepKind> {
    std::iter::once(TaskStepKind::Review)
        .chain(
            stages(tier)
                .iter()
                .filter(|stage| !skipped.iter().any(|skip| skip.stage == **stage))
                .copied()
                .filter_map(agent_stage),
        )
        .find(|kind| !passed.contains(kind))
}

pub fn acceptance_checks_wanted(tier: CheckingTier) -> Option<RangeInclusive<usize>> {
    tier_policy(tier)
        .acceptance_checks
        .as_ref()
        .map(|count| count.min..=count.max)
}

pub fn contract_template(tier: CheckingTier) -> Option<&'static str> {
    tier_policy(tier).contract.as_deref()
}

pub fn repair_budget(tier: CheckingTier) -> u32 {
    tier_policy(tier).repairs
}

pub fn requires_owner(tier: CheckingTier) -> bool {
    tier == CheckingTier::Critical
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }

    fn limit(tier: CheckingTier) -> u32 {
        tier_policy(tier).max_changed_lines.unwrap()
    }

    fn decide_for(
        class: TaskClass,
        changed: &[&str],
        lines: u32,
        user_facing: bool,
        public_interface: bool,
        project_risk: &[&str],
    ) -> TierDecision {
        let changed_paths = paths(changed);
        let project_risk_paths = paths(project_risk);
        decide(&TierInput {
            class,
            changed_paths: &changed_paths,
            changed_lines: lines,
            is_user_facing: user_facing,
            is_public_interface: public_interface,
            project_risk_paths: &project_risk_paths,
        })
    }

    #[test]
    fn tiers_are_ordered_and_serialize_in_snake_case() {
        assert!(CheckingTier::Mechanical < CheckingTier::Standard);
        assert!(CheckingTier::Standard < CheckingTier::Deep);
        assert!(CheckingTier::Deep < CheckingTier::Critical);
        assert_eq!(
            serde_json::to_string(&CheckingTier::Critical).unwrap(),
            "\"critical\""
        );
        assert_eq!(
            serde_json::to_string(&CheckStage::IndependentReview).unwrap(),
            "\"independent_review\""
        );
    }

    #[test]
    fn built_in_risk_paths_force_critical() {
        let cases = [
            ("src/auth/session.rs", "sign-in or authentication"),
            ("web/SignIn.tsx", "sign-in or authentication"),
            ("src/login-form.ts", "sign-in or authentication"),
            ("app/billing/invoice.py", "payments or billing"),
            ("src/stripe_client.rs", "payments or billing"),
            ("db/migrations/0001_init.sql", "database migration"),
            ("schema/create_users.sql", "database migration"),
            (".env", "secrets or credentials"),
            ("config/.env.production", "secrets or credentials"),
            ("deploy/server.pem", "secrets or credentials"),
            ("src/secrets/store.rs", "secrets or credentials"),
            ("infra/main.tf", "infrastructure or data deletion"),
            ("scripts/purge-data.sh", "infrastructure or data deletion"),
            (".github/workflows/ci.yml", "publication or deploy"),
            ("scripts/deploy.sh", "publication or deploy"),
            ("config/production.json", "production configuration"),
        ];
        for (path, signal) in cases {
            let decision = decide_for(TaskClass::Mechanical, &[path], 1, false, false, &[]);
            assert_eq!(decision.tier, CheckingTier::Critical, "{path}");
            assert!(
                decision
                    .reasons
                    .iter()
                    .any(|reason| reason.contains(signal)),
                "{path}: {:?}",
                decision.reasons
            );
        }
    }

    #[test]
    fn risk_matching_is_case_insensitive_and_uses_whole_words() {
        let flagged = [
            "SRC/AUTH/Token.rs",
            "src\\Billing\\mod.rs",
            "./Migrations/1.sql",
        ];
        for path in flagged {
            let decision = decide_for(TaskClass::Build, &[path], 3, false, false, &[]);
            assert_eq!(decision.tier, CheckingTier::Critical, "{path}");
        }
        let ordinary = [
            "src/author.rs",
            "src/key-bindings.ts",
            "src/design-tokens.css",
            "docs/readme.md",
            "src/environment.rs",
        ];
        for path in ordinary {
            let decision = decide_for(TaskClass::Build, &[path], 3, false, false, &[]);
            assert!(decision.tier < CheckingTier::Critical, "{path}");
        }
    }

    #[test]
    fn project_risk_patterns_force_critical() {
        let cases = [
            ("src/ledger/entry.rs", "src/ledger/**", true),
            ("src/ledger/deep/entry.rs", "src/ledger/**", true),
            ("src/other/entry.rs", "src/ledger/**", false),
            ("certs/site.PEM", "**/*.pem", true),
            ("src/Ledger/entry.rs", "SRC/ledger/*", true),
            ("src/ledger/deep/entry.rs", "src/ledger/*", true),
            ("src/ledger/deep/entry.rs", "src/ledger/*.rs", false),
            ("src/a1.rs", "src/a?.rs", true),
            ("src/ab1.rs", "src/a?.rs", false),
            ("src/money/a.rs", "src/money", true),
            ("src/money/deep/a.rs", "SRC/Money", true),
            ("src/moneyed/a.rs", "src/money", false),
        ];
        for (path, pattern, is_risk) in cases {
            let decision = decide_for(TaskClass::Build, &[path], 3, false, false, &[pattern]);
            assert_eq!(
                decision.tier == CheckingTier::Critical,
                is_risk,
                "{path} against {pattern}"
            );
        }
    }

    #[test]
    fn a_hostile_pattern_against_a_long_name_is_decided_in_bounded_work() {
        let long_name = "a".repeat(4096);
        let deep_path = vec!["a"; 2048].join("/");
        let cases = [
            (format!("{}**b", "**a".repeat(160)), long_name.clone()),
            (format!("{}*b", "*a".repeat(250)), long_name),
            (
                format!("{}/b", vec!["**"; 255].join("/")),
                deep_path.clone(),
            ),
            (format!("**/{}/b", vec!["*a*"; 200].join("/")), deep_path),
        ];
        for (pattern, path) in cases {
            let work = Cell::new(40_000_000);

            let covered = covers_within(&pattern, &path, &work);

            assert_eq!(covered, Some(false), "{pattern}");
        }
    }

    #[test]
    fn matching_stops_when_its_work_runs_out() {
        let work = Cell::new(10);

        assert_eq!(
            covers_within("**/*.rs", &vec!["a"; 100].join("/"), &work),
            None
        );
        assert_eq!(work.get(), 0);
    }

    #[test]
    fn deep_triggers_raise_an_ordinary_change_to_deep() {
        let ordinary = ["src/lib.rs"];
        let cases = [
            (
                limit(CheckingTier::Standard) + 1,
                false,
                false,
                TaskClass::Build,
                "large diff",
            ),
            (10, true, false, TaskClass::Build, "user-facing"),
            (10, false, true, TaskClass::Build, "public interface"),
            (
                10,
                false,
                false,
                TaskClass::Architecture,
                "architecture class",
            ),
        ];
        for (lines, user_facing, public_interface, class, reason) in cases {
            let decision = decide_for(class, &ordinary, lines, user_facing, public_interface, &[]);
            assert_eq!(decision.tier, CheckingTier::Deep, "{reason}");
            assert!(
                decision.reasons.iter().any(|text| text.contains(reason)),
                "{reason}: {:?}",
                decision.reasons
            );
        }
    }

    #[test]
    fn a_diff_at_the_threshold_is_not_large() {
        let decision = decide_for(
            TaskClass::Build,
            &["src/lib.rs"],
            limit(CheckingTier::Standard),
            false,
            false,
            &[],
        );
        assert_eq!(decision.tier, CheckingTier::Standard);
    }

    #[test]
    fn work_across_modules_is_deep() {
        let cases = [
            (
                vec!["crates/a/src/lib.rs", "crates/b/src/lib.rs"],
                CheckingTier::Deep,
            ),
            (
                vec!["crates/a/src/lib.rs", "crates/a/tests/x.rs"],
                CheckingTier::Standard,
            ),
            (
                vec!["apps/web/src/a.ts", "crates/a/src/lib.rs"],
                CheckingTier::Deep,
            ),
            (vec!["src/a.rs", "lib/b.rs"], CheckingTier::Deep),
            (vec!["src/a.rs", "README.md"], CheckingTier::Standard),
            (vec!["src/a.rs", "docs/guide.md"], CheckingTier::Standard),
        ];
        for (changed, expected) in cases {
            let decision = decide_for(TaskClass::Build, &changed, 20, false, false, &[]);
            assert_eq!(decision.tier, expected, "{changed:?}");
        }
    }

    #[test]
    fn small_docs_and_config_changes_are_mechanical() {
        let mechanical = limit(CheckingTier::Mechanical);
        let cases = [
            (
                vec!["README.md"],
                mechanical,
                TaskClass::Build,
                CheckingTier::Mechanical,
            ),
            (
                vec!["docs/guide.md", "docs/more.txt"],
                10,
                TaskClass::Build,
                CheckingTier::Mechanical,
            ),
            (
                vec!["Cargo.toml", ".gitignore"],
                5,
                TaskClass::Debug,
                CheckingTier::Mechanical,
            ),
            (
                vec!["README.md"],
                mechanical + 1,
                TaskClass::Build,
                CheckingTier::Standard,
            ),
            (
                vec!["src/lib.rs"],
                10,
                TaskClass::Build,
                CheckingTier::Standard,
            ),
            (
                vec!["src/lib.rs", "README.md"],
                10,
                TaskClass::Build,
                CheckingTier::Standard,
            ),
            (
                vec!["src/lib.rs"],
                mechanical,
                TaskClass::Mechanical,
                CheckingTier::Mechanical,
            ),
            (
                vec!["src/lib.rs"],
                mechanical + 1,
                TaskClass::Mechanical,
                CheckingTier::Standard,
            ),
            (Vec::new(), 5, TaskClass::Build, CheckingTier::Standard),
        ];
        for (changed, lines, class, expected) in cases {
            let decision = decide_for(class, &changed, lines, false, false, &[]);
            assert_eq!(decision.tier, expected, "{changed:?} {lines} {class:?}");
        }
    }

    #[test]
    fn a_change_over_the_mechanical_limit_is_standard_and_says_which_limit_it_passed() {
        let over = limit(CheckingTier::Mechanical) + 1;
        for (class, changed) in [
            (TaskClass::Mechanical, "src/lib.rs"),
            (TaskClass::Build, "README.md"),
        ] {
            let decision = decide_for(class, &[changed], over, false, false, &[]);

            assert_eq!(decision.tier, CheckingTier::Standard, "{changed}");
            assert!(
                decision.reasons.contains(&format!(
                    "{over} lines exceeds the mechanical tier's limit of {}",
                    limit(CheckingTier::Mechanical)
                )),
                "{:?}",
                decision.reasons
            );
        }
        let ordinary = decide_for(TaskClass::Build, &["src/lib.rs"], over, false, false, &[]);
        assert_eq!(ordinary.reasons, ["ordinary change with no risk path"]);
    }

    #[test]
    fn the_mechanical_class_never_lowers_a_tier_raised_by_paths_or_size() {
        let cases = [
            (
                vec!["src/auth/mod.rs"],
                5,
                false,
                false,
                CheckingTier::Critical,
            ),
            (
                vec!["src/lib.rs"],
                limit(CheckingTier::Standard) + 1,
                false,
                false,
                CheckingTier::Deep,
            ),
            (vec!["src/lib.rs"], 5, true, false, CheckingTier::Deep),
            (vec!["src/lib.rs"], 5, false, true, CheckingTier::Deep),
            (
                vec!["crates/a/x.rs", "crates/b/y.rs"],
                5,
                false,
                false,
                CheckingTier::Deep,
            ),
        ];
        for (changed, lines, user_facing, public_interface, expected) in cases {
            let decision = decide_for(
                TaskClass::Mechanical,
                &changed,
                lines,
                user_facing,
                public_interface,
                &[],
            );
            assert_eq!(decision.tier, expected, "{changed:?}");
        }
    }

    #[test]
    fn the_deep_class_raises_but_never_lowers() {
        let docs = decide_for(
            TaskClass::Architecture,
            &["README.md"],
            5,
            false,
            false,
            &[],
        );
        assert_eq!(docs.tier, CheckingTier::Deep);
        let risky = decide_for(
            TaskClass::Architecture,
            &["src/auth/mod.rs"],
            5,
            false,
            false,
            &[],
        );
        assert_eq!(risky.tier, CheckingTier::Critical);
    }

    #[test]
    fn every_decision_names_its_reason() {
        let decision = decide_for(TaskClass::Build, &["src/lib.rs"], 5, false, false, &[]);
        assert_eq!(decision.tier, CheckingTier::Standard);
        assert!(!decision.reasons.is_empty());
    }

    const CLASSES: [TaskClass; 4] = [
        TaskClass::Mechanical,
        TaskClass::Build,
        TaskClass::Debug,
        TaskClass::Architecture,
    ];

    fn decided_tier(class: TaskClass, claims: &[String], risk: &[String]) -> CheckingTier {
        decide(&TierInput {
            class,
            changed_paths: claims,
            changed_lines: 0,
            is_user_facing: false,
            is_public_interface: false,
            project_risk_paths: risk,
        })
        .tier
    }

    #[test]
    fn a_claim_on_a_risk_path_is_critical_with_its_reasons() {
        let cases = [
            (
                paths(&["src/auth"]),
                paths(&[]),
                "risk path src/auth: sign-in or authentication",
            ),
            (
                paths(&["ledger/entry.rs"]),
                paths(&["ledger/**"]),
                "risk path ledger/entry.rs: project pattern ledger/**",
            ),
        ];
        for (claims, risk, reason) in cases {
            let tier = tier_at_creation(TaskClass::Build, &[], &claims, None, &risk);
            assert_eq!(tier.tier, CheckingTier::Critical, "{claims:?}");
            assert!(
                tier.reasons.iter().any(|text| text == reason),
                "{:?}",
                tier.reasons
            );
            assert!(tier.raises.is_empty());
        }
    }

    #[test]
    fn the_tier_at_creation_is_the_highest_class_and_a_classifier_never_lowers_it() {
        let claim_sets = [
            paths(&[]),
            paths(&["README.md"]),
            paths(&["src/lib.rs"]),
            paths(&["crates/a/src/lib.rs", "crates/b/src/lib.rs"]),
            paths(&["src/billing/mod.rs"]),
        ];
        for claims in &claim_sets {
            for built_in in CLASSES {
                for classifier in CLASSES {
                    let tier = tier_at_creation(built_in, &[classifier], claims, None, &[]);
                    let expected = decided_tier(built_in, claims, &[]).max(decided_tier(
                        classifier,
                        claims,
                        &[],
                    ));
                    assert_eq!(
                        tier.tier, expected,
                        "{claims:?} {built_in:?} {classifier:?}"
                    );
                    assert!(tier.tier >= decided_tier(built_in, claims, &[]));
                    assert!(!tier.reasons.is_empty());
                }
            }
        }
        let mechanical =
            tier_at_creation(TaskClass::Build, &[TaskClass::Mechanical], &[], None, &[]);
        assert_eq!(mechanical.tier, CheckingTier::Standard);
    }

    #[test]
    fn the_playbook_floor_raises_a_tier_and_never_lowers_one() {
        for class in CLASSES {
            for floor in CheckingTier::ALL {
                let claims = paths(&["src/lib.rs"]);
                let tier = tier_at_creation(class, &[], &claims, Some(floor), &[]);
                let decided = decided_tier(class, &claims, &[]);
                assert_eq!(tier.tier, decided.max(floor), "{class:?} {floor:?}");
                assert_eq!(
                    tier.reasons.iter().any(|reason| reason.contains("floor")),
                    floor > decided,
                    "{:?}",
                    tier.reasons
                );
            }
        }
    }

    #[test]
    fn a_tier_never_goes_down_and_records_every_raise() {
        for start in CheckingTier::ALL {
            for first in CheckingTier::ALL {
                for second in CheckingTier::ALL {
                    let mut tier = TaskTier {
                        tier: start,
                        reasons: vec!["start".into()],
                        raises: Vec::new(),
                        skipped: Vec::new(),
                    };
                    for (gate, proposed) in [("gate-1", first), ("gate-2", second)] {
                        let before = tier.tier;
                        let raises = tier.raises.len();
                        tier.raise(
                            TierDecision {
                                tier: proposed,
                                reasons: vec![format!("{proposed:?} at {gate}")],
                            },
                            gate,
                        );
                        assert_eq!(tier.tier, before.max(proposed));
                        assert_eq!(tier.raises.len(), raises + usize::from(proposed > before));
                        if proposed > before {
                            let raise = tier.raises.last().unwrap();
                            assert_eq!((raise.from, raise.to), (before, proposed));
                            assert_eq!(raise.gate_id, gate);
                            assert_eq!(raise.reasons, [format!("{proposed:?} at {gate}")]);
                        }
                    }
                    assert_eq!(tier.tier, start.max(first).max(second));
                    assert_eq!(tier.reasons, ["start"]);
                }
            }
        }
    }

    #[test]
    fn the_highest_decision_keeps_each_reason_once() {
        let claims = paths(&["src/auth/mod.rs"]);
        let decision = decide_for_classes(
            TaskClass::Build,
            &[TaskClass::Mechanical, TaskClass::Build],
            &claims,
            0,
            &[],
        );
        assert_eq!(decision.tier, CheckingTier::Critical);
        assert_eq!(
            decision.reasons,
            ["risk path src/auth/mod.rs: sign-in or authentication"]
        );
    }

    #[test]
    fn stages_budgets_and_owner_follow_the_acceptance_table() {
        use CheckStage::*;
        let cases: [(CheckingTier, &[CheckStage], u32, bool); 4] = [
            (CheckingTier::Mechanical, &[ProjectChecks], 1, false),
            (
                CheckingTier::Standard,
                &[AcceptanceFirst, ProjectChecks, IndependentReview],
                2,
                false,
            ),
            (
                CheckingTier::Deep,
                &[
                    AcceptanceFirst,
                    ProjectChecks,
                    IndependentReview,
                    ProductTest,
                    MergeTrain,
                ],
                3,
                false,
            ),
            (
                CheckingTier::Critical,
                &[
                    AcceptanceFirst,
                    ProjectChecks,
                    IndependentReview,
                    ProductTest,
                    SecurityReview,
                    AdversarialTest,
                    MergeTrain,
                    OwnerApproval,
                ],
                3,
                true,
            ),
        ];
        for (tier, expected_stages, budget, owner) in cases {
            assert_eq!(stages(tier), expected_stages, "{tier:?}");
            assert_eq!(repair_budget(tier), budget, "{tier:?}");
            assert_eq!(requires_owner(tier), owner, "{tier:?}");
            assert_eq!(
                contract_template(tier).is_some(),
                expected_stages.contains(&AcceptanceFirst),
                "{tier:?}"
            );
        }
        assert_eq!(
            [CheckingTier::Mechanical, CheckingTier::Standard].map(limit),
            [50, 400]
        );
        assert_eq!(tier_policy(CheckingTier::Deep).max_changed_lines, None);
        assert_eq!(tier_policy(CheckingTier::Critical).max_changed_lines, None);
        assert_eq!(
            acceptance_checks_wanted(CheckingTier::Standard),
            Some(3..=5)
        );
        assert!(
            contract_template(CheckingTier::Critical)
                .unwrap()
                .contains("risk path")
        );
    }

    #[test]
    fn test_next_tier_stage_never_reaches_ready_with_a_required_stage_missing() {
        use TaskStepKind::*;
        let agent_stages = [Review, ProductTest, SecurityReview, AdversarialTest];
        let cases: [(CheckingTier, &[TaskStepKind]); 4] = [
            (CheckingTier::Mechanical, &[Review]),
            (CheckingTier::Standard, &[Review]),
            (CheckingTier::Deep, &[Review, ProductTest]),
            (
                CheckingTier::Critical,
                &[Review, ProductTest, SecurityReview, AdversarialTest],
            ),
        ];
        for (tier, required) in cases {
            for subset in 0..1_u32 << agent_stages.len() {
                let passed: Vec<TaskStepKind> = agent_stages
                    .iter()
                    .enumerate()
                    .filter(|(bit, _)| subset & (1 << bit) != 0)
                    .map(|(_, kind)| *kind)
                    .chain([Plan, Implement, Verify, Repair])
                    .collect();

                let next = next_tier_stage(tier, &[], &passed);

                match next {
                    None => assert!(
                        required.iter().all(|kind| passed.contains(kind)),
                        "{tier:?} is ready after {passed:?}"
                    ),
                    Some(kind) => assert!(
                        required.contains(&kind) && !passed.contains(&kind),
                        "{tier:?} runs {kind:?} after {passed:?}"
                    ),
                }
            }
            let mut ran = Vec::new();
            while let Some(kind) = next_tier_stage(tier, &[], &ran) {
                assert!(ran.len() < agent_stages.len(), "{tier:?} never ends");
                ran.push(kind);
            }
            assert_eq!(ran, required, "{tier:?}");
        }
    }

    #[test]
    fn a_skipped_stage_is_never_the_next_stage_and_the_others_still_run() {
        use TaskStepKind::*;
        let skipped = [SkippedStage {
            stage: CheckStage::ProductTest,
            reason: NO_PRODUCT_REASON.into(),
        }];
        let cases: [(CheckingTier, &[TaskStepKind]); 3] = [
            (CheckingTier::Standard, &[Review]),
            (CheckingTier::Deep, &[Review]),
            (
                CheckingTier::Critical,
                &[Review, SecurityReview, AdversarialTest],
            ),
        ];
        for (tier, expected) in cases {
            let mut ran = Vec::new();
            while let Some(kind) = next_tier_stage(tier, &skipped, &ran) {
                assert!(ran.len() < 4, "{tier:?} never ends");
                ran.push(kind);
            }

            assert_eq!(ran, expected, "{tier:?}");
        }
    }
}
