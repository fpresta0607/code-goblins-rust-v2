use super::{
    Connector, MAX_INSTRUCTION_BYTES, MAX_RULE_BYTES, MAX_RULES, MAX_TITLE_BYTES, Playbook,
    PlaybookError, Stage, validate,
};
use crate::{
    checking::CheckingTier,
    delivery_policy::TaskClass,
    portfolio_queue::{MAX_NODES, NodeSpec, PlanSpec},
    projects::validate_id,
    shows::visible,
    tasks::TaskStepKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const RULES_HEADING: &str = "Rules that lead this work:";
const ROLE_LEAD: &str = "\n\nRole: ";
const ROLES: [TaskStepKind; 8] = [
    TaskStepKind::Plan,
    TaskStepKind::Implement,
    TaskStepKind::Verify,
    TaskStepKind::Repair,
    TaskStepKind::Review,
    TaskStepKind::ProductTest,
    TaskStepKind::SecurityReview,
    TaskStepKind::AdversarialTest,
];
const DEFAULT_ROLE: TaskStepKind = TaskStepKind::Implement;
const TEMPLATE_KEYS: [&str; 7] = [
    "base",
    "worker",
    "reviewer",
    "gate",
    "repair_budget",
    "class",
    "tier_floor",
];

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct GraphRefused(pub String);

fn refused<T>(reason: impl Into<String>) -> Result<T, GraphRefused> {
    Err(GraphRefused(reason.into()))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub rules: Vec<String>,
    pub stages: Vec<GraphStage>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GraphStage {
    pub id: String,
    pub title: String,
    pub role: TaskStepKind,
    pub depends_on: Vec<String>,
    pub project_id: String,
    pub instruction: String,
}

#[derive(Debug, PartialEq)]
struct Parts {
    rules: Vec<String>,
    body: String,
    role: Option<TaskStepKind>,
    connectors: Vec<Connector>,
}

fn role_name(role: TaskStepKind) -> String {
    format!("{role:?}").to_lowercase()
}

fn with_rules(rules: &[String], body: &str) -> String {
    if rules.is_empty() {
        return body.to_owned();
    }
    let mut text = format!("{RULES_HEADING}\n");
    for rule in rules {
        text.push_str(&format!("- {rule}\n"));
    }
    text.push('\n');
    text.push_str(body);
    text
}

pub(super) fn compose(
    rules: &[String],
    body: &str,
    role: TaskStepKind,
    connectors: &[Connector],
) -> String {
    let mut text = with_rules(rules, body);
    text.push_str(&format!("{ROLE_LEAD}{}.", role_name(role)));
    for connector in connectors {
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

fn leading_rules(text: &str) -> Option<(Vec<String>, &str)> {
    let mut rest = text.strip_prefix(RULES_HEADING)?.strip_prefix('\n')?;
    let mut rules = Vec::new();
    loop {
        let (line, after) = rest.split_once('\n')?;
        if line.is_empty() {
            return (!rules.is_empty()).then_some((rules, after));
        }
        rules.push(line.strip_prefix("- ")?.to_owned());
        rest = after;
    }
}

fn connector_line(line: &str) -> Option<Connector> {
    let rest = line.strip_prefix("Connector ")?;
    let (id, is_optional, fallback) = match rest.strip_suffix(" (required).") {
        Some(id) => (id, false, ""),
        None => {
            let (id, fallback) = rest.split_once(" (optional): if it is not available, ")?;
            (id, true, fallback.strip_suffix('.')?)
        }
    };
    validate_id(id).ok()?;
    Some(Connector {
        id: id.to_owned(),
        is_optional,
        fallback: fallback.to_owned(),
    })
}

fn trailing_role(text: &str) -> Option<(&str, TaskStepKind, Vec<Connector>)> {
    let (body, trailer) = text.rsplit_once(ROLE_LEAD)?;
    let mut lines = trailer.split('\n');
    let named = lines.next()?.strip_suffix('.')?;
    let role = ROLES.into_iter().find(|role| role_name(*role) == named)?;
    let connectors = lines.map(connector_line).collect::<Option<Vec<_>>>()?;
    Some((body, role, connectors))
}

fn split(text: &str) -> Parts {
    let (rules, rest) = leading_rules(text).unwrap_or((Vec::new(), text));
    match trailing_role(rest) {
        Some((body, role, connectors)) => Parts {
            rules,
            body: body.to_owned(),
            role: Some(role),
            connectors,
        },
        None => Parts {
            rules,
            body: rest.to_owned(),
            role: None,
            connectors: Vec::new(),
        },
    }
}

fn text_of<'a>(node: &'a NodeSpec, key: &str) -> &'a str {
    node.task[key].as_str().unwrap_or_default()
}

fn parts_of(spec: &PlanSpec) -> (Vec<String>, Vec<Parts>) {
    let parts: Vec<Parts> = spec
        .nodes
        .iter()
        .map(|node| split(text_of(node, "instruction")))
        .collect();
    let shared = parts
        .first()
        .map(|first| first.rules.clone())
        .filter(|rules| parts.iter().all(|parts| &parts.rules == rules))
        .unwrap_or_default();
    (shared, parts)
}

pub fn graph_of(spec: &PlanSpec) -> Graph {
    let (rules, parts) = parts_of(spec);
    let stages = spec
        .nodes
        .iter()
        .zip(parts)
        .map(|(node, parts)| GraphStage {
            id: node.id.clone(),
            title: text_of(node, "title").to_owned(),
            role: parts.role.unwrap_or(DEFAULT_ROLE),
            depends_on: node.depends_on.clone(),
            project_id: text_of(node, "project_id").to_owned(),
            instruction: if rules.is_empty() {
                with_rules(&parts.rules, &parts.body)
            } else {
                parts.body
            },
        })
        .collect();
    Graph { rules, stages }
}

fn clip(text: &str, max: usize) -> String {
    text[..text.floor_char_boundary(max)].trim_end().to_owned()
}

fn line(text: &str, max: usize) -> String {
    clip(visible(text).trim(), max)
}

fn block(text: &str, max: usize) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| visible(line).trim_end().to_owned())
        .collect();
    clip(lines.join("\n").trim(), max)
}

