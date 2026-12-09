use crate::{checking::covers, projects::validate_id};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

mod decisions;
mod repository;
pub use decisions::{RuleDecision, RuleDecisions};
pub use repository::{RuleCount, rule_counts};
pub(crate) use repository::{blobs_at, changed_since, files_at, read_at, read_worktree};

pub const RULES_PATH: &str = ".goblins/rules.json";
pub const FEATURE_PREFIX: &str = "feature:";
pub const MAX_CHECKED_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const RULES_EDIT_CHECK: &str = "rules-file";
const MAX_RULES_BYTES: usize = 256 * 1024;
const MAX_RULES: usize = 64;
const MAX_FEATURES: usize = 64;
const MAX_ENTRIES: usize = 256;
const MAX_PATTERN_BYTES: usize = 512;
const MAX_NAME_BYTES: usize = 128;
const MAX_TEXT_BYTES: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesFile {
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub risk_paths: Vec<String>,
    #[serde(default)]
    pub features: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Rule {
    ForbiddenText {
        id: String,
        name: String,
        text: String,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        except: Vec<String>,
    },
    CountDown {
        id: String,
        name: String,
        text: String,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        except: Vec<String>,
        #[serde(default)]
        counts: BTreeMap<String, u64>,
    },
    FixedFiles {
        id: String,
        name: String,
        files: Vec<String>,
    },
}

struct TextScope<'a> {
    text: &'a str,
    paths: &'a [String],
    except: &'a [String],
}

impl Rule {
    pub fn id(&self) -> &str {
        match self {
            Self::ForbiddenText { id, .. }
            | Self::CountDown { id, .. }
            | Self::FixedFiles { id, .. } => id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::ForbiddenText { name, .. }
            | Self::CountDown { name, .. }
            | Self::FixedFiles { name, .. } => name,
        }
    }

    fn text_scope(&self) -> Option<TextScope<'_>> {
        match self {
            Self::ForbiddenText {
                text,
                paths,
                except,
                ..
            }
            | Self::CountDown {
                text,
                paths,
                except,
                ..
            } => Some(TextScope {
                text,
                paths,
                except,
            }),
            Self::FixedFiles { .. } => None,
        }
    }
}

pub fn parse(bytes: &[u8]) -> Result<RulesFile> {
    ensure!(
        bytes.len() <= MAX_RULES_BYTES,
        "{RULES_PATH} is larger than {MAX_RULES_BYTES} bytes"
    );
    let file: RulesFile = serde_json::from_slice(bytes)
        .with_context(|| format!("{RULES_PATH} is not a valid rules file"))?;
    file.validate()?;
    Ok(file)
}

pub(crate) fn validate_pattern(pattern: &str) -> Result<()> {
    ensure!(
        !pattern.is_empty()
            && pattern.len() <= MAX_PATTERN_BYTES
            && !pattern.contains(['\0', '\\'])
            && !pattern.starts_with(FEATURE_PREFIX)
            && pattern
                .split('/')
                .all(|segment| !matches!(segment, "" | "." | "..")),
        "{RULES_PATH}: {pattern:?} is not a relative path pattern"
    );
    Ok(())
}

pub(crate) fn validate_claim(claim: &str) -> Result<()> {
    match claim.strip_prefix(FEATURE_PREFIX) {
        Some(feature) => validate_id(feature)
            .with_context(|| format!("the claim {claim:?} needs a plain feature name")),
        None => validate_pattern(claim)
            .and_then(|()| {
                ensure!(!claim.contains(['*', '?', '[']), "wildcard");
                Ok(())
            })
            .with_context(|| {
                format!("the claim {claim:?} must be a folder or file path or feature:<name>")
            }),
    }
}

fn validate_text(text: &str) -> Result<()> {
    ensure!(
        !text.is_empty() && text.len() <= MAX_TEXT_BYTES && !text.contains('\0'),
        "{RULES_PATH}: a rule's text must be 1 to {MAX_TEXT_BYTES} bytes"
    );
    Ok(())
}

