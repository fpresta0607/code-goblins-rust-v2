use crate::{
    decision_model::{DecisionService, ImportedDecide, ModelCatalog, Protocol},
    delivery_policy::DispatchPolicy,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::OnceLock,
};

const HARNESSES: &str = include_str!("../catalog/v1-harnesses.json");
const CARRIED: [&str; 8] = [
    "default_lane",
    "escalate_to",
    "review_lane",
    "lanes",
    "fallbacks",
    "roles",
    "start_floor_percent",
    "decide",
];
const CARRIED_IN_LANE: [&str; 3] = ["harness", "model", "effort"];
const CARRIED_IN_ROLE: [&str; 4] = ["implement", "fix", "review", "verify"];
const CARRIED_IN_DECIDE: [&str; 5] = ["model", "api", "floor", "uses", "projects"];
const V1_FLOOR: f64 = 0.6;

pub fn harnesses() -> &'static BTreeMap<String, String> {
    static HARNESS_MAP: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    HARNESS_MAP.get_or_init(|| {
        serde_json::from_str(HARNESSES).expect("the embedded V1 harness map parses")
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct V1Routing {
    pub policy: Value,
    pub decide: Option<ImportedDecide>,
    pub not_carried: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    pub is_dry_run: bool,
    pub routing_written: bool,
    pub decision_model_changed: bool,
    pub turns_model_on: bool,
    pub lanes: usize,
    pub decision_model_model: Option<String>,
    pub decision_model_price: Option<String>,
    pub is_over_ceiling: bool,
    pub is_model_bounded: bool,
    pub grants: Vec<String>,
    pub not_carried: Vec<String>,
}

fn lane_names(value: &Value, lanes: &Map<String, Value>, what: &str) -> Result<Vec<String>> {
    let names = value
        .as_array()
        .with_context(|| format!("{what} is a list of lanes"))?;
    let mut kept = Vec::new();
    for name in names {
        let name = name
            .as_str()
            .with_context(|| format!("{what} names lanes"))?;
        ensure!(
            lanes.contains_key(name),
            "{what} names the unknown lane {name}"
        );
        if !kept.iter().any(|kept: &String| kept == name) {
            kept.push(name.to_owned());
        }
    }
    Ok(kept)
}

fn others(object: &Map<String, Value>, carried: &[&str], prefix: &str) -> Vec<String> {
    object
        .keys()
        .filter(|key| !carried.contains(&key.as_str()))
        .map(|key| format!("{prefix}{key}"))
        .collect()
}

fn convert_decide(
    decide: &Map<String, Value>,
    catalog: &ModelCatalog,
    registered: &BTreeSet<String>,
    not_carried: &mut Vec<String>,
) -> Option<ImportedDecide> {
    not_carried.extend(others(decide, &CARRIED_IN_DECIDE, "decide."));
    let model_id = decide
        .get("model")?
        .as_str()
        .filter(|model| !model.is_empty())?;
    let Some((provider, model)) = catalog
        .callable()
        .find_map(|provider| provider.model(model_id).map(|model| (provider, model)))
    else {
        not_carried.push(format!(
            "decide.model ({model_id} is not in the price catalog)"
        ));
        return None;
    };
    let protocol = match decide.get("api").and_then(Value::as_str) {
        None | Some("chat") => Some(Protocol::ChatSchema),
        Some("system-one" | "system_one") => Some(Protocol::SystemOne),
        Some(_) => None,
    };
    if protocol != Some(model.protocol) {
        not_carried.push(format!(
            "decide.api ({model_id} is asked through {})",
            model.protocol.name()
        ));
    }
    let floor = decide
        .get("floor")
        .and_then(Value::as_f64)
        .filter(|floor| *floor > 0.0)
        .unwrap_or(V1_FLOOR)
        .clamp(0.6, 1.0);
    let uses = decide.get("uses").and_then(Value::as_object);
    if let Some(uses) = uses {
        not_carried.extend(others(uses, &["kind"], "decide.uses."));
    }
    let mut project_ids = Vec::new();
    match decide.get("projects").and_then(Value::as_array) {
        Some(projects) if !projects.is_empty() => {
            for project in projects.iter().filter_map(Value::as_str) {
                if registered.contains(project) {
                    project_ids.push(project.to_owned());
                } else {
                    not_carried.push(format!(
                        "decide.projects.{project} (no registered project has this ID)"
                    ));
                }
            }
        }
        _ => not_carried
            .push("decide.projects (V1 sent every project; grant projects in Settings)".into()),
    }
    Some(ImportedDecide {
        provider_id: provider.id.clone(),
        model_id: model.id.clone(),
        protocol: model.protocol,
        confidence_floor: floor,
        use_kind: uses
            .and_then(|uses| uses.get("kind"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        project_ids,
    })
}

pub fn convert(
    v1: &Value,
    harnesses: &BTreeMap<String, String>,
    catalog: &ModelCatalog,
    registered: &BTreeSet<String>,
) -> Result<V1Routing> {
    let source = v1
        .as_object()
        .context("a V1 routing table is a JSON object")?;
    let mut not_carried = others(source, &CARRIED, "");
    let old_lanes = source
        .get("lanes")
        .and_then(Value::as_object)
        .context("the V1 routing table has no lanes")?;
    ensure!(
        !old_lanes.is_empty() && old_lanes.len() <= 64,
        "a V1 routing table has 1 to 64 lanes"
    );
    let mut lanes = Map::new();
    for (name, lane) in old_lanes {
        let lane = lane
            .as_object()
            .with_context(|| format!("lane {name} is an object"))?;
        not_carried.extend(others(lane, &CARRIED_IN_LANE, &format!("lanes.{name}.")));
        let harness = lane
            .get("harness")
            .and_then(Value::as_str)
            .with_context(|| format!("lane {name} names no harness"))?;
        let profile = harnesses.get(harness).with_context(|| {
            format!("lane {name} runs on {harness}, which catalog/v1-harnesses.json does not map")
        })?;
        let model = lane
            .get("model")
            .and_then(Value::as_str)
            .filter(|model| !model.trim().is_empty() && *model != "default")
            .with_context(|| format!("lane {name} needs an explicit model"))?;
        let mut converted = json!({"profile_id": profile, "model": model});
        if let Some(effort) = lane
            .get("effort")
            .and_then(Value::as_str)
            .filter(|effort| !effort.is_empty())
        {
            converted["effort"] = json!(effort);
        }
        lanes.insert(name.clone(), converted);
    }
    let lane = |key: &str| {
        source
            .get(key)
            .and_then(Value::as_str)
            .filter(|name| lanes.contains_key(*name))
            .map(str::to_owned)
    };
    let default_lane = lane("default_lane").context("the V1 table needs a default lane")?;
    let escalation_lane = lane("escalate_to").context("the V1 table needs an escalation lane")?;
    let review_lane = lane("review_lane")
        .or_else(|| {
            ["review", "verification"]
                .into_iter()
                .find(|name| lanes.contains_key(*name))
                .map(str::to_owned)
        })
        .context("the V1 table needs a review lane")?;
    let mut fallbacks = Map::new();
    for (name, order) in source
        .get("fallbacks")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        ensure!(
            lanes.contains_key(name),
            "fallbacks name the unknown lane {name}"
        );
        fallbacks.insert(
            name.clone(),
            json!(lane_names(order, &lanes, "a fallback")?),
        );
    }
    let mut roles = Map::new();
    for (name, role) in source
        .get("roles")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        ensure!(
            lanes.contains_key(name),
            "roles name the unknown lane {name}"
        );
        let role = role
            .as_object()
            .with_context(|| format!("the role of {name} is an object"))?;
        not_carried.extend(others(role, &CARRIED_IN_ROLE, &format!("roles.{name}.")));
        let names = |key: &str| -> Result<Vec<String>> {
            match role.get(key) {
                Some(value) => lane_names(value, &lanes, key),
                None => Ok(Vec::new()),
            }
        };
        let mut review = names("review")?;
        for verify in names("verify")? {
            if !review.contains(&verify) {
                review.push(verify);
            }
        }
        roles.insert(
            name.clone(),
            json!({"implement": names("implement")?, "repair": names("fix")?, "review": review}),
        );
    }
    let floor = match source.get("start_floor_percent") {
        Some(value) => value
            .as_u64()
            .filter(|floor| *floor <= 100)
            .context("the allowance reserve is 0 to 100")?,
        None => 10,
    };
    let mut policy = json!({
        "default_lane": default_lane,
        "escalation_lane": escalation_lane,
        "review_lane": review_lane,
        "lanes": lanes,
        "fallbacks": fallbacks,
        "roles": roles,
        "start_floor_percent": floor,
        "quota_max_age_seconds": 300,
    });
    if policy["lanes"].get("mechanical").is_some() {
        policy["mechanical_lane"] = json!("mechanical");
    }
    serde_json::from_value::<DispatchPolicy>(policy.clone())?.validate()?;
    let decide = match source.get("decide") {
        Some(Value::Object(decide)) => {
            convert_decide(decide, catalog, registered, &mut not_carried)
        }
        Some(Value::Null) | None => None,
        Some(_) => bail!("the V1 decide block is an object"),
    };
    not_carried.sort();
    Ok(V1Routing {
        policy,
        decide,
        not_carried,
    })
}

pub async fn apply(
    policy_path: &Path,
    service: &DecisionService,
    routing: &V1Routing,
    is_dry_run: bool,
    is_unbounded_model_allowed: bool,
) -> Result<ImportReport> {
    if let Some(decide) = &routing.decide
        && !is_dry_run
        && !is_unbounded_model_allowed
    {
        let planned = service.import(decide, true).await?;
        ensure!(
            planned.is_bounded,
            "the V1 model {}; it is imported only with --allow-unbounded-model, and even then it runs above a price ceiling only once the owner chooses it in Settings",
            planned.price.unwrap_or_else(|| decide.model_id.clone())
        );
    }
    let existing = match std::fs::read(policy_path) {
        Ok(bytes) => Some(serde_json::from_slice::<Value>(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    ensure!(
        existing
            .as_ref()
            .is_none_or(|existing| *existing == routing.policy),
        "a different routing table is already in place; remove {} first to import this one",
        policy_path.display()
    );
    let routing_written = existing.is_none() && !is_dry_run;
    if routing_written {
        crate::controller::write_json(policy_path, &routing.policy)?;
    }
    let imported = match &routing.decide {
        Some(decide) => Some(service.import(decide, is_dry_run).await?),
        None => None,
    };
    let mut not_carried = routing.not_carried.clone();
    if imported.as_ref().is_some_and(|change| change.is_kept_off) {
        not_carried.push(
            "decide (the decision model stays off because it is off in V2 after a change there; turn it on in Settings)"
                .into(),
        );
        not_carried.sort();
    }
    Ok(ImportReport {
        is_dry_run,
        routing_written,
        decision_model_changed: imported.as_ref().is_some_and(|change| change.is_changed),
        turns_model_on: imported.as_ref().is_some_and(|change| change.turns_on),
        lanes: routing.policy["lanes"].as_object().map_or(0, Map::len),
        decision_model_model: routing
            .decide
            .as_ref()
            .map(|decide| decide.model_id.clone()),
        decision_model_price: imported.as_ref().and_then(|change| change.price.clone()),
        is_over_ceiling: imported
            .as_ref()
            .is_some_and(|change| change.is_over_ceiling),
        is_model_bounded: imported.as_ref().is_none_or(|change| change.is_bounded),
        grants: imported.map(|change| change.grants).unwrap_or_default(),
        not_carried,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        decision_model::{ChangedBy, ModelState},
        secrets::{SecretAddress, SecretStore, SecretValue, StoreChoice},
        state::StateStore,
    };
    use std::sync::Arc;

    struct Fixture {
        _dir: tempfile::TempDir,
        policy_path: std::path::PathBuf,
        secrets: Arc<SecretStore>,
        service: DecisionService,
    }

    fn harness_map() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("first".to_owned(), "first-agent".to_owned()),
            ("second".to_owned(), "second-agent".to_owned()),
        ])
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = StateStore::open(dir.path().join("state.sqlite")).unwrap();
        store
            .call(|db, _| {
                db.execute_batch(
                    "INSERT INTO projects_v1(id,name,cwd,created_at_ms) VALUES('atlas','Atlas','/work/atlas',0);",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let secrets = Arc::new(SecretStore::new(StoreChoice::File {
            directory: dir.path().join("secrets"),
        }));
        let catalog = ModelCatalog::parse(
            &json!({"p": {"id": "p", "name": "P", "api": "https://p.example.test/v1", "currency": "USD", "models": [
                {"id": "one", "name": "One", "protocol": "system_one", "tool_call": false, "structured_output": false, "open_weights": false, "dated_ms": 1},
                {"id": "cheap", "name": "Cheap", "protocol": "chat_schema", "input_price": 0.1, "output_price": 0.3, "tool_call": true, "structured_output": true, "open_weights": true, "dated_ms": 1}
            ]}})
            .to_string(),
        )
        .unwrap();
        let service = DecisionService::open_with_catalog(store, secrets.clone(), catalog)
            .await
            .unwrap();
        Fixture {
            policy_path: dir.path().join("dispatch-policy.json"),
            _dir: dir,
            secrets,
            service,
        }
    }

    fn table(decide: Option<Value>) -> Value {
        let mut table = json!({
            "rules": [{"fault": "rate-limit", "switch": {"harness": "second"}}],
            "tiers": {"first": ["build"]},
            "default_lane": "build",
            "escalate_to": "deep",
            "lanes": {
                "build": {"harness": "first", "model": "m-build", "effort": "high", "note": "ordinary"},
                "deep": {"harness": "second", "model": "m-deep", "effort": "xhigh"},
                "mechanical": {"harness": "first", "model": "m-small"},
                "verification": {"harness": "second", "model": "m-review"}
            },
            "fallbacks": {"build": ["deep"]},
            "roles": {"build": {"implement": ["mechanical"], "fix": ["build"], "verify": ["verification"], "subagents": true}},
            "last_resort": {"lane": "", "for": []}
        });
        if let Some(decide) = decide {
            table["decide"] = decide;
        }
        table
    }

    fn decide_block() -> Value {
        json!({
            "model": "one", "api": "system-one", "key_env": "P_API_KEY", "key_project": "atlas",
            "base_url": "https://p.example.test/v1", "floor": 0.7,
            "uses": {"kind": true, "answer": true}, "projects": ["atlas", "gone"]
        })
    }

    fn registered() -> BTreeSet<String> {
        BTreeSet::from(["atlas".to_owned()])
    }

    #[tokio::test]
    async fn a_v1_table_without_decide_imports_routing_on_and_the_model_off() {
        let fixture = fixture().await;
        let converted = convert(
            &table(None),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();

        let report = apply(
            &fixture.policy_path,
            &fixture.service,
            &converted,
            false,
            true,
        )
        .await
        .unwrap();
        let policy = DispatchPolicy::load(&fixture.policy_path).unwrap().unwrap();
        let settings = fixture.service.settings().await.unwrap();

        assert!(report.routing_written && !report.decision_model_changed);
        assert_eq!(report.lanes, 4);
        assert_eq!(policy.lanes["build"].profile_id, "first-agent");
        assert_eq!(policy.mechanical_lane.as_deref(), Some("mechanical"));
        assert_eq!(policy.review_lane, "verification");
        assert_eq!(policy.roles["build"].repair, ["build"]);
        assert!(!settings.enabled);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&fixture.policy_path)
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[tokio::test]
    async fn a_v1_decide_block_needs_only_a_key() {
        let fixture = fixture().await;
        let converted = convert(
            &table(Some(decide_block())),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();

        apply(
            &fixture.policy_path,
            &fixture.service,
            &converted,
            false,
            true,
        )
        .await
        .unwrap();
        let before_key = fixture.service.view().await.unwrap();
        fixture
            .secrets
            .write(
                &SecretAddress::provider("p"),
                &SecretValue::new("k".repeat(32)).unwrap(),
            )
            .await
            .unwrap();
        let with_key = fixture.service.view().await.unwrap();
        let settings = fixture.service.settings().await.unwrap();

        assert_eq!(before_key.state, ModelState::NeedsKey);
        assert_eq!(with_key.state, ModelState::On);
        assert_eq!(settings.model_id.as_deref(), Some("one"));
        assert_eq!(settings.confidence_floor, 0.7);
        assert!(settings.uses.kind && !settings.model_is_owner_choice);
        assert_eq!(settings.changed_by, ChangedBy::V1Import);
        assert_eq!(
            with_key.projects[0].granted_by.as_deref(),
            Some("v1_import")
        );
    }

    #[tokio::test]
    async fn the_dry_run_names_every_key_not_carried() {
        let fixture = fixture().await;
        let converted = convert(
            &table(Some(decide_block())),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();

        let report = apply(
            &fixture.policy_path,
            &fixture.service,
            &converted,
            true,
            true,
        )
        .await
        .unwrap();

        assert!(report.is_dry_run && !report.routing_written && report.decision_model_changed);
        assert!(!fixture.policy_path.exists());
        assert!(!fixture.service.settings().await.unwrap().enabled);
        assert_eq!(
            report.not_carried,
            [
                "decide.base_url",
                "decide.key_env",
                "decide.key_project",
                "decide.projects.gone (no registered project has this ID)",
                "decide.uses.answer",
                "lanes.build.note",
                "last_resort",
                "roles.build.subagents",
                "rules",
                "tiers",
            ]
        );
    }

    #[tokio::test]
    async fn a_second_import_writes_nothing() {
        let fixture = fixture().await;
        let converted = convert(
            &table(Some(decide_block())),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();
        apply(
            &fixture.policy_path,
            &fixture.service,
            &converted,
            false,
            true,
        )
        .await
        .unwrap();
        let revision = fixture.service.settings().await.unwrap().revision;
        let written = std::fs::metadata(&fixture.policy_path)
            .unwrap()
            .modified()
            .unwrap();

        let again = apply(
            &fixture.policy_path,
            &fixture.service,
            &converted,
            false,
            true,
        )
        .await
        .unwrap();

        assert!(!again.routing_written && !again.decision_model_changed);
        assert_eq!(fixture.service.settings().await.unwrap().revision, revision);
        assert_eq!(
            std::fs::metadata(&fixture.policy_path)
                .unwrap()
                .modified()
                .unwrap(),
            written
        );
    }

    #[test]
    fn an_unmapped_harness_or_a_lane_without_a_model_is_refused() {
        let catalog = ModelCatalog::parse("{}").unwrap();
        let mut unmapped = table(None);
        unmapped["lanes"]["build"]["harness"] = json!("elsewhere");
        let mut modelless = table(None);
        modelless["lanes"]["build"]["model"] = json!("default");

        assert!(convert(&unmapped, &harness_map(), &catalog, &registered()).is_err());
        assert!(convert(&modelless, &harness_map(), &catalog, &registered()).is_err());
    }

    #[test]
    fn the_embedded_harness_map_names_registered_agents() {
        let registry: Value =
            serde_json::from_str(include_str!("../agents/registry-seed.json")).unwrap();
        let ids: Vec<&str> = registry["agents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|agent| agent["id"].as_str().unwrap())
            .collect();

        assert!(!harnesses().is_empty());
        assert!(harnesses().values().all(|id| ids.contains(&id.as_str())));
    }

    #[tokio::test]
    async fn the_import_weighs_the_model_against_the_ceiling_and_names_the_grants() {
        let fixture = fixture().await;
        fixture
            .service
            .set_ceiling(
                Some(crate::decision_model::Ceiling {
                    per_million: 1.0,
                    currency: "USD".into(),
                }),
                1,
            )
            .await
            .unwrap();
        let unpriced = convert(
            &table(Some(decide_block())),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();
        let mut cheap_block = decide_block();
        cheap_block["model"] = json!("cheap");
        cheap_block["api"] = json!("chat");
        let cheap = convert(
            &table(Some(cheap_block)),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();

        let over = serde_json::to_value(
            apply(
                &fixture.policy_path,
                &fixture.service,
                &unpriced,
                true,
                true,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        let under = serde_json::to_value(
            apply(&fixture.policy_path, &fixture.service, &cheap, true, true)
                .await
                .unwrap(),
        )
        .unwrap();

        assert_eq!(over["is_over_ceiling"], json!(true));
        assert_eq!(
            over["decision_model_price"],
            json!("One, which has no listed price, so what it spends cannot be bounded in money")
        );
        assert_eq!(over["grants"], json!(["atlas"]));
        assert_eq!(under["is_over_ceiling"], json!(false));
        assert_eq!(
            under["decision_model_price"],
            json!("Cheap at 0.1 USD in and 0.3 USD out per million tokens")
        );
    }

    #[tokio::test]
    async fn the_import_never_turns_on_a_model_the_owner_switched_off() {
        use crate::decision_model::{SettingsChange, Uses};
        let fixture = fixture().await;
        let change = |revision: i64, enabled: bool| SettingsChange {
            revision,
            enabled,
            provider_id: Some("p".into()),
            model_id: None,
            daily_cap: 10,
            confidence_floor: 0.8,
            uses: Uses {
                kind: true,
                triage: false,
            },
            lane_may_go_down: true,
        };
        let on = fixture
            .service
            .change(change(1, true), ChangedBy::Owner)
            .await
            .unwrap();
        fixture
            .service
            .change(change(on.revision, false), ChangedBy::Owner)
            .await
            .unwrap();
        let converted = convert(
            &table(Some(decide_block())),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();

        let report = serde_json::to_value(
            apply(
                &fixture.policy_path,
                &fixture.service,
                &converted,
                false,
                true,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        let settings = fixture.service.settings().await.unwrap();

        assert!(!settings.enabled);
        assert_eq!(settings.model_id.as_deref(), Some("one"));
        assert_eq!(report["turns_model_on"], json!(false));
        assert!(
            report["not_carried"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry
                    .as_str()
                    .unwrap()
                    .starts_with("decide (the decision model stays off")),
            "{report:#}"
        );
    }

    #[tokio::test]
    async fn an_applied_unbounded_model_needs_its_allowance_and_is_never_the_owners_choice() {
        let fixture = fixture().await;
        let converted = convert(
            &table(Some(decide_block())),
            &harness_map(),
            fixture.service.catalog(),
            &registered(),
        )
        .unwrap();

        let refused = apply(
            &fixture.policy_path,
            &fixture.service,
            &converted,
            false,
            false,
        )
        .await;
        let is_written = fixture.policy_path.exists();
        let untouched = fixture.service.settings().await.unwrap();
        let allowed = apply(
            &fixture.policy_path,
            &fixture.service,
            &converted,
            false,
            true,
        )
        .await
        .unwrap();
        let settings = fixture.service.settings().await.unwrap();

        assert!(format!("{:#}", refused.unwrap_err()).contains("--allow-unbounded-model"));
        assert!(!is_written);
        assert_eq!(untouched.revision, 1);
        assert!(!allowed.is_model_bounded);
        assert_eq!(settings.model_id.as_deref(), Some("one"));
        assert!(!settings.model_is_owner_choice);
    }
}