fn cleaned(graph: &Graph) -> Result<Graph, GraphRefused> {
    if graph.stages.is_empty() || graph.stages.len() > MAX_NODES {
        return refused(format!("a plan has 1 to {MAX_NODES} stages"));
    }
    if graph.rules.len() > MAX_RULES {
        return refused(format!("a plan leads with at most {MAX_RULES} rules"));
    }
    let rules: Vec<String> = graph
        .rules
        .iter()
        .map(|rule| line(rule, MAX_RULE_BYTES))
        .collect();
    if rules.iter().any(String::is_empty) {
        return refused("a rule cannot be blank");
    }
    if rules.iter().collect::<BTreeSet<_>>().len() != rules.len() {
        return refused("a rule is written twice");
    }
    let mut ids = BTreeSet::new();
    let mut stages = Vec::new();
    for stage in &graph.stages {
        if validate_id(&stage.id).is_err() || validate_id(&stage.project_id).is_err() {
            return refused(
                "a stage and its project are named with 1 to 128 letters, digits, dots, dashes or underscores",
            );
        }
        if !ids.insert(stage.id.as_str()) {
            return refused(format!("stage {} is in the plan twice", stage.id));
        }
        let title = line(&stage.title, MAX_TITLE_BYTES);
        let instruction = block(&stage.instruction, MAX_INSTRUCTION_BYTES);
        if title.is_empty() || instruction.is_empty() {
            return refused(format!(
                "stage {} needs a title and an instruction",
                stages.len() + 1
            ));
        }
        stages.push(GraphStage {
            title,
            instruction,
            ..stage.clone()
        });
    }
    for stage in &stages {
        let dependencies: BTreeSet<_> = stage.depends_on.iter().collect();
        if dependencies.len() != stage.depends_on.len() || dependencies.contains(&stage.id) {
            return refused(format!(
                "stage {} names itself or one stage twice in what it waits for",
                stage.id
            ));
        }
        if let Some(missing) = stage
            .depends_on
            .iter()
            .find(|dependency| !ids.contains(dependency.as_str()))
        {
            return refused(format!(
                "stage {} waits for {missing}, which is not in the plan",
                stage.id
            ));
        }
    }
    let mut resolved = BTreeSet::new();
    while resolved.len() < stages.len() {
        let before = resolved.len();
        for stage in &stages {
            if stage
                .depends_on
                .iter()
                .all(|dependency| resolved.contains(dependency.as_str()))
            {
                resolved.insert(stage.id.as_str());
            }
        }
        if resolved.len() == before {
            return refused("the stages wait for each other in a ring");
        }
    }
    Ok(Graph { rules, stages })
}

