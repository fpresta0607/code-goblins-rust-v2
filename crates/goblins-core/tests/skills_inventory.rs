use std::collections::BTreeSet;

use goblins_core::{
    delivery_policy::{DispatchPolicy, available_skills, freeze_skills, validate_skills},
    read_ceo_procedure,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ACCEPTANCE: &str = include_str!("../../../docs/production-acceptance.md");
const INVENTORY: &str = include_str!("../catalog/v1-skills.json");

fn project_policy() -> DispatchPolicy {
    let mut policy: DispatchPolicy =
        serde_json::from_str(include_str!("../../../examples/dispatch-policy.json")).unwrap();
    let pack: Value =
        serde_json::from_str(include_str!("../../../examples/v2-skill-pack.json")).unwrap();
    for skill in pack["skills"].as_array().unwrap() {
        let definition = json!({
            "body": skill["body"], "stages": skill["stages"], "projects": ["workshop"]
        });
        assert!(
            policy
                .skills
                .insert(
                    skill["name"].as_str().unwrap().into(),
                    serde_json::from_value(definition).unwrap()
                )
                .is_none()
        );
    }
    policy
}

#[test]
fn every_owned_procedure_has_one_reviewed_source_and_one_discovery_entry() {
    let inventory: Value = serde_json::from_str(INVENTORY).unwrap();
    let required = ACCEPTANCE
        .split_once("18 repository-owned skills: ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap()
        .strip_suffix('.')
        .unwrap()
        .split(", ")
        .collect::<BTreeSet<_>>();
    assert_eq!(required.len(), 18);
    let index = read_ceo_procedure(None).unwrap();
    assert_eq!(index["source"], inventory["upstream"]);
    assert!(ACCEPTANCE.contains(inventory["load_map"].as_str().unwrap()));
    assert_eq!(index["authority"], "guidance_only");
    assert!(index.get("guidance").is_none());
    let policy = project_policy();
    let available = available_skills(Some(&policy), "workshop");
    let mut names = BTreeSet::new();
    let mut entries = BTreeSet::new();
    for row in inventory["procedures"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        let entry = row["entry"].as_str().unwrap();
        assert!(names.insert(name) && entries.insert(entry));
        assert_eq!(entry.lines().count(), 1);
        let topics = index["topics"].as_array().unwrap();
        let is_ceo = name.starts_with("ceo-") || name == "lavish";
        assert_eq!(
            topics.iter().filter(|topic| **topic == entry).count(),
            usize::from(is_ceo)
        );
        let matches: Vec<_> = available.iter().filter(|s| s.name == entry).collect();
        assert_eq!(matches.len(), usize::from(!is_ceo));
        if is_ceo {
            assert_eq!(row["stages"], json!(["ceo"]));
            let procedure = read_ceo_procedure(Some(entry)).unwrap();
            assert_eq!(procedure["authority"], "guidance_only");
            assert_eq!(procedure["version"], index["version"]);
            assert_eq!(procedure["topic"], name);
            assert_eq!(
                procedure["source"],
                format!(
                    "{}/{}",
                    inventory["upstream"].as_str().unwrap(),
                    row["source"].as_str().unwrap()
                )
            );
            let guidance = procedure["guidance"].as_str().unwrap();
            assert_eq!(
                hex::encode(Sha256::digest(guidance)),
                row["sha256"],
                "{name}"
            );
            assert_eq!(procedure["sha256"], row["sha256"]);
        } else {
            assert_eq!(row["source"], format!(".agents/skills/{name}/SKILL.md"));
            let summary = serde_json::to_value(matches[0]).unwrap();
            assert_eq!(
                summary,
                json!({"name":entry, "stages":row["stages"], "sha256":row["sha256"],
                       "automatic":name == "project-check"})
            );
            assert!(read_ceo_procedure(Some(entry)).is_err());
        }
    }
    assert_eq!(names, required);
}

#[test]
fn only_requested_project_skills_survive_a_policy_reload_with_their_reviewed_hash() {
    let policy = project_policy();
    let restored: DispatchPolicy =
        serde_json::from_slice(&serde_json::to_vec(&policy).unwrap()).unwrap();
    let inventory: Value = serde_json::from_str(INVENTORY).unwrap();
    for row in inventory["procedures"].as_array().unwrap() {
        if row["stages"] == json!(["ceo"]) {
            continue;
        }
        let name = row["entry"].as_str().unwrap();
        let requested = [name.to_owned()];
        if name != "project-check" {
            assert!(freeze_skills(Some(&restored), "other", &requested).is_err());
            assert!(
                available_skills(Some(&restored), "other")
                    .iter()
                    .all(|skill| skill.name != name)
            );
        }
        let mut selected = freeze_skills(Some(&restored), "workshop", &requested).unwrap();
        assert_eq!(selected.len(), if name == "project-check" { 3 } else { 4 });
        let skill = selected.iter_mut().find(|s| s.name == name).unwrap();
        assert_eq!(skill.sha256, row["sha256"]);
        assert_eq!(json!(skill.stages), row["stages"]);
        skill.body.push('!');
        assert!(validate_skills(&selected).is_err());
    }
}
