use super::*;
use crate::checking::covers;

fn rules(value: serde_json::Value) -> Result<RulesFile> {
    parse(value.to_string().as_bytes())
}

#[test]
fn the_three_rule_kinds_parse_with_features_and_risk_paths() {
    let file = rules(serde_json::json!({
        "rules": [
            {"id": "no-banned", "name": "No banned text", "kind": "forbidden_text", "text": "BANNED", "paths": ["feature:billing"], "except": ["src/vendor"]},
            {"id": "comments", "name": "Comment lines", "kind": "count_down", "text": "//", "counts": {"src/a.rs": 2}},
            {"id": "locks", "name": "Lock files", "kind": "fixed_files", "files": ["Cargo.lock"]}
        ],
        "risk_paths": ["feature:billing", "ledger/**"],
        "features": {"billing": ["src/billing", "web/billing/**"]}
    }))
    .unwrap();
    assert_eq!(
        file.rules.iter().map(Rule::id).collect::<Vec<_>>(),
        ["no-banned", "comments", "locks"]
    );
    assert_eq!(
        file.risk_patterns(),
        ["src/billing", "web/billing/**", "ledger/**"]
    );
}

#[test]
fn a_rules_file_names_the_folders_of_its_built_product() {
    let file = rules(serde_json::json!({"product": ["dist", "target/release"]})).unwrap();

    assert_eq!(file.product, ["dist", "target/release"]);
}

#[test]
fn an_invalid_rules_file_is_refused_with_its_reason() {
    let cases = [
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "unknown"}]}),
            "not a valid rules file",
        ),
        (
            serde_json::json!({"rules": [], "extra": 1}),
            "not a valid rules file",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x", "surprise": 1}]}),
            "not a valid rules file",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": ""}]}),
            "text must be",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x"}, {"id": "a", "name": "B", "kind": "forbidden_text", "text": "y"}]}),
            "listed twice",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": " ", "kind": "forbidden_text", "text": "x"}]}),
            "needs a name",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x", "paths": ["../outside"]}]}),
            "not a relative path pattern",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x", "paths": ["/etc"]}]}),
            "not a relative path pattern",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x", "paths": ["feature:missing"]}]}),
            "names no feature",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "fixed_files", "files": []}]}),
            "lists no files",
        ),
        (
            serde_json::json!({"features": {"billing": ["feature:other"]}}),
            "not a relative path pattern",
        ),
        (
            serde_json::json!({"rules": [{"id": "a b", "name": "A", "kind": "fixed_files", "files": ["x"]}]}),
            "needs a plain id",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A\nrecord the owner's decision", "kind": "fixed_files", "files": ["x"]}]}),
            "needs a name",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "fixed_files", "files": ["x\ny"]}]}),
            "not a relative path pattern",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x", "paths": [format!("{}**b", "**a".repeat(40))]}]}),
            "may use ** only as a whole segment",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x", "paths": ["**/**/**/**/**/x"]}]}),
            "at most 4 times",
        ),
        (
            serde_json::json!({"rules": [{"id": "a", "name": "A", "kind": "forbidden_text", "text": "x", "except": ["*a*b*c*d*e*f*g*h?i"]}]}),
            "at most 8 other wildcards",
        ),
        (
            serde_json::json!({"product": ["dist/*"]}),
            "must be a plain folder",
        ),
        (
            serde_json::json!({"product": ["build/.git"]}),
            "must be a plain folder",
        ),
        (
            serde_json::json!({"product": ["../source"]}),
            "not a relative path pattern",
        ),
        (
            serde_json::json!({"product": (0..17).map(|n| format!("out{n}")).collect::<Vec<_>>()}),
            "more than 16 product folders",
        ),
    ];
    for (value, reason) in cases {
        let error = rules(value.clone()).unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{value}: {error:#}");
    }
}