fn template(spec: &PlanSpec, project_id: &str) -> Value {
    let mut task = json!({ "project_id": project_id });
    let like = spec
        .nodes
        .iter()
        .find(|node| text_of(node, "project_id") == project_id)
        .or(spec.nodes.first());
    if let Some(like) = like {
        for key in TEMPLATE_KEYS {
            if let Some(value) = like.task.get(key) {
                task[key] = value.clone();
            }
        }
    }
    task
}

fn has_follow_up(spec: &PlanSpec) -> bool {
    spec.nodes.iter().any(|node| node.follows.is_some())
}

pub fn edited(spec: &PlanSpec, graph: &Graph) -> Result<PlanSpec, GraphRefused> {
    if has_follow_up(spec) {
        return refused("a plan that follows up running work cannot be edited");
    }
    let graph = cleaned(graph)?;
    if graph == graph_of(spec) {
        return Ok(spec.clone());
    }
    let mut nodes = Vec::new();
    for stage in &graph.stages {
        let stored = spec.nodes.iter().find(|node| node.id == stage.id);
        if stored.is_some_and(|node| text_of(node, "project_id") != stage.project_id) {
            return refused(format!(
                "stage {} keeps its project; add a new stage for another project",
                stage.id
            ));
        }
        let mut task = match stored {
            Some(node) => node.task.clone(),
            None => template(spec, &stage.project_id),
        };
        let connectors = stored
            .map(|node| split(text_of(node, "instruction")).connectors)
            .unwrap_or_default();
        task["title"] = json!(stage.title);
        task["instruction"] = json!(compose(
            &graph.rules,
            &stage.instruction,
            stage.role,
            &connectors
        ));
        nodes.push(NodeSpec {
            id: stage.id.clone(),
            priority: stored.map_or(0, |node| node.priority),
            depends_on: stage.depends_on.clone(),
            task,
            follows: None,
            assignment: stored.and_then(|node| node.assignment.clone()),
        });
    }
    let questions = spec
        .questions
        .iter()
        .filter(|question| nodes.iter().any(|node| node.id == question.node_id))
        .cloned()
        .collect();
    Ok(PlanSpec {
        nodes,
        questions,
        ..spec.clone()
    })
}

