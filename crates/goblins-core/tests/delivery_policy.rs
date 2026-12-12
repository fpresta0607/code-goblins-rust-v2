use goblins_core::{
    checking::CheckingTier,
    delivery_policy::{
        Assessment, DispatchPolicy, TaskClass, adversary_exclusions, available_skills, classify,
        freeze_skills, validate_skills,
    },
    integrations::{HarnessProtocol, HarnessVendor, Offered, RouteCandidate},
    tasks::TaskStepKind,
};
use serde_json::json;
use std::collections::BTreeMap;

fn policy() -> DispatchPolicy {
    serde_json::from_value(json!({
        "default_lane":"build", "escalation_lane":"deep", "review_lane":"verify", "mechanical_lane":"small",
        "lanes":{
            "build":{"profile_id":"codex","model":"lead","effort":"high"},
            "deep":{"profile_id":"codex","model":"deep","effort":"xhigh"},
            "small":{"profile_id":"codex","model":"small","effort":"medium"},
            "alternate":{"profile_id":"claude","model":"strong"},
            "verify":{"profile_id":"codex","model":"review"}
        },
        "fallbacks":{"build":["alternate"],"deep":["alternate"],"verify":["alternate"]},
        "roles":{"build":{"implement":["small"],"review":["verify","alternate"]}},
        "quota":[{"profile_id":"codex","model":"build","window":"weekly","remaining_percent":1,"observed_at_ms":1000},
                 {"profile_id":"codex","model":"lead","window":"weekly","remaining_percent":5,"observed_at_ms":1000}],
        "skills":{"project-test":{"stages":["implement","repair"],"projects":["atlas"],"body":"Run the relevant regression checks."}}
    })).unwrap()
}
fn candidate(id: &str, vendor: HarnessVendor, eligible: bool) -> RouteCandidate {
    RouteCandidate {
        profile_id: id.into(),
        label: id.into(),
        vendor,
        protocol: HarnessProtocol::JsonLines,
        eligible,
        rank: 0,
        executable: None,
        declared_capabilities: Default::default(),
        effective_capabilities: Default::default(),
        reasons: Vec::new(),
        offered: Offered::default(),
    }
}

fn offering(id: &str, models: &[&str], efforts: &[&str]) -> RouteCandidate {
    let selected = models.first().copied().unwrap_or_default();
    offering_for(id, models, selected, efforts)
}

fn offering_for(id: &str, models: &[&str], selected: &str, efforts: &[&str]) -> RouteCandidate {
    let owned = |values: &[&str]| Some(values.iter().map(|value| (*value).to_owned()).collect());
    RouteCandidate {
        protocol: HarnessProtocol::Acp,
        offered: Offered {
            models: owned(models),
            efforts: owned(efforts),
            effort_model: Some(selected.to_owned()),
        },
        ..candidate(id, HarnessVendor::Codex, true)
    }
}

#[test]
fn classifies_ask_without_generated_boilerplate() {
    assert_eq!(
        classify(
            "Rename a button to Save\n## Constraints\nDo not touch billing\n## Verification\nSecurity scan"
        ),
        TaskClass::Mechanical
    );
    assert_eq!(classify("Implement authentication"), TaskClass::Security);
    assert_eq!(classify("Fix broken display"), TaskClass::Debug);
    assert_eq!(
        classify("Add a dashboard using `docs/architecture.md`"),
        TaskClass::Build
    );
    assert_eq!(
        goblins_core::delivery_policy::task_ask(
            "Add a dashboard\n```rust\nprivate_code();\n```\n## Authentication\nprivate login"
        ),
        "Add a dashboard"
    );
}
#[test]
fn a_class_named_lane_wins_and_escalation_wins_over_it() {
    let mut p = policy();
    let review = p.lanes["verify"].clone();
    let security = p.lanes["alternate"].clone();
    p.lanes.insert("review".into(), review);
    p.lanes.insert("security".into(), security);
    p.validate().unwrap();
    let deep_review = Assessment {
        is_deep_work: true,
        ..Assessment::of(TaskClass::Review)
    };
    let narrow_fix = Assessment {
        is_narrow: true,
        ..Assessment::of(TaskClass::Debug)
    };

    let wanted = [
        p.wanted(Assessment::of(TaskClass::Review)),
        p.wanted(Assessment::of(TaskClass::Security)),
        p.wanted(deep_review),
        p.wanted(Assessment::of(TaskClass::Debug)),
        p.wanted(Assessment::of(TaskClass::Mechanical)),
        p.wanted(narrow_fix),
        p.wanted(Assessment {
            is_narrow: true,
            ..Assessment::of(TaskClass::Build)
        }),
    ];

    assert_eq!(
        wanted,
        ["review", "deep", "deep", "build", "small", "small", "build"]
    );
    assert_eq!(
        p.lead_order(Assessment::of(TaskClass::Security)),
        ["deep", "alternate"]
    );
    assert_eq!(
        p.lead_order(Assessment::of(TaskClass::Review)),
        ["review", "build", "deep"]
    );
}