impl RulesFile {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.rules.len() <= MAX_RULES && self.features.len() <= MAX_FEATURES,
            "{RULES_PATH} lists more than {MAX_RULES} rules or {MAX_FEATURES} features"
        );
        for (feature, entries) in &self.features {
            validate_id(feature)
                .with_context(|| format!("{RULES_PATH}: feature {feature:?} needs a plain name"))?;
            ensure!(
                !entries.is_empty() && entries.len() <= MAX_ENTRIES,
                "{RULES_PATH}: feature {feature} needs 1 to {MAX_ENTRIES} paths"
            );
            entries
                .iter()
                .try_for_each(|entry| validate_pattern(entry))?;
        }
        self.validate_scope(&self.risk_paths)?;
        let mut ids = BTreeSet::new();
        for rule in &self.rules {
            validate_id(rule.id())
                .with_context(|| format!("{RULES_PATH}: rule {:?} needs a plain id", rule.id()))?;
            ensure!(
                ids.insert(rule.id()),
                "{RULES_PATH}: rule {} is listed twice",
                rule.id()
            );
            ensure!(
                !rule.name().trim().is_empty()
                    && rule.name().len() <= MAX_NAME_BYTES
                    && !rule.name().contains('\0'),
                "{RULES_PATH}: rule {} needs a name of 1 to {MAX_NAME_BYTES} bytes",
                rule.id()
            );
            if let Some(scope) = rule.text_scope() {
                validate_text(scope.text)?;
                self.validate_scope(scope.paths)?;
                self.validate_scope(scope.except)?;
            }
            match rule {
                Rule::CountDown { counts, .. } => {
                    ensure!(
                        counts.len() <= MAX_ENTRIES * 16,
                        "{RULES_PATH}: rule {} records too many counts",
                        rule.id()
                    );
                    counts.keys().try_for_each(|path| validate_pattern(path))?;
                }
                Rule::FixedFiles { files, .. } => {
                    ensure!(
                        !files.is_empty(),
                        "{RULES_PATH}: rule {} lists no files",
                        rule.id()
                    );
                    self.validate_scope(files)?;
                }
                Rule::ForbiddenText { .. } => {}
            }
        }
        Ok(())
    }

    fn validate_scope(&self, entries: &[String]) -> Result<()> {
        ensure!(
            entries.len() <= MAX_ENTRIES,
            "{RULES_PATH}: a list holds more than {MAX_ENTRIES} paths"
        );
        for entry in entries {
            match entry.strip_prefix(FEATURE_PREFIX) {
                Some(feature) => ensure!(
                    self.features.contains_key(feature),
                    "{RULES_PATH}: {entry} names no feature in features"
                ),
                None => validate_pattern(entry)?,
            }
        }
        Ok(())
    }

    pub fn expand<'a>(&'a self, entries: &'a [String]) -> Vec<&'a str> {
        entries
            .iter()
            .flat_map(|entry| {
                match entry
                    .strip_prefix(FEATURE_PREFIX)
                    .and_then(|feature| self.features.get(feature))
                {
                    Some(paths) => paths.iter().map(String::as_str).collect(),
                    None => vec![entry.as_str()],
                }
            })
            .collect()
    }

    pub fn risk_patterns(&self) -> Vec<String> {
        self.expand(&self.risk_paths)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn in_text_scope(&self, scope: &TextScope<'_>, path: &str) -> bool {
        path != RULES_PATH
            && (scope.paths.is_empty()
                || self
                    .expand(scope.paths)
                    .iter()
                    .any(|pattern| covers(pattern, path)))
            && !self
                .expand(scope.except)
                .iter()
                .any(|pattern| covers(pattern, path))
    }

    pub fn fixed_paths<'a>(&self, paths: impl IntoIterator<Item = &'a String>) -> Vec<String> {
        let fixed: Vec<&str> = self
            .rules
            .iter()
            .filter_map(|rule| match rule {
                Rule::FixedFiles { files, .. } => Some(self.expand(files)),
                _ => None,
            })
            .flatten()
            .collect();
        paths
            .into_iter()
            .filter(|path| fixed.iter().any(|pattern| covers(pattern, path)))
            .cloned()
            .collect()
    }

    fn features_in_except(&self) -> BTreeMap<&str, Vec<&str>> {
        let mut found: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for rule in &self.rules {
            for entry in rule.text_scope().map_or(&[][..], |scope| scope.except) {
                if let Some(feature) = entry.strip_prefix(FEATURE_PREFIX) {
                    found.entry(feature).or_default().push(rule.id());
                }
            }
        }
        found
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    Present(Vec<u8>),
    Deleted,
    TooLarge(u64),
}