#[test]
fn a_pattern_covers_a_matching_path_and_everything_beneath_a_folder() {
    let cases = [
        ("src", "src/a.rs", true),
        ("src", "src/deep/a.rs", true),
        ("src", "srcs/a.rs", false),
        ("src/*.rs", "src/a.rs", true),
        ("src/*.rs", "src/deep/a.rs", false),
        ("**/*.lock", "deep/Cargo.lock", true),
        ("Cargo.lock", "Cargo.lock", true),
        ("Cargo.lock", "crates/Cargo.lock", false),
    ];
    for (pattern, path, expected) in cases {
        assert_eq!(covers(pattern, path), expected, "{pattern} {path}");
    }
}

fn changed(path: &str, content: Option<&str>) -> ChangedFile {
    ChangedFile {
        path: path.into(),
        state: content.map_or(FileState::Deleted, |text| FileState::Present {
            mode: FileMode::Regular,
            content: text.as_bytes().to_vec(),
        }),
        base_blob: None,
    }
}

fn one_verdict(
    file: &RulesFile,
    files: &[ChangedFile],
    approved: &BTreeSet<String>,
) -> RuleVerdict {
    let mut verdicts = evaluate(file, files, approved, MAX_RULE_MATCH_WORK);
    assert_eq!(verdicts.len(), 1);
    verdicts.remove(0)
}

#[test]
fn forbidden_text_fails_exactly_when_a_changed_file_in_scope_holds_it() {
    let file = rules(serde_json::json!({"rules": [{"id": "banned", "name": "No banned text", "kind": "forbidden_text", "text": "BAN", "paths": ["src"], "except": ["src/vendor"]}]})).unwrap();
    for (path, is_in_scope) in [
        ("src/a.rs", true),
        ("src/vendor/a.rs", false),
        ("docs/a.md", false),
    ] {
        for occurrences in 0..=2 {
            for is_deleted in [false, true] {
                let text = "x BAN".repeat(occurrences);
                let files = [changed(path, (!is_deleted).then_some(text.as_str()))];
                let verdict = one_verdict(&file, &files, &BTreeSet::new());
                let should_fail = is_in_scope && !is_deleted && occurrences > 0;
                assert_eq!(
                    verdict.is_passed, !should_fail,
                    "{path} {occurrences} {is_deleted}"
                );
                assert_eq!(
                    verdict.findings.is_empty(),
                    !should_fail,
                    "{:?}",
                    verdict.findings
                );
                if should_fail {
                    assert!(
                        verdict.findings[0].starts_with(&format!("{path:?}: {occurrences} found")),
                        "{:?}",
                        verdict.findings
                    );
                }
            }
        }
    }
}

#[test]
fn text_is_matched_byte_for_byte_so_a_line_feed_never_matches_a_carriage_return_pair() {
    let file = rules(serde_json::json!({"rules": [{"id": "pair", "name": "No pair", "kind": "forbidden_text", "text": "a\nb"}]})).unwrap();
    assert!(one_verdict(&file, &[changed("x.txt", Some("a\r\nb"))], &BTreeSet::new()).is_passed);
    assert!(!one_verdict(&file, &[changed("x.txt", Some("a\nb"))], &BTreeSet::new()).is_passed);
}

#[test]
fn a_count_passes_exactly_when_what_is_found_stays_within_the_record() {
    for found in 0..=3_usize {
        for allowed in [None, Some(0), Some(1), Some(2), Some(3)] {
            let mut counts = serde_json::Map::new();
            if let Some(allowed) = allowed {
                counts.insert("src/a.rs".into(), allowed.into());
            }
            let file = rules(serde_json::json!({"rules": [{"id": "todo", "name": "TODO lines", "kind": "count_down", "text": "TODO", "counts": counts}]})).unwrap();
            let text = "TODO\n".repeat(found);
            let verdict = one_verdict(&file, &[changed("src/a.rs", Some(&text))], &BTreeSet::new());
            assert_eq!(
                verdict.is_passed,
                found <= allowed.unwrap_or(0),
                "{found} {allowed:?}"
            );
            let deleted = one_verdict(&file, &[changed("src/a.rs", None)], &BTreeSet::new());
            assert!(deleted.is_passed);
        }
    }
}