#[test]
fn routes_on_fresh_model_specific_allowance_and_fails_closed() {
    let p = policy();
    p.validate().unwrap();
    let c = [
        candidate("codex", HarnessVendor::Codex, true),
        candidate("claude", HarnessVendor::ClaudeCode, true),
    ];
    let choice = p
        .choose(
            &p.lead_order(Assessment::of(TaskClass::Build)),
            &c,
            2000,
            &[],
        )
        .unwrap();
    assert_eq!(choice.selected, "alternate");
    assert!(choice.notes.iter().any(|n| n.contains("reserve")));
    let stale = p
        .choose(
            &p.lead_order(Assessment::of(TaskClass::Build)),
            &c,
            400_000,
            &[],
        )
        .unwrap();
    assert_eq!(stale.selected, "build");
    assert!(stale.notes.iter().any(|n| n.contains("unknown or stale")));
    let unavailable = [
        candidate("codex", HarnessVendor::Codex, false),
        candidate("claude", HarnessVendor::ClaudeCode, false),
    ];
    assert!(
        p.choose(
            &p.lead_order(Assessment::of(TaskClass::Architecture)),
            &unavailable,
            2000,
            &[]
        )
        .is_err()
    );
    assert_eq!(
        p.lead_order(Assessment::of(TaskClass::Architecture)),
        vec!["deep".to_owned(), "alternate".to_owned()]
    );
}
#[test]
fn a_lane_whose_model_or_effort_the_agent_did_not_offer_is_passed_over_before_dispatch() {
    let p = policy();
    let order = p.lead_order(Assessment::of(TaskClass::Build));
    let claude = candidate("claude", HarnessVendor::ClaudeCode, true);
    let choose = |codex: RouteCandidate| p.choose(&order, &[codex, claude.clone()], 400_000, &[]);

    let other_models = choose(offering("codex", &["deep", "small"], &["high"])).unwrap();
    let other_efforts = choose(offering("codex", &["lead"], &["medium"])).unwrap();
    let offered = choose(offering("codex", &["lead"], &["high"])).unwrap();
    let nothing_offered = p.choose(&order, &[offering("codex", &[], &[])], 400_000, &[]);

    assert_eq!(order, ["build", "alternate", "deep"]);
    assert_eq!(other_models.selected, "alternate");
    assert!(
        other_models
            .notes
            .iter()
            .any(|note| note == "build/codex: the agent did not offer the model lead"),
        "{:?}",
        other_models.notes
    );
    assert_eq!(other_efforts.selected, "alternate");
    assert!(
        other_efforts
            .notes
            .iter()
            .any(|note| note == "build/codex: the agent did not offer the effort high"),
        "{:?}",
        other_efforts.notes
    );
    assert_eq!(
        (offered.selected.as_str(), offered.model.as_str()),
        ("build", "lead")
    );
    let refused = nothing_offered.unwrap_err().to_string();
    assert!(
        refused.contains("did not offer the model deep"),
        "{refused}"
    );
}
#[test]
fn efforts_read_under_another_model_do_not_refuse_a_lane() {
    let p = policy();
    let order = p.lead_order(Assessment::of(TaskClass::Security));
    let claude = candidate("claude", HarnessVendor::ClaudeCode, true);
    let choose = |codex: RouteCandidate| p.choose(&order, &[codex, claude.clone()], 400_000, &[]);

    let read_under_lead =
        choose(offering_for("codex", &["lead", "deep"], "lead", &["high"])).unwrap();
    let read_under_deep =
        choose(offering_for("codex", &["lead", "deep"], "deep", &["high"])).unwrap();
    let mut unknown_model = offering("codex", &["lead", "deep"], &["high"]);
    unknown_model.offered.effort_model = None;
    let read_under_none = choose(unknown_model).unwrap();

    assert_eq!(order, ["deep", "alternate"]);
    assert_eq!(
        (
            read_under_lead.selected.as_str(),
            read_under_lead.model.as_str()
        ),
        ("deep", "deep")
    );
    assert_eq!(read_under_none.selected, "deep");
    assert_eq!(read_under_deep.selected, "alternate");
    assert!(
        read_under_deep
            .notes
            .iter()
            .any(|note| note == "deep/codex: the agent did not offer the effort xhigh"),
        "{:?}",
        read_under_deep.notes
    );
}
#[test]
fn the_adversary_comes_from_the_escalation_lane_and_its_fallbacks() {
    let p = policy();
    let both = [
        candidate("codex", HarnessVendor::Codex, true),
        candidate("claude", HarnessVendor::ClaudeCode, true),
    ];
    let only_claude = [
        candidate("codex", HarnessVendor::Codex, false),
        candidate("claude", HarnessVendor::ClaudeCode, true),
    ];

    let strongest = p.choose(&p.adversary_order(), &both, 400_000, &[]).unwrap();
    let fallback = p
        .choose(&p.adversary_order(), &only_claude, 400_000, &[])
        .unwrap();

    assert_eq!(p.adversary_order(), ["deep", "alternate"]);
    assert_eq!(strongest.selected, "deep");
    assert_eq!(fallback.selected, "alternate");
}
#[test]
fn the_adversary_is_never_the_implementers_model() {
    let p = policy();
    let both = [
        candidate("codex", HarnessVendor::Codex, true),
        candidate("claude", HarnessVendor::ClaudeCode, true),
    ];
    let deep_work = Assessment::of(TaskClass::Architecture);
    let lead = p
        .choose(&p.lead_order(deep_work), &both, 400_000, &[])
        .unwrap();

    let adversary = p
        .choose(
            &p.adversary_order(),
            &both,
            400_000,
            std::slice::from_ref(&lead),
        )
        .unwrap();

    assert_eq!(deep_work.class.minimum_tier(), CheckingTier::Deep);
    assert_eq!(lead.selected, "deep");
    assert_eq!(adversary.selected, "alternate");
}
#[test]
fn the_adversary_is_neither_an_author_nor_the_reviewers_model() {
    let mut p = policy();
    p.review_lane = "deep".into();
    p.roles.get_mut("build").unwrap().review.clear();
    p.validate().unwrap();
    let both = [
        candidate("codex", HarnessVendor::Codex, true),
        candidate("claude", HarnessVendor::ClaudeCode, true),
    ];
    let lead = p
        .choose(
            &p.lead_order(Assessment::of(TaskClass::Build)),
            &both,
            400_000,
            &[],
        )
        .unwrap();
    let mut routing = BTreeMap::from([("plan".to_owned(), lead.clone())]);
    for (stage, kind) in [
        ("implement", TaskStepKind::Implement),
        ("repair", TaskStepKind::Repair),
    ] {
        let choice = p
            .choose(&p.role_order(&lead, kind), &both, 400_000, &[])
            .unwrap();
        routing.insert(stage.into(), choice);
    }
    let writers = adversary_exclusions(&routing);
    let reviewer = p
        .choose(
            &p.role_order(&lead, TaskStepKind::Review),
            &both,
            400_000,
            &writers,
        )
        .unwrap();
    routing.insert("review".into(), reviewer.clone());
    routing.insert("adversarial_test".into(), reviewer.clone());

    let beside_the_reviewer = p
        .choose(&p.adversary_order(), &both, 400_000, &writers)
        .unwrap();
    let adversary = p
        .choose(
            &p.adversary_order(),
            &both,
            400_000,
            &adversary_exclusions(&routing),
        )
        .unwrap();

    assert_eq!(adversary_exclusions(&routing).len(), 4);
    assert_eq!(
        [&routing["implement"].selected, &routing["repair"].selected],
        ["small", "build"]
    );
    assert_eq!(reviewer.selected, "deep");
    assert_eq!(beside_the_reviewer.selected, "deep");
    assert_eq!(adversary.selected, "alternate");
}
#[test]
fn independent_review_excludes_a_writing_model() {
    let p = policy();
    let c = [
        candidate("codex", HarnessVendor::Codex, true),
        candidate("claude", HarnessVendor::ClaudeCode, true),
    ];
    let lead = p
        .choose(
            &p.lead_order(Assessment::of(TaskClass::Build)),
            &c,
            400_000,
            &[],
        )
        .unwrap();
    let writer = p
        .choose(
            &p.role_order(&lead, TaskStepKind::Implement),
            &c,
            400_000,
            &[],
        )
        .unwrap();
    assert_eq!(writer.selected, "small");
    let review = p
        .choose(
            &["small".into(), "verify".into()],
            &c,
            400_000,
            &[lead, writer],
        )
        .unwrap();
    assert_eq!(review.selected, "verify");
}
#[test]
fn skills_are_scoped_frozen_and_integrity_checked() {
    let p = policy();
    let skills = freeze_skills(Some(&p), "atlas", &["project-test".into()]).unwrap();
    assert!(
        skills
            .iter()
            .any(|s| s.name == "project-test" && s.stages.contains(&TaskStepKind::Repair))
    );
    assert!(freeze_skills(Some(&p), "other", &["project-test".into()]).is_err());
    assert!(freeze_skills(None, "atlas", &["missing".into()]).is_err());
    let mut modified = skills;
    modified[0].body.push('!');
    assert!(validate_skills(&modified).is_err());
}