impl FileState {
    fn content(&self) -> Option<&[u8]> {
        match self {
            Self::Present(content) => Some(content),
            Self::Deleted | Self::TooLarge(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub state: FileState,
    pub base_blob: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleVerdict {
    pub id: String,
    pub name: String,
    pub is_passed: bool,
    pub summary: String,
    pub findings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionSubject<'a> {
    RulesFile,
    FixedFile(&'a str),
}

pub fn decision_digest(
    subject: DecisionSubject<'_>,
    base_blob: Option<&str>,
    content: Option<&[u8]>,
) -> String {
    let (kind, path) = match subject {
        DecisionSubject::RulesFile => ("rules_file", RULES_PATH),
        DecisionSubject::FixedFile(path) => ("fixed_file", path),
    };
    let mut digest = Sha256::new();
    for field in [
        b"goblins-owner-decision-v1".as_slice(),
        kind.as_bytes(),
        path.as_bytes(),
        base_blob.unwrap_or("absent-at-base").as_bytes(),
        if content.is_some() {
            b"present".as_slice()
        } else {
            b"deleted".as_slice()
        },
        content.unwrap_or_default(),
    ] {
        digest.update((field.len() as u64).to_le_bytes());
        digest.update(field);
    }
    hex::encode(digest.finalize())
}

fn byte_literal_occurrences(content: &[u8], text: &str) -> u64 {
    let needle = text.as_bytes();
    let mut found = 0;
    let mut at = 0;
    while at + needle.len() <= content.len() {
        if &content[at..at + needle.len()] == needle {
            found += 1;
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

fn over_the_limit(path: &str, bytes: u64) -> String {
    format!(
        "{path} is {bytes} bytes, over the {MAX_CHECKED_FILE_BYTES}-byte limit for checked files"
    )
}

fn text_findings(
    file: &RulesFile,
    scope: &TextScope<'_>,
    changed: &[ChangedFile],
    allowed: impl Fn(&str) -> u64,
) -> Vec<String> {
    changed
        .iter()
        .filter(|change| file.in_text_scope(scope, &change.path))
        .filter_map(|change| {
            let found = match &change.state {
                FileState::TooLarge(bytes) => return Some(over_the_limit(&change.path, *bytes)),
                FileState::Deleted => 0,
                FileState::Present(content) => byte_literal_occurrences(content, scope.text),
            };
            let limit = allowed(&change.path);
            (found > limit).then(|| {
                format!(
                    "{}: {found} found where {limit} {} allowed, matching {:?} byte for byte",
                    change.path,
                    if limit == 1 { "is" } else { "are" },
                    scope.text
                )
            })
        })
        .collect()
}

fn fixed_findings(
    file: &RulesFile,
    files: &[String],
    changed: &[ChangedFile],
    approved: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let fixed = file.expand(files);
    let mut failures = Vec::new();
    let mut notes = Vec::new();
    for change in changed
        .iter()
        .filter(|change| fixed.iter().any(|pattern| covers(pattern, &change.path)))
    {
        if let FileState::TooLarge(bytes) = change.state {
            failures.push(format!(
                "{}; no decision can name content that is not read",
                over_the_limit(&change.path, bytes)
            ));
            continue;
        }
        let digest = decision_digest(
            DecisionSubject::FixedFile(&change.path),
            change.base_blob.as_deref(),
            change.state.content(),
        );
        if approved.contains(&digest) {
            notes.push(format!(
                "{} changed under the owner's decision {digest}",
                change.path
            ));
        } else {
            failures.push(format!(
                "{} changed; it needs the owner's decision {digest}",
                change.path
            ));
        }
    }
    (failures, notes)
}

pub fn evaluate(
    file: &RulesFile,
    changed: &[ChangedFile],
    approved: &BTreeSet<String>,
) -> Vec<RuleVerdict> {
    file.rules
        .iter()
        .map(|rule| {
            let (failures, notes) = match rule {
                Rule::ForbiddenText { .. } => (
                    rule.text_scope()
                        .map(|scope| text_findings(file, &scope, changed, |_| 0))
                        .unwrap_or_default(),
                    Vec::new(),
                ),
                Rule::CountDown { counts, .. } => (
                    rule.text_scope()
                        .map(|scope| {
                            text_findings(file, &scope, changed, |path| {
                                counts.get(path).copied().unwrap_or(0)
                            })
                        })
                        .unwrap_or_default(),
                    Vec::new(),
                ),
                Rule::FixedFiles { files, .. } => fixed_findings(file, files, changed, approved),
            };
            let is_passed = failures.is_empty();
            let summary = match (rule, is_passed) {
                (Rule::ForbiddenText { .. }, true) => "No changed file holds the forbidden text",
                (Rule::ForbiddenText { .. }, false) => {
                    "A changed file holds the forbidden text or is too large to check"
                }
                (Rule::CountDown { .. }, true) => {
                    "Every changed file stays within its recorded count"
                }
                (Rule::CountDown { .. }, false) => {
                    "A changed file exceeds its recorded count or is too large to check"
                }
                (Rule::FixedFiles { .. }, true) => {
                    "No fixed file changed without the owner's decision"
                }
                (Rule::FixedFiles { .. }, false) => {
                    "A fixed file changed without the owner's decision"
                }
            };
            RuleVerdict {
                id: rule.id().into(),
                name: rule.name().into(),
                is_passed,
                summary: summary.into(),
                findings: failures.into_iter().chain(notes).collect(),
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loosening {
    RuleRemoved {
        rule: String,
    },
    RuleChanged {
        rule: String,
    },
    CountRaised {
        rule: String,
        path: String,
        from: u64,
        to: u64,
    },
    ExceptionAdded {
        rule: String,
        pattern: String,
    },
    FileReleased {
        rule: String,
        file: String,
    },
    RiskPathRemoved {
        pattern: String,
    },
    FeatureRemoved {
        feature: String,
    },
    FeaturePathRemoved {
        feature: String,
        path: String,
    },
}

impl std::fmt::Display for Loosening {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RuleRemoved { rule } => write!(formatter, "rule {rule} is removed"),
            Self::RuleChanged { rule } => {
                write!(formatter, "rule {rule} changes its kind, text or paths")
            }
            Self::CountRaised {
                rule,
                path,
                from,
                to,
            } => write!(
                formatter,
                "rule {rule} raises the count for {path} from {from} to {to}"
            ),
            Self::ExceptionAdded { rule, pattern } => {
                write!(formatter, "rule {rule} adds the exception {pattern}")
            }
            Self::FileReleased { rule, file } => {
                write!(formatter, "rule {rule} no longer fixes {file}")
            }
            Self::RiskPathRemoved { pattern } => {
                write!(formatter, "the risk path {pattern} is removed")
            }
            Self::FeatureRemoved { feature } => {
                write!(formatter, "the feature {feature} is removed")
            }
            Self::FeaturePathRemoved { feature, path } => {
                write!(formatter, "the feature {feature} loses {path}")
            }
        }
    }
}

fn missing_from<'a>(kept: &'a [String], from: &'a [String]) -> impl Iterator<Item = &'a String> {
    from.iter().filter(move |entry| !kept.contains(entry))
}

pub fn classify_rule_change(before: &RulesFile, after: &RulesFile) -> Vec<Loosening> {
    let mut found = Vec::new();
    for old in &before.rules {
        let rule = old.id().to_owned();
        let Some(new) = after.rules.iter().find(|new| new.id() == old.id()) else {
            found.push(Loosening::RuleRemoved { rule });
            continue;
        };
        if std::mem::discriminant(old) != std::mem::discriminant(new) {
            found.push(Loosening::RuleChanged { rule });
            continue;
        }
        if let (Some(old_scope), Some(new_scope)) = (old.text_scope(), new.text_scope()) {
            if old_scope.text != new_scope.text || old_scope.paths != new_scope.paths {
                found.push(Loosening::RuleChanged { rule: rule.clone() });
            }
            found.extend(
                missing_from(old_scope.except, new_scope.except).map(|pattern| {
                    Loosening::ExceptionAdded {
                        rule: rule.clone(),
                        pattern: pattern.clone(),
                    }
                }),
            );
        }
        match (old, new) {
            (Rule::CountDown { counts, .. }, Rule::CountDown { counts: raised, .. }) => {
                for (path, to) in raised {
                    let from = counts.get(path).copied().unwrap_or(0);
                    if *to > from {
                        found.push(Loosening::CountRaised {
                            rule: rule.clone(),
                            path: path.clone(),
                            from,
                            to: *to,
                        });
                    }
                }
            }
            (Rule::FixedFiles { files, .. }, Rule::FixedFiles { files: kept, .. }) => {
                found.extend(
                    missing_from(kept, files).map(|file| Loosening::FileReleased {
                        rule: rule.clone(),
                        file: file.clone(),
                    }),
                );
            }
            _ => {}
        }
    }
    found.extend(
        missing_from(&after.risk_paths, &before.risk_paths).map(|pattern| {
            Loosening::RiskPathRemoved {
                pattern: pattern.clone(),
            }
        }),
    );
    let excepted = after.features_in_except();
    for (feature, old_paths) in &before.features {
        let Some(new_paths) = after.features.get(feature) else {
            found.push(Loosening::FeatureRemoved {
                feature: feature.clone(),
            });
            continue;
        };
        found.extend(missing_from(new_paths, old_paths).map(|path| {
            Loosening::FeaturePathRemoved {
                feature: feature.clone(),
                path: path.clone(),
            }
        }));
        for rule in excepted.get(feature.as_str()).into_iter().flatten() {
            found.extend(missing_from(old_paths, new_paths).map(|path| {
                Loosening::ExceptionAdded {
                    rule: (*rule).to_owned(),
                    pattern: format!("{path} through {FEATURE_PREFIX}{feature}"),
                }
            }));
        }
    }
    found
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesEdit {
    pub verdict: RuleVerdict,
    pub effective: RulesFile,
}

pub fn review_rules_edit(
    before: &RulesFile,
    base_blob: Option<&str>,
    edited: &FileState,
    approved: &BTreeSet<String>,
) -> RulesEdit {
    let verdict = |is_passed: bool, summary: String, findings: Vec<String>| RuleVerdict {
        id: RULES_EDIT_CHECK.into(),
        name: "Rules file change".into(),
        is_passed,
        summary,
        findings,
    };
    let refused = |summary: &str, finding: String| RulesEdit {
        verdict: verdict(false, summary.into(), vec![finding]),
        effective: before.clone(),
    };
    if let FileState::TooLarge(bytes) = edited {
        return refused(
            "The edited rules file is too large to check",
            over_the_limit(RULES_PATH, *bytes),
        );
    }
    let after = match edited.content().map(parse).transpose() {
        Ok(after) => after.unwrap_or_default(),
        Err(error) => return refused("The edited rules file is invalid", format!("{error:#}")),
    };
    let loosenings: Vec<String> = classify_rule_change(before, &after)
        .iter()
        .map(ToString::to_string)
        .collect();
    if loosenings.is_empty() {
        return RulesEdit {
            verdict: verdict(
                true,
                "The edit only lowers counts or adds rules".into(),
                Vec::new(),
            ),
            effective: after,
        };
    }
    let digest = decision_digest(DecisionSubject::RulesFile, base_blob, edited.content());
    if approved.contains(&digest) {
        return RulesEdit {
            verdict: verdict(
                true,
                format!("The owner's recorded decision {digest} accepts this edit"),
                loosenings,
            ),
            effective: after,
        };
    }
    let mut findings = loosenings;
    findings.push(format!(
        "only the owner raises a count, removes a rule or adds an exception: record the owner's decision {digest} to accept this edit"
    ));
    RulesEdit {
        verdict: verdict(
            false,
            "The edit loosens the rules without the owner's decision".into(),
            findings,
        ),
        effective: before.clone(),
    }
}

pub fn counts_changed(before: &RulesFile, after: &RulesFile) -> BTreeSet<String> {
    let counts = |file: &RulesFile, id: &str| -> BTreeMap<String, u64> {
        file.rules
            .iter()
            .find_map(|rule| match rule {
                Rule::CountDown {
                    id: rule, counts, ..
                } if rule == id => Some(counts.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    let mut paths = BTreeSet::new();
    for rule in &after.rules {
        if let Rule::CountDown {
            id, counts: new, ..
        } = rule
        {
            let old = counts(before, id);
            paths.extend(
                old.keys()
                    .chain(new.keys())
                    .filter(|path| old.get(*path) != new.get(*path))
                    .cloned(),
            );
        }
    }
    paths
}

#[cfg(test)]
mod tests;
