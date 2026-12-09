use crate::checking::CheckingTier;
use anyhow::{Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

const DOCUMENT: &str = include_str!("../policy/classification.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskClass {
    Mechanical,
    #[serde(alias = "implementation")]
    Build,
    Debug,
    Scout,
    Review,
    Verification,
    #[serde(alias = "deep")]
    Architecture,
    Migration,
    Deployment,
    Security,
    Rescue,
}

impl TaskClass {
    pub const ALL: [Self; 11] = [
        Self::Mechanical,
        Self::Build,
        Self::Debug,
        Self::Scout,
        Self::Review,
        Self::Verification,
        Self::Architecture,
        Self::Migration,
        Self::Deployment,
        Self::Security,
        Self::Rescue,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mechanical => "mechanical",
            Self::Build => "build",
            Self::Debug => "debug",
            Self::Scout => "scout",
            Self::Review => "review",
            Self::Verification => "verification",
            Self::Architecture => "architecture",
            Self::Migration => "migration",
            Self::Deployment => "deployment",
            Self::Security => "security",
            Self::Rescue => "rescue",
        }
    }

    pub fn meaning(self) -> &'static str {
        &classification().facts(self).meaning
    }

    pub fn escalates(self) -> bool {
        classification().facts(self).escalates
    }

    pub fn minimum_tier(self) -> CheckingTier {
        classification().facts(self).minimum_tier
    }

    pub fn needs(self) -> [(&'static str, f64); 6] {
        let needs = &classification().facts(self).needs;
        [
            ("coding", needs.coding),
            ("reasoning", needs.reasoning),
            ("speed", needs.speed),
            ("cost", needs.cost),
            ("context", needs.context),
            ("tools", needs.tools),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assessment {
    pub class: TaskClass,
    pub is_narrow: bool,
    pub is_deep_work: bool,
}

impl Assessment {
    pub fn of(class: TaskClass) -> Self {
        Self {
            class,
            is_narrow: false,
            is_deep_work: false,
        }
    }

    pub fn escalates(self) -> bool {
        self.class.escalates() || self.is_deep_work
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Needs {
    coding: f64,
    reasoning: f64,
    speed: f64,
    cost: f64,
    context: f64,
    tools: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassFacts {
    meaning: String,
    escalates: bool,
    minimum_tier: CheckingTier,
    needs: Needs,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    Ask,
    Task,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleSource {
    class: TaskClass,
    #[serde(rename = "in")]
    scope: Scope,
    pattern: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    dropped_sections: Vec<String>,
    default_class: TaskClass,
    narrow: String,
    deep: String,
    classes: BTreeMap<TaskClass, ClassFacts>,
    rules: Vec<RuleSource>,
}

struct Rule {
    class: TaskClass,
    scope: Scope,
    pattern: Regex,
}

struct Classification {
    dropped_sections: Vec<String>,
    default_class: TaskClass,
    narrow: Regex,
    deep: Regex,
    classes: BTreeMap<TaskClass, ClassFacts>,
    rules: Vec<Rule>,
    code_span: Regex,
    path: Regex,
    task_heading: Regex,
}

fn parse(document: &str) -> Result<Classification> {
    let source: Source = serde_json::from_str(document)?;
    ensure!(
        TaskClass::ALL
            .iter()
            .all(|class| source.classes.contains_key(class)),
        "the classification must describe every class"
    );
    ensure!(
        source
            .classes
            .values()
            .all(|facts| !facts.meaning.trim().is_empty() && facts.meaning.len() <= 160),
        "every class needs a meaning of at most 160 characters"
    );
    ensure!(
        source.classes.values().all(|facts| {
            let needs = &facts.needs;
            [
                needs.coding,
                needs.reasoning,
                needs.speed,
                needs.cost,
                needs.context,
                needs.tools,
            ]
            .iter()
            .all(|need| (0.0..=1.0).contains(need))
        }),
        "every need is from 0 to 1"
    );
    ensure!(
        source
            .dropped_sections
            .iter()
            .all(|name| !name.trim().is_empty() && name.to_lowercase() == *name),
        "dropped sections are lowercase headings"
    );
    let rules = source
        .rules
        .into_iter()
        .map(|rule| {
            Ok(Rule {
                class: rule.class,
                scope: rule.scope,
                pattern: Regex::new(&rule.pattern)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Classification {
        dropped_sections: source.dropped_sections,
        default_class: source.default_class,
        narrow: Regex::new(&source.narrow)?,
        deep: Regex::new(&source.deep)?,
        classes: source.classes,
        rules,
        code_span: Regex::new("`[^`\n]*`")?,
        path: Regex::new(r"\S*[/\\]\S*")?,
        task_heading: Regex::new(r"(?m)^## task(?:[ \t]+[^\n]*)?\n")?,
    })
}

fn classification() -> &'static Classification {
    static CLASSIFICATION: OnceLock<Classification> = OnceLock::new();
    CLASSIFICATION.get_or_init(|| parse(DOCUMENT).expect("the embedded classification parses"))
}

impl Classification {
    fn facts(&self, class: TaskClass) -> &ClassFacts {
        &self.classes[&class]
    }

    fn kept_lines<'a>(&self, brief: &'a str) -> Vec<&'a str> {
        let mut kept = Vec::new();
        let mut is_dropped = false;
        let mut fence: Option<&str> = None;
        for line in brief.lines() {
            let trimmed = line.trim_start();
            if let Some(marker) = fence {
                if trimmed.starts_with(marker) {
                    fence = None;
                }
                continue;
            }
            if let Some(marker) = ["```", "~~~"]
                .into_iter()
                .find(|marker| trimmed.starts_with(marker))
            {
                fence = Some(marker);
                continue;
            }
            if let Some(heading) = trimmed.strip_prefix("## ") {
                let heading = heading.trim().to_lowercase();
                is_dropped = self
                    .dropped_sections
                    .iter()
                    .any(|name| heading.starts_with(name.as_str()));
            }
            if !is_dropped {
                kept.push(line);
            }
        }
        kept
    }

    fn ask_text(&self, brief: &str) -> String {
        let text = self.kept_lines(brief).join("\n").to_lowercase();
        let text = self.code_span.replace_all(&text, " ");
        self.path.replace_all(&text, " ").into_owned()
    }

    fn task_part<'a>(&self, ask: &'a str) -> &'a str {
        match self.task_heading.find(ask) {
            Some(heading) => {
                let rest = &ask[heading.end()..];
                rest.split("\n## ").next().unwrap_or(rest)
            }
            None => ask,
        }
    }

    fn assess(&self, brief: &str) -> Assessment {
        let ask = self.ask_text(brief);
        let task = self.task_part(&ask);
        let class = self
            .rules
            .iter()
            .find(|rule| {
                rule.pattern.is_match(match rule.scope {
                    Scope::Ask => &ask,
                    Scope::Task => task,
                })
            })
            .map_or(self.default_class, |rule| rule.class);
        let is_deep_work = self.deep.is_match(&ask);
        Assessment {
            class,
            is_narrow: !is_deep_work && self.narrow.is_match(&ask),
            is_deep_work,
        }
    }
}

pub fn task_ask(brief: &str) -> String {
    let rules = classification();
    let text = rules.kept_lines(brief).join("\n");
    rules
        .code_span
        .replace_all(&text, " ")
        .split_whitespace()
        .filter(|word| !word.contains(['/', '\\']))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn assess(brief: &str) -> Assessment {
    classification().assess(brief)
}

pub fn classify(brief: &str) -> TaskClass {
    assess(brief).class
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief(ask: &str) -> String {
        format!("# Brief x\n\n## Task\n\n{ask}\n")
    }

    #[test]
    fn eleven_classes_match_v1_order() {
        let cases = [
            (
                "Security review of the session cookie signing.",
                TaskClass::Security,
            ),
            (
                "Add Apple Pay to the Stripe checkout flow.",
                TaskClass::Security,
            ),
            (
                "Rework the checkout payment flow for saved cards.",
                TaskClass::Security,
            ),
            (
                "Add the migration that backfills tenant ids.",
                TaskClass::Migration,
            ),
            (
                "Commit the schema as code: add a new migration with the same idempotent change.",
                TaskClass::Migration,
            ),
            (
                "Migrate the job cache from one store to another.",
                TaskClass::Migration,
            ),
            (
                "Write and apply the migration that drops the legacy column.",
                TaskClass::Migration,
            ),
            (
                "Rearchitect the ingest pipeline around a queue.",
                TaskClass::Architecture,
            ),
            (
                "Rescue the abandoned branch and land it.",
                TaskClass::Rescue,
            ),
            (
                "Investigate why the nightly job doubles its rows and report.",
                TaskClass::Scout,
            ),
            (
                "Independently verify that the export totals match the ledger.",
                TaskClass::Verification,
            ),
            (
                "Review the PR for tenant isolation regressions.",
                TaskClass::Review,
            ),
            ("Read the routing table and summarize it.", TaskClass::Scout),
            ("1. Search for the scheduler entry point.", TaskClass::Scout),
            (
                "Fix the crash when the upload list is empty.",
                TaskClass::Debug,
            ),
            (
                "Fix the login regression. Read the deployment notes first.",
                TaskClass::Debug,
            ),
            (
                "Deploy main to production and verify the health endpoint.",
                TaskClass::Deployment,
            ),
            (
                "Rename the workspace label to atlas everywhere.",
                TaskClass::Mechanical,
            ),
            (
                "Add a dark-mode toggle to the settings page.",
                TaskClass::Build,
            ),
            (
                "Implement a settings page.\nRead the style guide first.",
                TaskClass::Build,
            ),
            ("Add a rename action to the project menu.", TaskClass::Build),
            (
                "Let users rename a workspace to any unique name.",
                TaskClass::Build,
            ),
            ("Add an audit log for admin actions.", TaskClass::Build),
            (
                "Make the cleanup command refuse a dirty project checkout.",
                TaskClass::Build,
            ),
        ];
        for (ask, class) in cases {
            assert_eq!(classify(&brief(ask)), class, "{ask}");
        }
        for class in TaskClass::ALL {
            assert!(
                cases.iter().any(|(_, expected)| *expected == class),
                "{class:?} has no phrase"
            );
        }
    }

    #[test]
    fn the_ask_drops_boilerplate_code_spans_and_paths() {
        let text = "# Brief x\n\n## Task\n\nAdd a button to the settings page using `scripts/migrations/check.sh` and docs/architecture.md.\n```sh\nrun the security scan\n```\n\n## Constraints\n\nDo not touch billing, the security scan, or any migration.\n\n## Authentication\n\nsign in with oauth\n";

        let class = classify(text);
        let ask = task_ask(text);

        assert_eq!(class, TaskClass::Build);
        assert_eq!(
            ask,
            "# Brief x ## Task Add a button to the settings page using and"
        );
        assert_eq!(
            classify("# Brief x\n\n## Task\n\nRun `scripts/migrations/check.sh` and report.\n"),
            TaskClass::Build
        );
    }

    #[test]
    fn a_mention_in_passing_is_not_the_ask() {
        let cases = [
            "Fix the drift detector: the root cause is ten triggers (migration 257).",
            "Fix the login regression after the rename sweep of the old product name.",
        ];
        for ask in cases {
            assert_eq!(classify(&brief(ask)), TaskClass::Debug, "{ask}");
        }
    }

    #[test]
    fn a_stored_deep_class_reads_as_architecture() {
        let stored: Vec<TaskClass> =
            serde_json::from_str(r#"["deep","implementation","build"]"#).unwrap();

        let written = serde_json::to_string(&stored).unwrap();

        assert_eq!(
            stored,
            [TaskClass::Architecture, TaskClass::Build, TaskClass::Build]
        );
        assert_eq!(written, r#"["architecture","build","build"]"#);
    }

    #[test]
    fn every_class_name_round_trips_through_its_serialized_form() {
        for class in TaskClass::ALL {
            let written = serde_json::to_value(class).unwrap();
            assert_eq!(written, serde_json::json!(class.name()));
            assert_eq!(serde_json::from_value::<TaskClass>(written).unwrap(), class);
        }
    }

    #[test]
    fn complexity_is_read_beside_the_class() {
        let deep = assess(&brief("Add a complex cross-cutting cache layer."));
        let narrow = assess(&brief("Add a single-file helper for dates."));
        let plain = assess(&brief("Add a helper for dates."));

        assert_eq!(
            (deep.class, deep.is_deep_work, deep.is_narrow),
            (TaskClass::Build, true, false)
        );
        assert!(deep.escalates());
        assert_eq!((narrow.is_deep_work, narrow.is_narrow), (false, true));
        assert!(!plain.escalates() && !plain.is_narrow);
    }

    #[test]
    fn class_minimum_tier_only_raises() {
        let change_sets: [&[&str]; 5] = [
            &[],
            &["README.md"],
            &["src/lib.rs"],
            &["src/auth/mod.rs"],
            &["crates/a/src/lib.rs", "crates/b/src/lib.rs"],
        ];
        for changed in change_sets {
            let changed: Vec<String> = changed.iter().map(|path| (*path).into()).collect();
            for lines in [1, 30, 500] {
                let tier_of = |class| {
                    crate::checking::decide(&crate::checking::TierInput {
                        class,
                        changed_paths: &changed,
                        changed_lines: lines,
                        is_user_facing: false,
                        is_public_interface: false,
                        project_risk_paths: &[],
                    })
                    .tier
                };
                let ordinary = tier_of(TaskClass::Build);
                for class in TaskClass::ALL {
                    let tier = tier_of(class);
                    assert!(tier >= class.minimum_tier(), "{class:?} {changed:?}");
                    if class == TaskClass::Mechanical {
                        assert!(tier <= ordinary, "{changed:?} {lines}");
                    } else {
                        assert_eq!(
                            tier,
                            ordinary.max(class.minimum_tier()),
                            "{class:?} {changed:?} {lines}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_playbook_file_still_parses() {
        let playbooks = crate::playbooks::load_builtin().unwrap();

        let classes: Vec<TaskClass> = playbooks
            .iter()
            .flat_map(|playbook| playbook.stages.iter().map(|stage| stage.task_class))
            .collect();

        assert_eq!(playbooks.len(), 4);
        assert!(classes.contains(&TaskClass::Architecture));
        assert!(classes.contains(&TaskClass::Build));
    }

    #[test]
    fn a_classification_missing_a_class_or_with_a_bad_pattern_is_refused() {
        let mut source: serde_json::Value = serde_json::from_str(DOCUMENT).unwrap();
        source["classes"].as_object_mut().unwrap().remove("rescue");
        assert!(parse(&source.to_string()).is_err());

        let mut source: serde_json::Value = serde_json::from_str(DOCUMENT).unwrap();
        source["rules"][0]["pattern"] = serde_json::json!("(unclosed");
        assert!(parse(&source.to_string()).is_err());

        assert!(parse(DOCUMENT).is_ok());
    }
}
