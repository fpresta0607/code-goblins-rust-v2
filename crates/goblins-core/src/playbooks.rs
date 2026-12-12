//! Playbooks: saved graphs for one kind of work. A playbook is data, validated
//! when loaded, and turns into an ordinary portfolio plan that the owner
//! reviews like any other CEO proposal. It grants no authority of its own.

use crate::{
    checking::CheckingTier,
    delivery_policy::TaskClass,
    overlap::Assignment,
    portfolio_queue::{NodeSpec, PlanSpec},
    projects::validate_id,
    tasks::TaskStepKind,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_OBJECTIVE_BYTES: usize = 4096;
const MAX_TITLE_BYTES: usize = 128;
const MAX_SKILLS: usize = 16;
const MAX_CONNECTORS: usize = 16;
const MAX_RULES: usize = 24;
const MAX_RULE_BYTES: usize = 512;
/// Stages are scheduled one at a time; the project's own gate is chosen by the
/// owner when reviewing the proposal.
const DEFAULT_GATE_ARGV: [&str; 5] = ["git", "diff", "--check", "--no-ext-diff", "--no-textconv"];

const BUILTIN_DOCUMENTS: [&str; 4] = [
    include_str!("../playbooks/design-work.json"),
    include_str!("../playbooks/bug-fix.json"),
    include_str!("../playbooks/new-feature.json"),
    include_str!("../playbooks/security-review.json"),
];

#[derive(Debug, thiserror::Error)]
pub enum PlaybookError {
    #[error("invalid playbook document: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("playbook {0} has no stages")]
    NoStages(String),
    #[error("duplicate playbook ID {0}")]
    DuplicatePlaybook(String),
    #[error("playbook {playbook} repeats stage ID {stage}")]
    DuplicateStage { playbook: String, stage: String },
    #[error("stage {stage} of playbook {playbook} depends on unknown stage {dependency}")]
    UnknownDependency {
        playbook: String,
        stage: String,
        dependency: String,
    },
    #[error("playbook {0} has a dependency cycle")]
    DependencyCycle(String),
    #[error("invalid playbook {playbook}: {reason}")]
    Invalid {
        playbook: String,
        reason: &'static str,
    },
    #[error("invalid {0} identifier")]
    InvalidIdentifier(&'static str),
    #[error("objective must be 1 to {MAX_OBJECTIVE_BYTES} bytes and contain no NUL")]
    InvalidObjective,
    #[error("fill every saved stage exactly once using its stage ID")]
    InvalidStageFill,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Playbook {
    pub id: String,
    pub title: String,
    pub when_to_use: String,
    pub default_tier: CheckingTier,
    /// Lead every stage's instruction, so each fresh session works under them.
    #[serde(default)]
    pub rules: Vec<String>,
    pub stages: Vec<Stage>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub title: String,
    pub role: TaskStepKind,
    pub depends_on: Vec<String>,
    pub task_class: TaskClass,
    pub skills: Vec<String>,
    pub connectors: Vec<Connector>,
    /// May use `{objective}` and `{project}`.
    pub instruction: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    pub id: String,
    pub is_optional: bool,
    pub fallback: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StageIntent {
    pub role: TaskStepKind,
    pub requested_lane: TaskClass,
    pub connectors: Vec<Connector>,
}

impl Stage {
    fn intent(&self) -> StageIntent {
        StageIntent {
            role: self.role,
            requested_lane: self.task_class,
            connectors: self.connectors.clone(),
        }
    }
}

impl StageIntent {
    pub fn validate(&self, skills: &[String]) -> Result<(), &'static str> {
        if skills.len() > MAX_SKILLS
            || skills.iter().collect::<BTreeSet<_>>().len() != skills.len()
            || skills.iter().any(|name| validate_id(name).is_err())
        {
            return Err("stage skills are repeated, invalid or too many");
        }
        if !matches!(
            self.role,
            TaskStepKind::Plan
                | TaskStepKind::Implement
                | TaskStepKind::Review
                | TaskStepKind::Verify
        ) {
            return Err("unsupported playbook stage role");
        }
        let ids: BTreeSet<_> = self.connectors.iter().map(|c| &c.id).collect();
        if ids.len() > MAX_CONNECTORS
            || ids.len() != self.connectors.len()
            || self.connectors.iter().any(|connector| {
                validate_id(&connector.id).is_err()
                    || connector.fallback.len() > MAX_RULE_BYTES
                    || connector.fallback.contains('\0')
                    || (connector.is_optional && connector.fallback.trim().is_empty())
            })
        {
            return Err(
                "use at most 16 unique connectors with bounded fallbacks for optional ones",
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PlaybookSummary {
    pub id: String,
    pub title: String,
    pub when_to_use: String,
    pub default_tier: CheckingTier,
    pub rules: Vec<String>,
    pub stages: Vec<StageSummary>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StageSummary {
    pub id: String,
    pub title: String,
    pub depends_on: Vec<String>,
    pub skills: Vec<String>,
    #[serde(flatten)]
    pub intent: StageIntent,
}

impl Playbook {
    pub fn summary(&self) -> PlaybookSummary {
        PlaybookSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            when_to_use: self.when_to_use.clone(),
            default_tier: self.default_tier,
            rules: self.rules.clone(),
            stages: self
                .stages
                .iter()
                .map(|stage| StageSummary {
                    id: stage.id.clone(),
                    title: stage.title.clone(),
                    depends_on: stage.depends_on.clone(),
                    skills: stage.skills.clone(),
                    intent: stage.intent(),
                })
                .collect(),
        }
    }
}

fn is_blank_or_oversized(text: &str, max: usize) -> bool {
    text.trim().is_empty() || text.len() > max || text.contains('\0')
}

fn validate(playbook: &Playbook) -> Result<(), PlaybookError> {
    let id = &playbook.id;
    let invalid = |reason: &'static str| PlaybookError::Invalid {
        playbook: id.clone(),
        reason,
    };
    if validate_id(id).is_err()
        || is_blank_or_oversized(&playbook.title, MAX_TITLE_BYTES)
        || is_blank_or_oversized(&playbook.when_to_use, 1024)
    {
        return Err(invalid("invalid ID, title or guidance"));
    }
    let rules: BTreeSet<_> = playbook.rules.iter().collect();
    if playbook.rules.len() > MAX_RULES
        || rules.len() != playbook.rules.len()
        || playbook
            .rules
            .iter()
            .any(|rule| is_blank_or_oversized(rule, MAX_RULE_BYTES))
    {
        return Err(invalid("rules are blank, repeated, too long or too many"));
    }
    if playbook.stages.is_empty() {
        return Err(PlaybookError::NoStages(id.clone()));
    }
    let mut stage_ids = BTreeSet::new();
    for stage in &playbook.stages {
        if validate_id(&stage.id).is_err() {
            return Err(invalid("invalid stage ID"));
        }
        if !stage_ids.insert(stage.id.as_str()) {
            return Err(PlaybookError::DuplicateStage {
                playbook: id.clone(),
                stage: stage.id.clone(),
            });
        }
        if is_blank_or_oversized(&stage.title, MAX_TITLE_BYTES)
            || is_blank_or_oversized(&stage.instruction, 8 * 1024)
        {
            return Err(invalid("stage title or instruction is empty or too long"));
        }
        stage.intent().validate(&stage.skills).map_err(invalid)?;
        let dependencies: BTreeSet<_> = stage.depends_on.iter().collect();
        if dependencies.len() != stage.depends_on.len() {
            return Err(invalid("a stage repeats a dependency"));
        }
    }
    for stage in &playbook.stages {
        if let Some(dependency) = stage
            .depends_on
            .iter()
            .find(|dependency| !stage_ids.contains(dependency.as_str()))
        {
            return Err(PlaybookError::UnknownDependency {
                playbook: id.clone(),
                stage: stage.id.clone(),
                dependency: dependency.clone(),
            });
        }
    }
    let mut resolved = BTreeSet::new();
    while resolved.len() < playbook.stages.len() {
        let before = resolved.len();
        for stage in &playbook.stages {
            if stage
                .depends_on
                .iter()
                .all(|dependency| resolved.contains(dependency.as_str()))
            {
                resolved.insert(stage.id.as_str());
            }
        }
        if resolved.len() == before {
            return Err(PlaybookError::DependencyCycle(id.clone()));
        }
    }
    Ok(())
}

pub fn parse(document: &str) -> Result<Playbook, PlaybookError> {
    let playbook: Playbook = serde_json::from_str(document)?;
    validate(&playbook)?;
    Ok(playbook)
}

fn load(documents: &[&str]) -> Result<Vec<Playbook>, PlaybookError> {
    let mut playbooks: Vec<Playbook> = Vec::new();
    for document in documents {
        let playbook = parse(document)?;
        if playbooks.iter().any(|loaded| loaded.id == playbook.id) {
            return Err(PlaybookError::DuplicatePlaybook(playbook.id));
        }
        playbooks.push(playbook);
    }
    Ok(playbooks)
}

pub fn load_builtin() -> Result<Vec<Playbook>, PlaybookError> {
    load(&BUILTIN_DOCUMENTS)
}

fn task_instruction(rules: &[String], stage: &Stage, project_id: &str, objective: &str) -> String {
    let mut text = String::new();
    if !rules.is_empty() {
        text.push_str("Rules that lead this work:\n");
        for rule in rules {
            text.push_str(&format!("- {rule}\n"));
        }
        text.push('\n');
    }
    text.push_str(
        &stage
            .instruction
            .replace("{project}", project_id)
            .replace("{objective}", objective),
    );
    text.push_str(&format!(
        "\n\nRole: {}.",
        format!("{:?}", stage.role).to_lowercase()
    ));
    for connector in &stage.connectors {
        if connector.is_optional {
            text.push_str(&format!(
                "\nConnector {} (optional): if it is not available, {}.",
                connector.id,
                connector.fallback.trim_end_matches('.')
            ));
        } else {
            text.push_str(&format!("\nConnector {} (required).", connector.id));
        }
    }
    text
}

pub(crate) fn catalog_revision(proposal_id: &str) -> String {
    use sha2::{Digest, Sha256};

    let mut digest = Sha256::new();
    digest.update(proposal_id);
    for document in BUILTIN_DOCUMENTS {
        digest.update(document.as_bytes());
    }
    hex::encode(digest.finalize())
}

pub fn builtin_summaries() -> Result<Vec<PlaybookSummary>, PlaybookError> {
    Ok(load_builtin()?.iter().map(Playbook::summary).collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageFill {
    pub touches: Vec<String>,
    pub assignment: Assignment,
}

pub fn instantiate(
    playbook: &Playbook,
    plan_id: &str,
    project_id: &str,
    objective: &str,
    mut stages: BTreeMap<String, StageFill>,
) -> Result<PlanSpec, PlaybookError> {
    validate_id(plan_id).map_err(|_| PlaybookError::InvalidIdentifier("plan"))?;
    validate_id(project_id).map_err(|_| PlaybookError::InvalidIdentifier("project"))?;
    if is_blank_or_oversized(objective, MAX_OBJECTIVE_BYTES) {
        return Err(PlaybookError::InvalidObjective);
    }
    if stages.len() != playbook.stages.len() {
        return Err(PlaybookError::InvalidStageFill);
    }
    let mut nodes = Vec::with_capacity(stages.len());
    for stage in &playbook.stages {
        let fill = stages
            .remove(&stage.id)
            .ok_or(PlaybookError::InvalidStageFill)?;
        nodes.push(NodeSpec {
            id: stage.id.clone(),
            depends_on: stage.depends_on.clone(),
            priority: 0,
            task: json!({
                "project_id": project_id,
                "title": stage.title,
                "instruction": task_instruction(&playbook.rules, stage, project_id, objective),
                "worker": {},
                "reviewer": {},
                "gate": {"argv": DEFAULT_GATE_ARGV},
                "skills": stage.skills,
                "touches": fill.touches,
                "class": stage.task_class,
                "stage": stage.intent(),
                "tier_floor": playbook.default_tier,
            }),
            follows: None,
            assignment: Some(fill.assignment),
        });
    }
    Ok(PlanSpec {
        id: plan_id.into(),
        title: playbook.title.clone(),
        max_active: 1,
        nodes,
        not_before_ms: None,
        deadline_ms: None,
        repeat: None,
        questions: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlap::AssignmentChoice;
    use serde_json::Value;

    fn fills(playbook: &Playbook) -> BTreeMap<String, StageFill> {
        playbook
            .stages
            .iter()
            .map(|stage| {
                (
                    stage.id.clone(),
                    StageFill {
                        touches: vec!["src".into()],
                        assignment: Assignment {
                            choice: AssignmentChoice::New,
                            behind: None,
                            reason: "Separate work.".into(),
                        },
                    },
                )
            })
            .collect()
    }

    fn builtin(id: &str) -> Playbook {
        load_builtin()
            .unwrap()
            .into_iter()
            .find(|playbook| playbook.id == id)
            .unwrap()
    }

    fn stage(id: &str, depends_on: &[&str]) -> Value {
        json!({
            "id": id,
            "title": id,
            "role": "implement",
            "depends_on": depends_on,
            "task_class": "build",
            "skills": [],
            "connectors": [],
            "instruction": "{objective} in {project}"
        })
    }

    fn document(stages: Vec<Value>) -> String {
        json!({
            "id": "sample",
            "title": "Sample",
            "when_to_use": "a test",
            "default_tier": "standard",
            "stages": stages
        })
        .to_string()
    }

    #[test]
    fn the_four_built_in_playbooks_load_with_their_stage_graphs() {
        type ExpectedStage<'a> = (&'a str, TaskStepKind, Vec<&'a str>);
        let expected: BTreeMap<&str, Vec<ExpectedStage>> = BTreeMap::from([
            (
                "design-work",
                vec![
                    ("research", TaskStepKind::Plan, vec![]),
                    ("direction", TaskStepKind::Plan, vec!["research"]),
                    ("build", TaskStepKind::Implement, vec!["direction"]),
                    ("critique", TaskStepKind::Review, vec!["build"]),
                    ("browser-test", TaskStepKind::Verify, vec!["critique"]),
                ],
            ),
            (
                "bug-fix",
                vec![
                    ("reproduce", TaskStepKind::Implement, vec![]),
                    ("fix", TaskStepKind::Implement, vec!["reproduce"]),
                    ("review", TaskStepKind::Review, vec!["fix"]),
                    ("test", TaskStepKind::Verify, vec!["review"]),
                ],
            ),
            (
                "new-feature",
                vec![
                    ("plan", TaskStepKind::Plan, vec![]),
                    ("build", TaskStepKind::Implement, vec!["plan"]),
                    ("review", TaskStepKind::Review, vec!["build"]),
                    ("test", TaskStepKind::Verify, vec!["review"]),
                    ("finish", TaskStepKind::Implement, vec!["test"]),
                ],
            ),
            (
                "security-review",
                vec![
                    ("scan", TaskStepKind::Plan, vec![]),
                    ("review", TaskStepKind::Review, vec!["scan"]),
                    ("report", TaskStepKind::Plan, vec!["review"]),
                ],
            ),
        ]);
        let loaded = load_builtin().unwrap();
        assert_eq!(loaded.len(), expected.len());
        for playbook in loaded {
            let stages: Vec<_> = playbook
                .stages
                .iter()
                .map(|stage| {
                    (
                        stage.id.as_str(),
                        stage.role,
                        stage
                            .depends_on
                            .iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>(),
                    )
                })
                .collect();
            assert_eq!(stages, expected[playbook.id.as_str()], "{}", playbook.id);
        }
    }

    #[test]
    fn design_work_names_its_skills_connectors_and_free_fallbacks() {
        let design = builtin("design-work");
        let by_id: BTreeMap<_, _> = design.stages.iter().map(|s| (s.id.as_str(), s)).collect();
        assert_eq!(by_id["direction"].skills, ["frontend-design"]);
        assert_eq!(by_id["build"].skills, ["shadcn"]);
        assert_eq!(
            by_id["critique"].skills,
            ["web-design-guidelines", "design-loop"]
        );
        let connectors = |id: &str| -> Vec<(String, bool, String)> {
            by_id[id]
                .connectors
                .iter()
                .map(|c| (c.id.clone(), c.is_optional, c.fallback.clone()))
                .collect()
        };
        let research = connectors("research");
        assert_eq!(
            research.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
            ["mobbin", "21st"]
        );
        assert!(
            research
                .iter()
                .all(|c| c.1 && c.2.contains("tell the owner in one line"))
        );
        let build = connectors("build");
        assert_eq!(
            build.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
            ["context7", "21st", "magic-patterns"]
        );
        assert!(build.iter().all(|c| c.1 && !c.2.is_empty()));
        for id in ["21st", "magic-patterns"] {
            let fallback = &build.iter().find(|c| c.0 == id).unwrap().2;
            assert_eq!(fallback, "build from the project's own components");
        }
    }

    #[test]
    fn the_security_review_writes_no_code() {
        let review = builtin("security-review");
        assert!(
            review
                .stages
                .iter()
                .all(|stage| !matches!(stage.role, TaskStepKind::Implement | TaskStepKind::Repair))
        );
        assert_eq!(review.default_tier, CheckingTier::Critical);
    }

    #[test]
    fn invalid_documents_are_refused_with_a_specific_error() {
        type Check = fn(&PlaybookError) -> bool;
        let cases: Vec<(&str, String, Check)> = vec![
            ("no stages", document(vec![]), |e| {
                matches!(e, PlaybookError::NoStages(_))
            }),
            (
                "duplicate stage",
                document(vec![stage("a", &[]), stage("a", &[])]),
                |e| matches!(e, PlaybookError::DuplicateStage { .. }),
            ),
            (
                "unknown dependency",
                document(vec![stage("a", &["missing"])]),
                |e| matches!(e, PlaybookError::UnknownDependency { .. }),
            ),
            ("self dependency", document(vec![stage("a", &["a"])]), |e| {
                matches!(e, PlaybookError::DependencyCycle(_))
            }),
            (
                "cycle",
                document(vec![stage("a", &["b"]), stage("b", &["a"])]),
                |e| matches!(e, PlaybookError::DependencyCycle(_)),
            ),
            (
                "repeated dependency",
                document(vec![stage("a", &[]), stage("b", &["a", "a"])]),
                |e| matches!(e, PlaybookError::Invalid { .. }),
            ),
            (
                "internal repair role",
                document(vec![{
                    let mut value = stage("a", &[]);
                    value["role"] = json!("repair");
                    value
                }]),
                |e| matches!(e, PlaybookError::Invalid { .. }),
            ),
            (
                "unknown role",
                document(vec![{
                    let mut value = stage("a", &[]);
                    value["role"] = json!("wizard");
                    value
                }]),
                |e| matches!(e, PlaybookError::Parse(_)),
            ),
            (
                "unknown field",
                document(vec![{
                    let mut value = stage("a", &[]);
                    value["surprise"] = json!(true);
                    value
                }]),
                |e| matches!(e, PlaybookError::Parse(_)),
            ),
            (
                "optional connector without a fallback",
                document(vec![{
                    let mut value = stage("a", &[]);
                    value["connectors"] =
                        json!([{"id":"mobbin","is_optional":true,"fallback":" "}]);
                    value
                }]),
                |e| matches!(e, PlaybookError::Invalid { .. }),
            ),
            (
                "blank instruction",
                document(vec![{
                    let mut value = stage("a", &[]);
                    value["instruction"] = json!(" ");
                    value
                }]),
                |e| matches!(e, PlaybookError::Invalid { .. }),
            ),
            ("unsafe stage ID", document(vec![stage("a b", &[])]), |e| {
                matches!(e, PlaybookError::Invalid { .. })
            }),
            (
                "repeated skill",
                document(vec![{
                    let mut value = stage("a", &[]);
                    value["skills"] = json!(["shadcn", "shadcn"]);
                    value
                }]),
                |e| matches!(e, PlaybookError::Invalid { .. }),
            ),
        ];
        for (name, text, is_expected) in cases {
            let error = parse(&text).expect_err(name);
            assert!(is_expected(&error), "{name}: {error}");
        }
    }

    #[test]
    fn a_valid_small_document_parses() {
        let playbook = parse(&document(vec![stage("a", &[]), stage("b", &["a"])])).unwrap();
        assert_eq!(playbook.stages.len(), 2);
    }

    #[test]
    fn instantiate_mirrors_the_stages_as_valid_task_templates() {
        let design = builtin("design-work");
        let spec = instantiate(
            &design,
            "design-plan",
            "site",
            "Rework the pricing page",
            fills(&design),
        )
        .unwrap();
        assert_eq!(spec.id, "design-plan");
        assert_eq!(spec.title, "Design work");
        assert_eq!(spec.nodes.len(), design.stages.len());
        for (node, stage) in spec.nodes.iter().zip(&design.stages) {
            assert_eq!(node.id, stage.id);
            assert_eq!(node.depends_on, stage.depends_on);
            let task = node.task.as_object().unwrap();
            assert!(!task.contains_key("id"));
            assert_eq!(task["project_id"], "site");
            assert_eq!(task["title"], stage.title.as_str());
            assert_eq!(task["skills"], json!(stage.skills));
            assert_eq!(task["class"], json!(stage.task_class));
            assert_eq!(task["stage"]["role"], json!(stage.role));
            assert_eq!(task["stage"]["requested_lane"], task["class"]);
            assert_eq!(task["stage"]["connectors"], json!(stage.connectors));
            assert_eq!(task["tier_floor"], json!(design.default_tier));
            assert!(!task["gate"]["argv"].as_array().unwrap().is_empty());
            let instruction = task["instruction"].as_str().unwrap();
            assert!(instruction.contains("Rework the pricing page"));
            assert!(instruction.contains("site"));
            assert!(!instruction.contains("{objective}") && !instruction.contains("{project}"));
        }
    }

    #[test]
    fn instantiate_tells_the_worker_the_role_and_connector_fallbacks() {
        let design = builtin("design-work");
        let spec = instantiate(&design, "p", "site", "Rework the page", fills(&design)).unwrap();
        let research = spec.nodes[0].task["instruction"].as_str().unwrap();
        assert!(research.contains("Role: plan."));
        assert!(research.contains(
            "Connector mobbin (optional): if it is not available, study the live sites of comparable products and free galleries, and tell the owner in one line that Mobbin would add more."
        ));
        let build = spec.nodes[2].task["instruction"].as_str().unwrap();
        assert!(build.contains("build from the project's own components"));
    }

    #[test]
    fn instantiate_leads_every_stage_with_the_playbook_rules() {
        let design = builtin("design-work");
        assert!(design.rules[0].contains("DESIGN.md"));

        let spec = instantiate(&design, "p", "site", "Rework the page", fills(&design)).unwrap();

        for node in &spec.nodes {
            let instruction = node.task["instruction"].as_str().unwrap();
            assert!(
                instruction.starts_with("Rules that lead this work:\n- "),
                "{}",
                node.id
            );
            for rule in &design.rules {
                assert!(instruction.contains(rule.as_str()), "{}: {rule}", node.id);
            }
        }
    }

    #[test]
    fn a_playbook_without_rules_adds_no_rules_heading() {
        let bug = builtin("bug-fix");
        assert!(bug.rules.is_empty());

        let spec = instantiate(&bug, "p", "site", "Fix the crash", fills(&bug)).unwrap();

        assert!(spec.nodes.iter().all(|node| {
            !node.task["instruction"]
                .as_str()
                .unwrap()
                .contains("Rules that lead")
        }));
    }

    #[test]
    fn blank_repeated_or_oversized_rules_are_refused() {
        let with_rules = |rules: Value| {
            let mut playbook: Value =
                serde_json::from_str(&document(vec![stage("a", &[])])).unwrap();
            playbook["rules"] = rules;
            playbook.to_string()
        };
        let too_long = "x".repeat(MAX_RULE_BYTES + 1);
        let too_many: Vec<String> = (0..=MAX_RULES)
            .map(|index| format!("rule {index}"))
            .collect();
        for rules in [
            json!(["  "]),
            json!(["same", "same"]),
            json!([too_long]),
            json!(too_many),
        ] {
            let error = parse(&with_rules(rules.clone())).unwrap_err();
            assert!(
                matches!(error, PlaybookError::Invalid { .. }),
                "{rules}: {error}"
            );
        }
        assert_eq!(
            parse(&with_rules(json!(["Keep it plain."]))).unwrap().rules,
            ["Keep it plain."]
        );
    }

    #[test]
    fn instantiate_keeps_placeholders_inside_the_objective_literal() {
        let bug = builtin("bug-fix");
        let spec = instantiate(
            &bug,
            "p",
            "site",
            "handle {project} and {objective}",
            fills(&bug),
        )
        .unwrap();
        let instruction = spec.nodes[0].task["instruction"].as_str().unwrap();
        assert!(instruction.contains("handle {project} and {objective}"));
    }

    #[test]
    fn instantiate_refuses_a_bad_identifier_or_objective() {
        let bug = builtin("bug-fix");
        let too_long = "x".repeat(MAX_OBJECTIVE_BYTES + 1);
        let cases: [(&str, &str, &str); 6] = [
            ("bad plan", "site", "fine"),
            ("plan", "bad project", "fine"),
            ("plan", "site", "   "),
            ("plan", "site", ""),
            ("plan", "site", "nul\0byte"),
            ("plan", "site", &too_long),
        ];
        for (plan_id, project_id, objective) in cases {
            let error = instantiate(&bug, plan_id, project_id, objective, fills(&bug)).unwrap_err();
            assert!(
                matches!(
                    error,
                    PlaybookError::InvalidIdentifier(_) | PlaybookError::InvalidObjective
                ),
                "{plan_id}/{project_id}: {error}"
            );
        }
    }

    #[test]
    fn duplicate_playbook_ids_are_refused() {
        let text = document(vec![stage("a", &[])]);
        let error = load(&[&text, &text]).unwrap_err();
        assert!(matches!(error, PlaybookError::DuplicatePlaybook(_)));
    }
}