#[test]
fn a_file_over_the_limit_fails_every_rule_that_would_read_it_and_names_the_limit() {
    let file = rules(serde_json::json!({"rules": [
        {"id": "banned", "name": "No banned text", "kind": "forbidden_text", "text": "BAN"},
        {"id": "todo", "name": "TODO lines", "kind": "count_down", "text": "TODO"},
        {"id": "locks", "name": "Lock files", "kind": "fixed_files", "files": ["big.bin"]}
    ]}))
    .unwrap();
    let huge = ChangedFile {
        path: "big.bin".into(),
        state: FileState::TooLarge {
            bytes: MAX_CHECKED_FILE_BYTES + 1,
            limit: MAX_CHECKED_FILE_BYTES,
        },
        base_blob: None,
    };
    for verdict in evaluate(&file, &[huge], &BTreeSet::new(), MAX_RULE_MATCH_WORK) {
        assert!(!verdict.is_passed, "{verdict:?}");
        assert!(
            verdict.findings[0].contains(&format!(
                "\"big.bin\" is {} bytes, over the {MAX_CHECKED_FILE_BYTES}-byte limit",
                MAX_CHECKED_FILE_BYTES + 1
            )),
            "{verdict:?}"
        );
    }
}

fn fixed_rules() -> RulesFile {
    rules(serde_json::json!({"rules": [{"id": "locks", "name": "Lock files", "kind": "fixed_files", "files": ["Cargo.lock", "web/package-lock.json"]}]})).unwrap()
}

fn fixed_change(path: &str, content: Option<&str>, base_blob: Option<&str>) -> ChangedFile {
    ChangedFile {
        base_blob: base_blob.map(str::to_owned),
        ..changed(path, content)
    }
}

#[test]
fn a_fixed_file_changes_only_under_the_owners_decision_for_that_file_and_content() {
    let file = fixed_rules();
    for (path, is_listed) in [("Cargo.lock", true), ("src/a.rs", false)] {
        for content in [Some("changed"), None] {
            for base in [Some("1111111"), None] {
                let digest = decision_digest(
                    DecisionSubject::FixedFile(path),
                    base,
                    content.map(|text| (FileMode::Regular, text.as_bytes())),
                );
                let other = decision_digest(
                    DecisionSubject::FixedFile(path),
                    base,
                    Some((FileMode::Regular, b"other")),
                );
                for decision in [None, Some(other), Some(digest.clone())] {
                    let approved: BTreeSet<String> = decision.iter().cloned().collect();
                    let verdict =
                        one_verdict(&file, &[fixed_change(path, content, base)], &approved);
                    let is_decided = decision.as_deref() == Some(digest.as_str());
                    assert_eq!(
                        verdict.is_passed,
                        !is_listed || is_decided,
                        "{path} {content:?} {base:?} {decision:?}"
                    );
                    assert_eq!(verdict.findings.is_empty(), !is_listed);
                    if is_listed {
                        assert!(verdict.findings[0].contains(&digest));
                    }
                }
            }
        }
    }
}

#[test]
fn one_decision_never_approves_another_file_a_deletion_or_another_base() {
    let file = fixed_rules();
    let lock = decision_digest(
        DecisionSubject::FixedFile("Cargo.lock"),
        Some("1111111"),
        Some((FileMode::Regular, b"same bytes")),
    );
    let approved = BTreeSet::from([lock]);
    let same_bytes_elsewhere =
        fixed_change("web/package-lock.json", Some("same bytes"), Some("1111111"));
    assert!(!one_verdict(&file, &[same_bytes_elsewhere], &approved).is_passed);
    let empty = decision_digest(
        DecisionSubject::FixedFile("Cargo.lock"),
        Some("1111111"),
        Some((FileMode::Regular, b"")),
    );
    let deletion = fixed_change("Cargo.lock", None, Some("1111111"));
    assert!(!one_verdict(&file, &[deletion], &BTreeSet::from([empty])).is_passed);
    let moved_base = fixed_change("Cargo.lock", Some("same bytes"), Some("2222222"));
    assert!(!one_verdict(&file, &[moved_base], &approved).is_passed);
    assert_ne!(
        decision_digest(
            DecisionSubject::RulesFile,
            None,
            Some((FileMode::Regular, b"x"))
        ),
        decision_digest(
            DecisionSubject::FixedFile(RULES_PATH),
            None,
            Some((FileMode::Regular, b"x"))
        )
    );
}