#[test]
fn skill_inventory_is_project_scoped_and_does_not_return_bodies() {
    let p = policy();
    let atlas = available_skills(Some(&p), "atlas");
    let other = available_skills(Some(&p), "other");
    assert!(
        atlas
            .iter()
            .any(|s| s.name == "project-test" && !s.automatic)
    );
    assert!(other.iter().all(|s| s.automatic));
    let listed = atlas.iter().find(|s| s.name == "project-test").unwrap();
    let frozen = freeze_skills(Some(&p), "atlas", &["project-test".into()]).unwrap();
    assert_eq!(
        listed.sha256,
        frozen
            .iter()
            .find(|s| s.name == "project-test")
            .unwrap()
            .sha256
    );
    let json = serde_json::to_string(&atlas).unwrap();
    assert!(!json.contains("regression checks"));
    assert!(!json.contains("body"));
}

#[test]
fn same_model_rotates_across_explicit_account_pool_before_other_models() {
    let mut p = policy();
    p.lanes.get_mut("build").unwrap().alternate_profiles =
        vec!["codex-secondary".into(), "wrong-vendor".into()];
    p.validate().unwrap();
    let c = [
        candidate("codex", HarnessVendor::Codex, true),
        candidate("codex-secondary", HarnessVendor::Codex, true),
        candidate("wrong-vendor", HarnessVendor::ClaudeCode, true),
        candidate("claude", HarnessVendor::ClaudeCode, true),
    ];
    let choice = p
        .choose(
            &p.lead_order(Assessment::of(TaskClass::Build)),
            &c,
            2000,
            &[],
        )
        .unwrap();
    assert_eq!(choice.selected, "build");
    assert_eq!(choice.profile_id, "codex-secondary");
    assert_eq!(choice.model, "lead");
    assert!(
        choice
            .notes
            .iter()
            .any(|n| n.contains("build/codex") && n.contains("reserve"))
    );
    p.require_fresh_quota = true;
    assert!(
        p.choose(
            &p.lead_order(Assessment::of(TaskClass::Build)),
            &c,
            2000,
            &[]
        )
        .is_err()
    );
    let mut allowance = p.quota[1].clone();
    allowance.profile_id = "codex-secondary".into();
    allowance.remaining_percent = 80;
    p.quota.push(allowance);
    assert_eq!(
        p.choose(
            &p.lead_order(Assessment::of(TaskClass::Build)),
            &c,
            2000,
            &[]
        )
        .unwrap()
        .profile_id,
        "codex-secondary"
    );
}