pub(super) fn playbook_of(
    spec: &PlanSpec,
    id: String,
    title: String,
    when_to_use: String,
) -> Result<Playbook, PlaybookError> {
    if has_follow_up(spec) {
        return Err(PlaybookError::Invalid {
            playbook: id,
            reason: "a plan that follows up running work cannot be saved as a playbook",
        });
    }
    let (rules, parts) = parts_of(spec);
    let stages = spec
        .nodes
        .iter()
        .zip(parts)
        .map(|(node, parts)| Stage {
            id: node.id.clone(),
            title: text_of(node, "title").to_owned(),
            role: parts.role.unwrap_or(DEFAULT_ROLE),
            depends_on: node.depends_on.clone(),
            task_class: serde_json::from_value(node.task["class"].clone())
                .unwrap_or(TaskClass::Build),
            skills: serde_json::from_value(node.task["skills"].clone()).unwrap_or_default(),
            connectors: parts.connectors,
            instruction: if rules.is_empty() {
                with_rules(&parts.rules, &parts.body)
            } else {
                parts.body
            },
        })
        .collect();
    let default_tier = spec
        .nodes
        .iter()
        .filter_map(|node| serde_json::from_value(node.task["tier_floor"].clone()).ok())
        .max()
        .unwrap_or(CheckingTier::Standard);
    let playbook = Playbook {
        id,
        title,
        when_to_use,
        default_tier,
        rules,
        stages,
    };
    validate(&playbook)?;
    Ok(playbook)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playbooks::{instantiate, load_builtin};

    fn stage(id: &str, depends_on: &[&str]) -> GraphStage {
        GraphStage {
            id: id.into(),
            title: format!("Stage {id}"),
            role: TaskStepKind::Implement,
            depends_on: depends_on.iter().map(|id| (*id).to_owned()).collect(),
            project_id: "atlas".into(),
            instruction: format!("Do {id}."),
        }
    }

    fn written() -> PlanSpec {
        let node = |id: &str, depends_on: &[&str]| NodeSpec {
            id: id.into(),
            priority: 7,
            depends_on: depends_on.iter().map(|id| (*id).to_owned()).collect(),
            task: json!({"project_id":"atlas","title":format!("Stage {id}"),"instruction":format!("Do {id}."),
                "worker":{"selection":{"mode":"auto"}},"reviewer":{},"gate":{"argv":["cargo","test"]},
                "skills":["rust"],"touches":["src"]}),
            follows: None,
            assignment: None,
        };
        PlanSpec {
            id: "plan".into(),
            title: "Plan".into(),
            max_active: 1,
            not_before_ms: None,
            deadline_ms: None,
            repeat: None,
            nodes: vec![node("build", &[]), node("check", &["build"])],
            questions: Vec::new(),
        }
    }

    fn reason(spec: &PlanSpec, graph: &Graph) -> String {
        edited(spec, graph).unwrap_err().0
    }

    #[test]
    fn every_builtin_stage_reads_back_as_the_rules_role_and_text_it_was_made_from() {
        for playbook in load_builtin().unwrap() {
            let spec = instantiate(&playbook, "plan", "atlas", "Ship the thing").unwrap();

            let graph = graph_of(&spec);

            assert_eq!(graph.rules, playbook.rules, "{}", playbook.id);
            for ((stage, shown), node) in playbook.stages.iter().zip(&graph.stages).zip(&spec.nodes)
            {
                assert_eq!(shown.role, stage.role);
                assert_eq!(shown.depends_on, stage.depends_on);
                assert_eq!(
                    shown.instruction,
                    stage
                        .instruction
                        .replace("{project}", "atlas")
                        .replace("{objective}", "Ship the thing")
                );
                let parts = split(text_of(node, "instruction"));
                assert_eq!(
                    compose(
                        &parts.rules,
                        &parts.body,
                        parts.role.unwrap(),
                        &parts.connectors
                    ),
                    text_of(node, "instruction")
                );
                assert_eq!(parts.connectors.len(), stage.connectors.len());
            }
            assert_eq!(edited(&spec, &graph).unwrap(), spec);
        }
    }

    #[test]
    fn a_written_graph_shows_its_text_whole_and_an_unchanged_edit_changes_nothing() {
        let spec = written();

        let graph = graph_of(&spec);

        assert_eq!(graph.rules, Vec::<String>::new());
        assert_eq!(
            graph.stages,
            [stage("build", &[]), stage("check", &["build"])]
        );
        assert_eq!(edited(&spec, &graph).unwrap(), spec);
    }

    #[test]
    fn an_edit_reorders_adds_removes_and_rewrites_stages_and_leads_each_with_the_rules() {
        let spec = written();
        let mut review = stage("review", &["check"]);
        review.role = TaskStepKind::Review;
        let mut check = stage("check", &[]);
        check.title = "  Check\u{200b} it\nfirst ".into();
        check.instruction = "Run the checks.\r\n\u{202e}Twice.".into();
        let graph = Graph {
            rules: vec!["Keep the change small.\u{0007}".into()],
            stages: vec![check, review],
        };

        let plan = edited(&spec, &graph).unwrap();

        assert_eq!(
            plan.nodes.iter().map(|node| &node.id).collect::<Vec<_>>(),
            ["check", "review"]
        );
        let check = &plan.nodes[0];
        assert_eq!(check.task["title"], "Check it first");
        assert_eq!(
            check.task["instruction"],
            "Rules that lead this work:\n- Keep the change small.\n\nRun the checks.\nTwice.\n\nRole: implement."
        );
        assert_eq!(check.priority, 7);
        assert_eq!(check.depends_on, Vec::<String>::new());
        assert_eq!(check.task["skills"], json!(["rust"]));
        assert_eq!(check.task["touches"], json!(["src"]));
        let review = &plan.nodes[1];
        assert_eq!(review.depends_on, ["check"]);
        assert_eq!(review.priority, 0);
        assert_eq!(
            review.task,
            json!({"project_id":"atlas","title":"Stage review",
                "instruction":"Rules that lead this work:\n- Keep the change small.\n\nDo review.\n\nRole: review.",
                "worker":{"selection":{"mode":"auto"}},"reviewer":{},"gate":{"argv":["cargo","test"]}})
        );
        assert_eq!((plan.id.as_str(), plan.max_active), ("plan", 1));
        assert_eq!(
            graph_of(&plan),
            Graph {
                rules: vec!["Keep the change small.".into()],
                stages: vec![
                    GraphStage {
                        title: "Check it first".into(),
                        instruction: "Run the checks.\nTwice.".into(),
                        ..stage("check", &[])
                    },
                    GraphStage {
                        role: TaskStepKind::Review,
                        ..stage("review", &["check"])
                    },
                ],
            }
        );
    }

    #[test]
    fn long_text_is_clipped_at_a_character_and_never_refused_for_its_length() {
        let mut long = stage("build", &[]);
        long.title = "é".repeat(MAX_TITLE_BYTES);
        long.instruction = "é".repeat(MAX_INSTRUCTION_BYTES);
        let graph = Graph {
            rules: vec!["é".repeat(MAX_RULE_BYTES)],
            stages: vec![long],
        };

        let plan = edited(&written(), &graph).unwrap();

        let shown = graph_of(&plan);
        assert_eq!(shown.stages[0].title.len(), MAX_TITLE_BYTES);
        assert_eq!(shown.stages[0].instruction.len(), MAX_INSTRUCTION_BYTES);
        assert_eq!(shown.rules[0].len(), MAX_RULE_BYTES);
    }

    #[test]
    fn an_invalid_graph_is_refused_with_one_reason() {
        let spec = written();
        let graph = |stages: Vec<GraphStage>| Graph {
            rules: Vec::new(),
            stages,
        };
        let mut blank = stage("build", &[]);
        blank.instruction = " \u{200b}\n".into();
        let mut elsewhere = stage("build", &[]);
        elsewhere.project_id = "studio".into();
        let mut unnamed = stage("build", &[]);
        unnamed.id = "no spaces".into();
        let many = (0..=MAX_NODES)
            .map(|n| stage(&format!("s{n}"), &[]))
            .collect();
        let cases = [
            (graph(Vec::new()), "a plan has 1 to 32 stages"),
            (graph(many), "a plan has 1 to 32 stages"),
            (
                graph(vec![stage("build", &["check"]), stage("check", &["build"])]),
                "the stages wait for each other in a ring",
            ),
            (
                graph(vec![stage("build", &["gone"])]),
                "stage build waits for gone, which is not in the plan",
            ),
            (
                graph(vec![stage("build", &["build"])]),
                "stage build names itself or one stage twice in what it waits for",
            ),
            (
                graph(vec![stage("build", &[]), stage("build", &[])]),
                "stage build is in the plan twice",
            ),
            (
                graph(vec![blank]),
                "stage 1 needs a title and an instruction",
            ),
            (
                graph(vec![elsewhere]),
                "stage build keeps its project; add a new stage for another project",
            ),
            (
                graph(vec![unnamed]),
                "a stage and its project are named with 1 to 128 letters, digits, dots, dashes or underscores",
            ),
            (
                Graph {
                    rules: vec!["Same.".into(), " Same. ".into()],
                    stages: vec![stage("build", &[])],
                },
                "a rule is written twice",
            ),
            (
                Graph {
                    rules: vec!["\u{200b}".into()],
                    stages: vec![stage("build", &[])],
                },
                "a rule cannot be blank",
            ),
            (
                Graph {
                    rules: (0..=MAX_RULES).map(|n| format!("Rule {n}")).collect(),
                    stages: vec![stage("build", &[])],
                },
                "a plan leads with at most 24 rules",
            ),
        ];

        for (graph, expected) in cases {
            assert_eq!(reason(&spec, &graph), expected);
        }
        let mut follow_up = written();
        follow_up.nodes[1].follows = Some("task-1".into());
        assert_eq!(
            reason(&follow_up, &graph_of(&follow_up)),
            "a plan that follows up running work cannot be edited"
        );
    }

    #[test]
    fn a_graph_becomes_a_playbook_with_its_rules_roles_skills_and_connectors() {
        let design = load_builtin()
            .unwrap()
            .into_iter()
            .find(|playbook| playbook.id == "design-work")
            .unwrap();
        let spec = instantiate(&design, "plan", "atlas", "Redraw the icon").unwrap();

        let saved = playbook_of(&spec, "mine".into(), "Mine".into(), "When asked.".into()).unwrap();

        assert_eq!(saved.rules, design.rules);
        assert_eq!(saved.default_tier, design.default_tier);
        for (saved, stage) in saved.stages.iter().zip(&design.stages) {
            assert_eq!(
                (&saved.id, &saved.title, saved.role, &saved.depends_on),
                (&stage.id, &stage.title, stage.role, &stage.depends_on)
            );
            assert_eq!(
                (saved.task_class, &saved.skills),
                (stage.task_class, &stage.skills)
            );
            assert_eq!(
                saved
                    .connectors
                    .iter()
                    .map(|connector| (&connector.id, connector.is_optional))
                    .collect::<Vec<_>>(),
                stage
                    .connectors
                    .iter()
                    .map(|connector| (&connector.id, connector.is_optional))
                    .collect::<Vec<_>>()
            );
        }
        let again = instantiate(&saved, "plan", "atlas", "Redraw the icon").unwrap();
        assert_eq!(graph_of(&again).rules, design.rules);
    }
}