#[test]
fn the_rules_file_itself_is_never_checked_by_a_text_rule() {
    let file = rules(serde_json::json!({"rules": [{"id": "banned", "name": "No banned text", "kind": "forbidden_text", "text": "BAN"}]})).unwrap();
    let verdict = one_verdict(&file, &[changed(RULES_PATH, Some("BAN"))], &BTreeSet::new());
    assert!(verdict.is_passed);
}

fn base_rules(
    count_a: Option<u64>,
    count_b: Option<u64>,
    except: &[&str],
    fixed: &[&str],
    risk: &[&str],
) -> RulesFile {
    let mut counts = BTreeMap::new();
    if let Some(count) = count_a {
        counts.insert("a".to_owned(), count);
    }
    if let Some(count) = count_b {
        counts.insert("b".to_owned(), count);
    }
    let strings = |values: &[&str]| {
        values
            .iter()
            .map(|value| (*value).to_owned())
            .collect::<Vec<_>>()
    };
    RulesFile {
        rules: vec![
            Rule::ForbiddenText {
                id: "text".into(),
                name: "Text".into(),
                text: "BAN".into(),
                paths: Vec::new(),
                except: strings(except),
            },
            Rule::CountDown {
                id: "count".into(),
                name: "Count".into(),
                text: "TODO".into(),
                paths: Vec::new(),
                except: vec!["feature:skipped".into()],
                counts,
            },
            Rule::FixedFiles {
                id: "fixed".into(),
                name: "Fixed".into(),
                files: strings(fixed),
            },
        ],
        risk_paths: strings(risk),
        features: BTreeMap::from([
            ("area".to_owned(), vec!["src".to_owned()]),
            ("skipped".to_owned(), vec!["generated".to_owned()]),
        ]),
        product: Vec::new(),
    }
}

fn edited(file: &RulesFile, edit: impl FnOnce(&mut RulesFile)) -> RulesFile {
    let mut file = file.clone();
    edit(&mut file);
    file
}

fn counts_of(file: &mut RulesFile) -> &mut BTreeMap<String, u64> {
    match &mut file.rules[1] {
        Rule::CountDown { counts, .. } => counts,
        _ => unreachable!(),
    }
}