#[test]
fn allowance_status_reports_reserve_unknown_and_stale_without_inventing_capacity() {
    let p = policy();
    let fresh = p.quota_status(2000);
    let lead = fresh
        .iter()
        .find(|q| q.profile_id == "codex" && q.model == "lead")
        .unwrap();
    assert_eq!(lead.minimum_fresh_percent, Some(5));
    assert_eq!(lead.state, "at_reserve");
    let verify = fresh.iter().find(|q| q.model == "review").unwrap();
    assert_eq!(verify.state, "unknown");
    assert!(verify.minimum_fresh_percent.is_none());
    let stale = p.quota_status(400_000);
    let lead = stale.iter().find(|q| q.model == "lead").unwrap();
    assert_eq!(lead.state, "stale_or_reset");
    assert!(lead.minimum_fresh_percent.is_none());
}

#[test]
fn critique_skips_every_account_with_an_author_model_and_names_a_missing_alternative() {
    let mut policy = policy();
    policy.lanes.get_mut("verify").unwrap().model = "WRITER".into();
    policy.lanes.get_mut("small").unwrap().model = "repairer".into();
    let authors = ["writer".to_owned(), "repairer".to_owned()]
        .into_iter()
        .collect();
    let mut order = vec!["verify".into(), "small".into(), "alternate".into()];

    policy.exclude_build_models(&mut order, &authors).unwrap();

    assert_eq!(order, ["alternate"]);
    policy.lanes.get_mut("alternate").unwrap().model = "Writer".into();
    let error = policy
        .exclude_build_models(&mut order, &authors)
        .unwrap_err();
    assert!(error.to_string().contains("independent critique"));
}
