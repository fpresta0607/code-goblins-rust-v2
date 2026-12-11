use crate::{checking::covers_within, projects::validate_id};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
};

mod decisions;
mod repository;
pub(crate) use decisions::SCHEMA;
pub use decisions::{RuleDecision, RuleDecisions};
pub use repository::{RuleCount, rule_counts};
pub(crate) use repository::{changed_since, files_at, read_at, read_worktree};

pub const RULES_PATH: &str = ".goblins/rules.json";
pub const FEATURE_PREFIX: &str = "feature:";
pub const MAX_CHECKED_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_CHECKED_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_RULE_MATCH_WORK: u64 = 200_000_000;
pub const RULES_EDIT_CHECK: &str = "rules-file";
const MAX_RULES_BYTES: usize = 256 * 1024;
const MAX_RULES: usize = 64;
const MAX_FEATURES: usize = 64;
const MAX_ENTRIES: usize = 256;
const MAX_PATTERN_BYTES: usize = 512;
const MAX_GLOBSTARS: usize = 4;
const MAX_WILDCARDS: usize = 8;
const MAX_NAME_BYTES: usize = 128;
const MAX_TEXT_BYTES: usize = 1024;
const MAX_SHOWN_CHARS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RulesFile {
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub risk_paths: Vec<String>,
    #[serde(default)]
    pub features: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub product: Vec<String>,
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

pub(crate) fn shown(text: &str) -> String {
    let kept: String = text.chars().take(MAX_SHOWN_CHARS).collect();
    if kept.len() < text.len() {
        format!("{kept:?} (cut at {MAX_SHOWN_CHARS} characters)")
    } else {
        format!("{kept:?}")
    }
}

pub(crate) fn validate_pattern(pattern: &str) -> Result<()> {
    ensure!(
        !pattern.is_empty()
            && pattern.len() <= MAX_PATTERN_BYTES
            && !pattern.contains('\\')
            && !pattern.chars().any(char::is_control)
            && !pattern.starts_with(FEATURE_PREFIX)
            && pattern
                .split('/')
                .all(|segment| !matches!(segment, "" | "." | "..")),
        "{RULES_PATH}: {} is not a relative path pattern",
        shown(pattern)
    );
    let globstars = pattern
        .split('/')
        .filter(|segment| *segment == "**")
        .count();
    let wildcards: usize = pattern
        .split('/')
        .filter(|segment| *segment != "**")
        .map(|segment| segment.matches(['*', '?']).count())
        .sum();
    ensure!(
        globstars <= MAX_GLOBSTARS
            && wildcards <= MAX_WILDCARDS
            && pattern
                .split('/')
                .all(|segment| segment == "**" || !segment.contains("**")),
        "{RULES_PATH}: {} may use ** only as a whole segment and at most {MAX_GLOBSTARS} times, with at most {MAX_WILDCARDS} other wildcards",
        shown(pattern)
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
        ensure!(
            self.product.len() <= crate::harness::MAX_PRODUCT_FOLDERS,
            "{RULES_PATH} names more than {} product folders",
            crate::harness::MAX_PRODUCT_FOLDERS
        );
        for folder in &self.product {
            validate_pattern(folder)?;
            ensure!(
                !folder.contains(['*', '?', '['])
                    && !folder.split('/').any(|segment| segment == ".git"),
                "{RULES_PATH}: the product folder {} must be a plain folder of the worktree",
                shown(folder)
            );
        }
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
                    && !rule.name().chars().any(char::is_control),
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
                    "{RULES_PATH}: {} names no feature in features",
                    shown(entry)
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

    fn in_text_scope(&self, scope: &TextScope<'_>, path: &str, work: &Cell<u64>) -> Option<bool> {
        if path == RULES_PATH
            || !(scope.paths.is_empty() || any_covers(&self.expand(scope.paths), path, work)?)
        {
            return Some(false);
        }
        Some(!any_covers(&self.expand(scope.except), path, work)?)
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

impl RulesFile {
    pub(crate) fn fixes(&self, path: &str) -> bool {
        let work = Cell::new(MAX_RULE_MATCH_WORK);
        self.rules.iter().any(|rule| match rule {
            Rule::FixedFiles { files, .. } => {
                any_covers(&self.expand(files), path, &work).unwrap_or(false)
            }
            _ => false,
        })
    }
}

fn any_covers(patterns: &[&str], path: &str, work: &Cell<u64>) -> Option<bool> {
    for pattern in patterns {
        if covers_within(pattern, path, work)? {
            return Some(true);
        }
    }
    Some(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    Regular,
    Executable,
    Link,
}

impl FileMode {
    fn git(self) -> &'static str {
        match self {
            Self::Regular => "100644",
            Self::Executable => "100755",
            Self::Link => "120000",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    Present { mode: FileMode, content: Vec<u8> },
    Deleted,
    TooLarge { bytes: u64, limit: u64 },
}

impl FileState {
    fn present(&self) -> Option<(FileMode, &[u8])> {
        match self {
            Self::Present { mode, content } => Some((*mode, content)),
            Self::Deleted | Self::TooLarge { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub state: FileState,
    pub base_blob: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    RulesFile,
    FixedFile,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionNeeded {
    pub kind: DecisionKind,
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleVerdict {
    pub id: String,
    pub name: String,
    pub is_passed: bool,
    pub summary: String,
    pub findings: Vec<String>,
    pub decisions: Vec<DecisionNeeded>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionSubject<'a> {
    RulesFile,
    FixedFile(&'a str),
}

pub fn decision_digest(
    subject: DecisionSubject<'_>,
    base_blob: Option<&str>,
    file: Option<(FileMode, &[u8])>,
) -> String {
    let (kind, path) = match subject {
        DecisionSubject::RulesFile => ("rules_file", RULES_PATH),
        DecisionSubject::FixedFile(path) => ("fixed_file", path),
    };
    owner_decision_digest([
        kind.as_bytes(),
        path.as_bytes(),
        base_blob.unwrap_or("absent-at-base").as_bytes(),
        file.map_or(b"deleted".as_slice(), |(mode, _)| mode.git().as_bytes()),
        file.map(|(_, content)| content).unwrap_or_default(),
    ])
}

pub fn critical_merge_digest(project_id: &str, task_id: &str, gate_id: &str, head: &str) -> String {
    owner_decision_digest([
        b"critical_merge".as_slice(),
        project_id.as_bytes(),
        task_id.as_bytes(),
        gate_id.as_bytes(),
        head.as_bytes(),
    ])
}

fn owner_decision_digest(fields: [&[u8]; 5]) -> String {
    let mut digest = Sha256::new();
    for field in std::iter::once(b"goblins-owner-decision-v2".as_slice()).chain(fields) {
        digest.update((field.len() as u64).to_le_bytes());
        digest.update(field);
    }
    hex::encode(digest.finalize())
}

fn byte_literal_occurrences(content: &[u8], text: &str) -> u64 {
    let needle = text.as_bytes();
    let mut fallback = vec![0_usize; needle.len()];
    let mut matched = 0;
    for at in 1..needle.len() {
        while matched > 0 && needle[at] != needle[matched] {
            matched = fallback[matched - 1];
        }
        if needle[at] == needle[matched] {
            matched += 1;
        }
        fallback[at] = matched;
    }
    let (mut found, mut matched) = (0, 0);
    for byte in content {
        while matched > 0 && *byte != needle[matched] {
            matched = fallback[matched - 1];
        }
        if *byte == needle[matched] {
            matched += 1;
        }
        if matched == needle.len() {
            found += 1;
            matched = 0;
        }
    }
    found
}

fn over_the_limit(path: &str, bytes: u64, limit: u64) -> String {
    if limit < MAX_CHECKED_FILE_BYTES {
        format!(
            "{} is {bytes} bytes, more than the {limit} bytes left of the {MAX_CHECKED_TOTAL_BYTES}-byte limit for all files one check reads",
            shown(path)
        )
    } else {
        format!(
            "{} is {bytes} bytes, over the {limit}-byte limit for checked files",
            shown(path)
        )
    }
}

#[derive(Default)]
struct Findings {
    failures: Vec<String>,
    notes: Vec<String>,
    decisions: Vec<DecisionNeeded>,
}

fn text_findings(
    file: &RulesFile,
    scope: TextScope<'_>,
    changed: &[ChangedFile],
    allowed: impl Fn(&str) -> u64,
    work: &Cell<u64>,
) -> Option<Findings> {
    let mut found = Findings::default();
    for change in changed {
        if !file.in_text_scope(&scope, &change.path, work)? {
            continue;
        }
        let occurrences = match &change.state {
            FileState::TooLarge { bytes, limit } => {
                found
                    .failures
                    .push(over_the_limit(&change.path, *bytes, *limit));
                continue;
            }
            FileState::Deleted => 0,
            FileState::Present { content, .. } => byte_literal_occurrences(content, scope.text),
        };
        let limit = allowed(&change.path);
        if occurrences > limit {
            found.failures.push(format!(
                "{}: {occurrences} found where {limit} {} allowed, matching {} byte for byte",
                shown(&change.path),
                if limit == 1 { "is" } else { "are" },
                shown(scope.text)
            ));
        }
    }
    Some(found)
}

fn fixed_findings(
    file: &RulesFile,
    files: &[String],
    changed: &[ChangedFile],
    approved: &BTreeSet<String>,
    work: &Cell<u64>,
) -> Option<Findings> {
    let fixed = file.expand(files);
    let mut found = Findings::default();
    for change in changed {
        if !any_covers(&fixed, &change.path, work)? {
            continue;
        }
        if let FileState::TooLarge { bytes, limit } = change.state {
            found.failures.push(format!(
                "{}; no decision can name content that is not read",
                over_the_limit(&change.path, bytes, limit)
            ));
            continue;
        }
        let digest = decision_digest(
            DecisionSubject::FixedFile(&change.path),
            change.base_blob.as_deref(),
            change.state.present(),
        );
        if approved.contains(&digest) {
            found.notes.push(format!(
                "{} changed under the owner's decision {digest}",
                shown(&change.path)
            ));
        } else {
            found.failures.push(format!(
                "{} changed; it needs the owner's decision {digest}",
                shown(&change.path)
            ));
            found.decisions.push(DecisionNeeded {
                kind: DecisionKind::FixedFile,
                path: change.path.clone(),
                sha256: digest,
            });
        }
    }
    Some(found)
}

pub fn evaluate(
    file: &RulesFile,
    changed: &[ChangedFile],
    approved: &BTreeSet<String>,
    work_limit: u64,
) -> Vec<RuleVerdict> {
    let work = Cell::new(work_limit);
    file.rules
        .iter()
        .map(|rule| {
            let found = match rule {
                Rule::ForbiddenText {
                    text,
                    paths,
                    except,
                    ..
                } => text_findings(
                    file,
                    TextScope {
                        text,
                        paths,
                        except,
                    },
                    changed,
                    |_| 0,
                    &work,
                ),
                Rule::CountDown {
                    text,
                    paths,
                    except,
                    counts,
                    ..
                } => text_findings(
                    file,
                    TextScope {
                        text,
                        paths,
                        except,
                    },
                    changed,
                    |path| counts.get(path).copied().unwrap_or(0),
                    &work,
                ),
                Rule::FixedFiles { files, .. } => {
                    fixed_findings(file, files, changed, approved, &work)
                }
            };
            let Some(Findings {
                failures,
                notes,
                decisions,
            }) = found
            else {
                return RuleVerdict {
                    id: rule.id().into(),
                    name: rule.name().into(),
                    is_passed: false,
                    summary: "The rules' path patterns took too much work to match".into(),
                    findings: vec![format!(
                        "matching the rules' path patterns against the changed files took more than {work_limit} steps; narrow the patterns or the change"
                    )],
                    decisions: Vec::new(),
                };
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
                decisions,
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
    ProductPathsChanged,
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
                "rule {rule} raises the count for {} from {from} to {to}",
                shown(path)
            ),
            Self::ExceptionAdded { rule, pattern } => {
                write!(
                    formatter,
                    "rule {rule} adds the exception {}",
                    shown(pattern)
                )
            }
            Self::FileReleased { rule, file } => {
                write!(formatter, "rule {rule} no longer fixes {}", shown(file))
            }
            Self::RiskPathRemoved { pattern } => {
                write!(formatter, "the risk path {} is removed", shown(pattern))
            }
            Self::FeatureRemoved { feature } => {
                write!(formatter, "the feature {feature} is removed")
            }
            Self::FeaturePathRemoved { feature, path } => {
                write!(formatter, "the feature {feature} loses {}", shown(path))
            }
            Self::ProductPathsChanged => formatter.write_str("the built product paths change"),
        }
    }
}

fn missing_from<'a>(kept: &'a [String], from: &'a [String]) -> impl Iterator<Item = &'a String> {
    from.iter().filter(move |entry| !kept.contains(entry))
}

pub fn classify_rule_change(before: &RulesFile, after: &RulesFile) -> Vec<Loosening> {
    let mut found = Vec::new();
    if before.product != after.product {
        found.push(Loosening::ProductPathsChanged);
    }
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
        decisions: Vec::new(),
    };
    let refused = |summary: &str, finding: String| RulesEdit {
        verdict: verdict(false, summary.into(), vec![finding]),
        effective: before.clone(),
    };
    if let FileState::TooLarge { bytes, limit } = edited {
        return refused(
            "The edited rules file is too large to check",
            over_the_limit(RULES_PATH, *bytes, *limit),
        );
    }
    let after = match edited
        .present()
        .map(|(_, content)| parse(content))
        .transpose()
    {
        Ok(after) => after.unwrap_or_default(),
        Err(error) => {
            return refused(
                "The edited rules file is invalid",
                shown(&format!("{error:#}")),
            );
        }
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
    let digest = decision_digest(DecisionSubject::RulesFile, base_blob, edited.present());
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
        "record the owner's decision {digest} to accept this protected rules edit"
    ));
    RulesEdit {
        verdict: RuleVerdict {
            decisions: vec![DecisionNeeded {
                kind: DecisionKind::RulesFile,
                path: RULES_PATH.into(),
                sha256: digest,
            }],
            ..verdict(
                false,
                "The edit loosens the rules without the owner's decision".into(),
                findings,
            )
        },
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