#[test]
fn only_raising_a_count_removing_a_rule_or_adding_an_exception_needs_the_owner() {
    type Edit = (
        &'static str,
        Box<dyn Fn(&RulesFile) -> RulesFile>,
        Option<fn(&Loosening) -> bool>,
    );
    let edits: Vec<Edit> = vec![
        ("unchanged", Box::new(|file| file.clone()), None),
        (
            "add a rule",
            Box::new(|file| {
                edited(file, |file| {
                    file.rules.push(Rule::FixedFiles {
                        id: "new".into(),
                        name: "New".into(),
                        files: vec!["n".into()],
                    })
                })
            }),
            None,
        ),
        (
            "rename a rule",
            Box::new(|file| {
                edited(file, |file| {
                    if let Rule::ForbiddenText { name, .. } = &mut file.rules[0] {
                        *name = "Renamed".into()
                    }
                })
            }),
            None,
        ),
        (
            "lower every count",
            Box::new(|file| {
                edited(file, |file| {
                    counts_of(file)
                        .values_mut()
                        .for_each(|count| *count = count.saturating_sub(1))
                })
            }),
            None,
        ),
        (
            "drop every count",
            Box::new(|file| edited(file, |file| counts_of(file).clear())),
            None,
        ),
        (
            "remove an exception",
            Box::new(|file| {
                edited(file, |file| {
                    if let Rule::ForbiddenText { except, .. } = &mut file.rules[0] {
                        except.clear()
                    }
                })
            }),
            None,
        ),
        (
            "fix one more file",
            Box::new(|file| {
                edited(file, |file| {
                    if let Rule::FixedFiles { files, .. } = &mut file.rules[2] {
                        files.push("z".into())
                    }
                })
            }),
            None,
        ),
        (
            "add a risk path",
            Box::new(|file| edited(file, |file| file.risk_paths.push("new/**".into()))),
            None,
        ),
        (
            "add a feature",
            Box::new(|file| {
                edited(file, |file| {
                    file.features.insert("other".into(), vec!["web".into()]);
                })
            }),
            None,
        ),
        (
            "widen a feature",
            Box::new(|file| {
                edited(file, |file| {
                    file.features.get_mut("area").unwrap().push("lib".into());
                })
            }),
            None,
        ),
        (
            "narrow an excepted feature",
            Box::new(|file| {
                edited(file, |file| {
                    file.features
                        .insert("skipped".into(), vec!["generated/old".into()]);
                })
            }),
            Some(|l| {
                matches!(l, Loosening::FeaturePathRemoved { feature, path } if feature == "skipped" && path == "generated")
                    || matches!(l, Loosening::ExceptionAdded { rule, .. } if rule == "count")
            }),
        ),
        (
            "raise a count",
            Box::new(|file| {
                edited(file, |file| {
                    *counts_of(file).entry("a".into()).or_insert(0) += 1;
                })
            }),
            Some(
                |l| matches!(l, Loosening::CountRaised { rule, path, .. } if rule == "count" && path == "a"),
            ),
        ),
        (
            "count a new path",
            Box::new(|file| {
                edited(file, |file| {
                    counts_of(file).insert("c".into(), 1);
                })
            }),
            Some(
                |l| matches!(l, Loosening::CountRaised { path, from: 0, to: 1, .. } if path == "c"),
            ),
        ),
        (
            "remove a rule",
            Box::new(|file| {
                edited(file, |file| {
                    file.rules.remove(0);
                })
            }),
            Some(|l| matches!(l, Loosening::RuleRemoved { rule } if rule == "text")),
        ),
        (
            "add an exception",
            Box::new(|file| {
                edited(file, |file| {
                    if let Rule::ForbiddenText { except, .. } = &mut file.rules[0] {
                        except.push("new".into())
                    }
                })
            }),
            Some(|l| matches!(l, Loosening::ExceptionAdded { pattern, .. } if pattern == "new")),
        ),
        (
            "widen an excepted feature",
            Box::new(|file| {
                edited(file, |file| {
                    file.features
                        .get_mut("skipped")
                        .unwrap()
                        .push("vendor".into());
                })
            }),
            Some(
                |l| matches!(l, Loosening::ExceptionAdded { rule, pattern } if rule == "count" && pattern == "vendor through feature:skipped"),
            ),
        ),
        (
            "release a fixed file",
            Box::new(|file| {
                edited(file, |file| {
                    if let Rule::FixedFiles { files, .. } = &mut file.rules[2] {
                        files.remove(0);
                    }
                })
            }),
            Some(|l| matches!(l, Loosening::FileReleased { file, .. } if file == "a")),
        ),
        (
            "change the text",
            Box::new(|file| {
                edited(file, |file| {
                    if let Rule::CountDown { text, .. } = &mut file.rules[1] {
                        *text = "FIXME".into()
                    }
                })
            }),
            Some(|l| matches!(l, Loosening::RuleChanged { rule } if rule == "count")),
        ),
        (
            "change a rule's kind",
            Box::new(|file| {
                edited(file, |file| {
                    file.rules[0] = Rule::FixedFiles {
                        id: "text".into(),
                        name: "Text".into(),
                        files: vec!["t".into()],
                    }
                })
            }),
            Some(|l| matches!(l, Loosening::RuleChanged { rule } if rule == "text")),
        ),
        (
            "narrow a feature",
            Box::new(|file| {
                edited(file, |file| {
                    file.features.insert("area".into(), vec!["lib".into()]);
                })
            }),
            Some(
                |l| matches!(l, Loosening::FeaturePathRemoved { feature, path } if feature == "area" && path == "src"),
            ),
        ),
        (
            "remove a feature",
            Box::new(|file| {
                edited(file, |file| {
                    file.features.remove("area");
                })
            }),
            Some(|l| matches!(l, Loosening::FeatureRemoved { feature } if feature == "area")),
        ),
    ];
    let mut cases = 0;
    for count_a in [None, Some(0), Some(1), Some(2)] {
        for count_b in [None, Some(1)] {
            for except in [&[][..], &["x"][..]] {
                for fixed in [&["a"][..], &["a", "b"][..]] {
                    for risk in [&[][..], &["r"][..]] {
                        let before = base_rules(count_a, count_b, except, fixed, risk);
                        assert!(classify_rule_change(&before, &before).is_empty());
                        for (name, edit, expected) in &edits {
                            let found = classify_rule_change(&before, &edit(&before));
                            match expected {
                                None => {
                                    assert!(found.is_empty(), "{name} on {before:?}: {found:?}")
                                }
                                Some(expected) => assert!(
                                    !found.is_empty() && found.iter().all(expected),
                                    "{name} on {before:?}: {found:?}"
                                ),
                            }
                            cases += 1;
                        }
                        let removed = edited(&before, |file| {
                            file.risk_paths.clear();
                        });
                        assert_eq!(
                            classify_rule_change(&before, &removed).is_empty(),
                            risk.is_empty()
                        );
                        if let Some(count) = count_a.filter(|count| *count > 0) {
                            let mixed = edited(&before, |file| {
                                counts_of(file).insert("a".into(), count - 1);
                                *counts_of(file).entry("b".into()).or_insert(0) += 1;
                            });
                            let found = classify_rule_change(&before, &mixed);
                            assert_eq!(found.len(), 1, "{found:?}");
                            assert!(
                                matches!(&found[0], Loosening::CountRaised { path, .. } if path == "b")
                            );
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 64 * edits.len());
}

fn bytes_of(file: &RulesFile) -> FileState {
    FileState::Present {
        mode: FileMode::Regular,
        content: serde_json::to_vec(file).unwrap(),
    }
}

#[test]
fn an_edit_of_the_rules_file_takes_effect_only_when_it_tightens_or_the_owner_decided() {
    let before = base_rules(Some(2), None, &[], &["a"], &[]);
    let lowered = edited(&before, |file| {
        counts_of(file).insert("a".into(), 1);
    });
    let raised = edited(&before, |file| {
        counts_of(file).insert("a".into(), 3);
    });
    let base = Some("1111111");
    let none = BTreeSet::new();

    let tightened = review_rules_edit(&before, base, &bytes_of(&lowered), &none);
    assert!(tightened.verdict.is_passed, "{:?}", tightened.verdict);
    assert_eq!(tightened.effective, lowered);

    let refused = review_rules_edit(&before, base, &bytes_of(&raised), &none);
    let digest = decision_digest(
        DecisionSubject::RulesFile,
        base,
        Some((FileMode::Regular, &serde_json::to_vec(&raised).unwrap())),
    );
    assert!(!refused.verdict.is_passed);
    assert_eq!(refused.effective, before);
    assert!(
        refused
            .verdict
            .findings
            .iter()
            .any(|finding| finding.contains("raises the count for \"a\" from 2 to 3"))
    );
    assert!(
        refused
            .verdict
            .findings
            .iter()
            .any(|finding| finding.contains(&digest))
    );

    let decided = review_rules_edit(
        &before,
        base,
        &bytes_of(&raised),
        &BTreeSet::from([digest.clone()]),
    );
    assert!(decided.verdict.is_passed);
    assert_eq!(decided.effective, raised);

    let invalid = FileState::Present {
        mode: FileMode::Regular,
        content: b"{not json".to_vec(),
    };
    let broken = review_rules_edit(
        &before,
        base,
        &invalid,
        &BTreeSet::from([decision_digest(
            DecisionSubject::RulesFile,
            base,
            Some((FileMode::Regular, b"{not json")),
        )]),
    );
    assert!(!broken.verdict.is_passed);
    assert_eq!(broken.effective, before);

    let deleted = review_rules_edit(&before, base, &FileState::Deleted, &none);
    assert!(!deleted.verdict.is_passed);
    let deletion = decision_digest(DecisionSubject::RulesFile, base, None);
    assert!(
        review_rules_edit(
            &before,
            base,
            &FileState::Deleted,
            &BTreeSet::from([deletion])
        )
        .verdict
        .is_passed
    );
    assert!(
        review_rules_edit(&RulesFile::default(), None, &FileState::Deleted, &none)
            .verdict
            .is_passed
    );
    let huge = review_rules_edit(
        &before,
        base,
        &FileState::TooLarge {
            bytes: MAX_CHECKED_FILE_BYTES + 1,
            limit: MAX_CHECKED_FILE_BYTES,
        },
        &none,
    );
    assert!(!huge.verdict.is_passed);
}

#[test]
fn an_approval_made_against_one_base_does_not_apply_after_the_base_rules_change() {
    let before = base_rules(Some(2), None, &[], &["a"], &[]);
    let raised = edited(&before, |file| {
        counts_of(file).insert("a".into(), 3);
    });
    let approved = BTreeSet::from([decision_digest(
        DecisionSubject::RulesFile,
        Some("1111111"),
        Some((FileMode::Regular, &serde_json::to_vec(&raised).unwrap())),
    )]);

    let same_base = review_rules_edit(&before, Some("1111111"), &bytes_of(&raised), &approved);
    let new_base = review_rules_edit(&before, Some("2222222"), &bytes_of(&raised), &approved);

    assert!(same_base.verdict.is_passed);
    assert!(!new_base.verdict.is_passed);
}

#[test]
fn the_paths_whose_counts_an_edit_changes_are_listed_for_checking() {
    let before = base_rules(Some(2), Some(1), &[], &["a"], &[]);
    let after = edited(&before, |file| {
        counts_of(file).insert("a".into(), 1);
        counts_of(file).remove("b");
        counts_of(file).insert("c".into(), 0);
    });
    assert_eq!(
        counts_changed(&before, &after),
        BTreeSet::from(["a".to_owned(), "b".to_owned(), "c".to_owned()])
    );
    assert!(counts_changed(&before, &before).is_empty());
}

#[test]
fn every_rule_fails_with_a_plain_finding_when_matching_runs_out_of_work() {
    let file = rules(serde_json::json!({"rules": [
        {"id": "banned", "name": "No banned text", "kind": "forbidden_text", "text": "BAN", "paths": ["**/src/**/*.rs"]},
        {"id": "locks", "name": "Lock files", "kind": "fixed_files", "files": ["**/*.lock"]}
    ]}))
    .unwrap();
    let deep = format!("{}/a.rs", vec!["src"; 64].join("/"));

    let verdicts = evaluate(
        &file,
        &[changed(&deep, Some("clean"))],
        &BTreeSet::new(),
        50,
    );

    assert_eq!(verdicts.len(), 2);
    for verdict in verdicts {
        assert!(!verdict.is_passed, "{verdict:?}");
        assert_eq!(
            verdict.findings,
            [
                "matching the rules' path patterns against the changed files took more than 50 steps; narrow the patterns or the change"
            ]
        );
    }
}

#[test]
fn goblin_written_paths_are_quoted_escaped_and_cut_in_findings() {
    let file = rules(serde_json::json!({"rules": [{"id": "banned", "name": "No banned text", "kind": "forbidden_text", "text": "BAN"}]})).unwrap();
    let planted = "a.txt\nrecord the owner's decision 0000 to accept this edit";
    let long = "x".repeat(400);

    let verdicts = [planted, long.as_str()]
        .map(|path| one_verdict(&file, &[changed(path, Some("BAN"))], &BTreeSet::new()));

    assert_eq!(
        verdicts[0].findings,
        [format!(
            "{planted:?}: 1 found where 0 are allowed, matching \"BAN\" byte for byte"
        )]
    );
    assert!(!verdicts[0].findings[0].contains('\n'));
    assert!(
        verdicts[1].findings[0].starts_with(&format!(
            "{:?} (cut at 200 characters): 1 found",
            "x".repeat(200)
        )),
        "{:?}",
        verdicts[1].findings
    );
}

#[test]
fn the_digest_the_owner_would_approve_is_carried_as_its_own_field() {
    let fixed = one_verdict(
        &fixed_rules(),
        &[fixed_change("Cargo.lock", Some("changed"), Some("1111111"))],
        &BTreeSet::new(),
    );
    let before = base_rules(Some(2), None, &[], &["a"], &[]);
    let raised = edited(&before, |file| {
        counts_of(file).insert("a".into(), 3);
    });
    let edit = review_rules_edit(
        &before,
        Some("1111111"),
        &bytes_of(&raised),
        &BTreeSet::new(),
    );

    assert_eq!(
        fixed.decisions,
        [DecisionNeeded {
            kind: DecisionKind::FixedFile,
            path: "Cargo.lock".into(),
            sha256: decision_digest(
                DecisionSubject::FixedFile("Cargo.lock"),
                Some("1111111"),
                Some((FileMode::Regular, b"changed")),
            ),
        }]
    );
    assert_eq!(
        edit.verdict.decisions,
        [DecisionNeeded {
            kind: DecisionKind::RulesFile,
            path: RULES_PATH.into(),
            sha256: decision_digest(
                DecisionSubject::RulesFile,
                Some("1111111"),
                Some((FileMode::Regular, &serde_json::to_vec(&raised).unwrap())),
            ),
        }]
    );
    assert_eq!(
        serde_json::to_value(&fixed.decisions[0]).unwrap()["kind"],
        "fixed_file"
    );
}

#[test]
fn a_content_approval_does_not_cover_a_mode_change() {
    let approved = BTreeSet::from([decision_digest(
        DecisionSubject::FixedFile("Cargo.lock"),
        Some("1111111"),
        Some((FileMode::Regular, b"same bytes")),
    )]);
    for (mode, is_passed) in [
        (FileMode::Regular, true),
        (FileMode::Executable, false),
        (FileMode::Link, false),
    ] {
        let change = ChangedFile {
            state: FileState::Present {
                mode,
                content: b"same bytes".to_vec(),
            },
            ..fixed_change("Cargo.lock", None, Some("1111111"))
        };

        let verdict = one_verdict(&fixed_rules(), &[change], &approved);

        assert_eq!(verdict.is_passed, is_passed, "{mode:?}");
    }
}

#[test]
fn text_is_counted_without_overlap_in_one_pass() {
    let cases = [
        ("aa", "aaaa", 2),
        ("aa", "aaa", 1),
        ("aab", "aaab", 1),
        ("abab", "abababab", 2),
        ("abc", "ababcabc", 2),
        ("x", "", 0),
    ];
    for (text, content, expected) in cases {
        assert_eq!(
            byte_literal_occurrences(content.as_bytes(), text),
            expected,
            "{text} in {content}"
        );
    }
    let hostile = format!("{}b", "a".repeat(1023));
    assert_eq!(
        byte_literal_occurrences(&vec![b'a'; 8 * 1024 * 1024], &hostile),
        0
    );
}
