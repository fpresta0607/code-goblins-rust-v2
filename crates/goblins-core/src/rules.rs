use crate::{
    checking::glob_matches,
    projects::{git_read, validate_id},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

mod decisions;
pub use decisions::{RuleDecision, RuleDecisions};

pub const RULES_PATH: &str = ".goblins/rules.json";
pub const FEATURE_PREFIX: &str = "feature:";
const MAX_RULES_BYTES: usize = 256 * 1024;
const MAX_RULES: usize = 64;
const MAX_FEATURES: usize = 64;
const MAX_ENTRIES: usize = 256;
const MAX_PATTERN_BYTES: usize = 512;
const MAX_NAME_BYTES: usize = 128;
const MAX_TEXT_BYTES: usize = 1024;
const MAX_LISTED_BYTES: usize = 8 * 1024 * 1024;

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
                !crate::task_checks::ENGINE_CHECK_IDS.contains(&rule.id()),
                "{RULES_PATH}: the id {} is reserved for a check the engine runs",
                rule.id()
            );
            ensure!(
                !rule.name().trim().is_empty()
                    && rule.name().len() <= MAX_NAME_BYTES
                    && !rule.name().contains('\0'),
                "{RULES_PATH}: rule {} needs a name of 1 to {MAX_NAME_BYTES} bytes",
                rule.id()
            );
            match rule {
                Rule::ForbiddenText {
                    text,
                    paths,
                    except,
                    ..
                } => {
                    validate_text(text)?;
                    self.validate_scope(paths)?;
                    self.validate_scope(except)?;
                }
                Rule::CountDown {
                    text,
                    paths,
                    except,
                    counts,
                    ..
                } => {
                    validate_text(text)?;
                    self.validate_scope(paths)?;
                    self.validate_scope(except)?;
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
}

pub fn covers(pattern: &str, path: &str) -> bool {
    glob_matches(pattern.as_bytes(), path.as_bytes())
        || glob_matches(format!("{pattern}/**").as_bytes(), path.as_bytes())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub content: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleVerdict {
    pub id: String,
    pub name: String,
    pub is_passed: bool,
    pub summary: String,
    pub findings: Vec<String>,
}

pub fn content_digest(content: Option<&[u8]>) -> String {
    hex::encode(Sha256::digest(content.unwrap_or_default()))
}

fn occurrences(content: &[u8], text: &str) -> u64 {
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

fn plural(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

impl RulesFile {
    fn in_scope(&self, paths: &[String], except: &[String], path: &str) -> bool {
        path != RULES_PATH
            && (paths.is_empty() || self.expand(paths).iter().any(|scope| covers(scope, path)))
            && !self.expand(except).iter().any(|scope| covers(scope, path))
    }
}

pub fn evaluate(
    file: &RulesFile,
    changed: &[ChangedFile],
    approved: &BTreeSet<String>,
) -> Vec<RuleVerdict> {
    file.rules
        .iter()
        .map(|rule| {
            let (failures, notes, passed_summary, failed_summary) = match rule {
                Rule::ForbiddenText {
                    text,
                    paths,
                    except,
                    ..
                } => {
                    let failures: Vec<String> = changed
                        .iter()
                        .filter(|change| file.in_scope(paths, except, &change.path))
                        .filter_map(|change| {
                            let found = occurrences(change.content.as_deref()?, text);
                            (found > 0).then(|| {
                                format!(
                                    "{}: {} of {text:?}",
                                    change.path,
                                    plural(found, "occurrence", "occurrences")
                                )
                            })
                        })
                        .collect();
                    (
                        failures,
                        Vec::new(),
                        "No changed file holds the forbidden text",
                        "A changed file holds the forbidden text",
                    )
                }
                Rule::CountDown {
                    text,
                    paths,
                    except,
                    counts,
                    ..
                } => {
                    let failures = changed
                        .iter()
                        .filter(|change| file.in_scope(paths, except, &change.path))
                        .filter_map(|change| {
                            let found = change
                                .content
                                .as_deref()
                                .map_or(0, |content| occurrences(content, text));
                            let allowed = counts.get(&change.path).copied().unwrap_or(0);
                            (found > allowed).then(|| {
                                format!(
                                    "{}: {found} found where the record allows {allowed}",
                                    change.path
                                )
                            })
                        })
                        .collect();
                    (
                        failures,
                        Vec::new(),
                        "Every changed file stays within its recorded count",
                        "A changed file exceeds its recorded count",
                    )
                }
                Rule::FixedFiles { files, .. } => {
                    let mut failures = Vec::new();
                    let mut notes = Vec::new();
                    for change in changed.iter().filter(|change| {
                        file.expand(files)
                            .iter()
                            .any(|fixed| covers(fixed, &change.path))
                    }) {
                        let digest = content_digest(change.content.as_deref());
                        if approved.contains(&digest) {
                            notes.push(format!(
                                "{} changed under the owner's decision for content sha256 {digest}",
                                change.path
                            ));
                        } else {
                            failures.push(format!(
                                "{} changed; it needs the owner's decision for content sha256 {digest}",
                                change.path
                            ));
                        }
                    }
                    (
                        failures,
                        notes,
                        "No fixed file changed without the owner's decision",
                        "A fixed file changed without the owner's decision",
                    )
                }
            };
            RuleVerdict {
                id: rule.id().into(),
                name: rule.name().into(),
                is_passed: failures.is_empty(),
                summary: if failures.is_empty() {
                    passed_summary
                } else {
                    failed_summary
                }
                .into(),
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
    FeatureChanged {
        feature: String,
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
            Self::FeatureChanged { feature } => {
                write!(formatter, "the feature {feature} is changed or removed")
            }
        }
    }
}

fn added<'a>(before: &[String], after: &'a [String]) -> impl Iterator<Item = &'a String> {
    after.iter().filter(move |entry| !before.contains(entry))
}

pub fn classify_rule_change(before: &RulesFile, after: &RulesFile) -> Vec<Loosening> {
    let mut found = Vec::new();
    for old in &before.rules {
        let rule = old.id().to_owned();
        let Some(new) = after.rules.iter().find(|new| new.id() == old.id()) else {
            found.push(Loosening::RuleRemoved { rule });
            continue;
        };
        match (old, new) {
            (
                Rule::ForbiddenText {
                    text,
                    paths,
                    except,
                    ..
                },
                Rule::ForbiddenText {
                    text: new_text,
                    paths: new_paths,
                    except: new_except,
                    ..
                },
            ) => {
                if text != new_text || paths != new_paths {
                    found.push(Loosening::RuleChanged { rule: rule.clone() });
                }
                found.extend(
                    added(except, new_except).map(|pattern| Loosening::ExceptionAdded {
                        rule: rule.clone(),
                        pattern: pattern.clone(),
                    }),
                );
            }
            (
                Rule::CountDown {
                    text,
                    paths,
                    except,
                    counts,
                    ..
                },
                Rule::CountDown {
                    text: new_text,
                    paths: new_paths,
                    except: new_except,
                    counts: new_counts,
                    ..
                },
            ) => {
                if text != new_text || paths != new_paths {
                    found.push(Loosening::RuleChanged { rule: rule.clone() });
                }
                found.extend(
                    added(except, new_except).map(|pattern| Loosening::ExceptionAdded {
                        rule: rule.clone(),
                        pattern: pattern.clone(),
                    }),
                );
                for (path, to) in new_counts {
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
            (
                Rule::FixedFiles { files, .. },
                Rule::FixedFiles {
                    files: new_files, ..
                },
            ) => {
                found.extend(added(new_files, files).map(|file| Loosening::FileReleased {
                    rule: rule.clone(),
                    file: file.clone(),
                }));
            }
            _ => found.push(Loosening::RuleChanged { rule }),
        }
    }
    found.extend(added(&after.risk_paths, &before.risk_paths).map(|pattern| {
        Loosening::RiskPathRemoved {
            pattern: pattern.clone(),
        }
    }));
    found.extend(
        before
            .features
            .iter()
            .filter(|(feature, paths)| after.features.get(*feature) != Some(paths))
            .map(|(feature, _)| Loosening::FeatureChanged {
                feature: feature.clone(),
            }),
    );
    found
}

pub const RULES_EDIT_CHECK: &str = "rules-file";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesEdit {
    pub verdict: RuleVerdict,
    pub effective: RulesFile,
}

pub fn review_rules_edit(
    before: &RulesFile,
    edited: Option<&[u8]>,
    approved: &BTreeSet<String>,
) -> RulesEdit {
    let digest = content_digest(edited);
    let verdict = |is_passed: bool, summary: String, findings: Vec<String>| RuleVerdict {
        id: RULES_EDIT_CHECK.into(),
        name: "Rules file change".into(),
        is_passed,
        summary,
        findings,
    };
    let after = match edited.map(parse).transpose() {
        Ok(after) => after.unwrap_or_default(),
        Err(error) => {
            return RulesEdit {
                verdict: verdict(
                    false,
                    "The edited rules file is invalid".into(),
                    vec![format!("{error:#}")],
                ),
                effective: before.clone(),
            };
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
    if approved.contains(&digest) {
        return RulesEdit {
            verdict: verdict(
                true,
                format!(
                    "The owner's recorded decision for content sha256 {digest} accepts this edit"
                ),
                loosenings,
            ),
            effective: after,
        };
    }
    let mut findings = loosenings;
    findings.push(format!(
        "only the owner raises a count, removes a rule or adds an exception: record the owner's decision for content sha256 {digest} to accept this edit"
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

pub(crate) async fn read_at(cwd: &Path, commit: &str) -> Result<Option<Vec<u8>>> {
    let listed = git_read(
        cwd,
        &["ls-tree", "-z", "--full-tree", commit, "--", RULES_PATH],
        4096,
    )
    .await?
    .checked()?;
    let Some(entry) = listed
        .split(|byte| *byte == 0)
        .find(|entry| !entry.is_empty())
    else {
        return Ok(None);
    };
    let entry = String::from_utf8_lossy(entry);
    let mut fields = entry.split(['\t', ' ']);
    let (mode, kind, object) = (fields.next(), fields.next(), fields.next());
    ensure!(
        matches!(mode, Some("100644" | "100755")) && kind == Some("blob"),
        "{RULES_PATH} at {commit} is not a regular file"
    );
    let object = object.context("Git listed the rules file without its object")?;
    Ok(Some(
        git_read(cwd, &["cat-file", "blob", object], MAX_RULES_BYTES)
            .await?
            .checked()?,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuleCount {
    pub id: String,
    pub name: String,
    pub count: u64,
    pub previous_count: u64,
}

impl Rule {
    pub fn allowed_count(&self) -> u64 {
        match self {
            Self::CountDown { counts, .. } => counts.values().sum(),
            Self::ForbiddenText { .. } | Self::FixedFiles { .. } => 0,
        }
    }
}

pub async fn rule_counts(cwd: &Path) -> Result<Vec<RuleCount>> {
    let head = git_read(
        cwd,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
        4096,
    )
    .await?;
    if head.status != 0 {
        return Ok(Vec::new());
    }
    let Some(current) = read_at(cwd, "HEAD").await? else {
        return Ok(Vec::new());
    };
    let current = parse(&current)?;
    let history = git_read(
        cwd,
        &["log", "-n", "2", "--format=%H", "HEAD", "--", RULES_PATH],
        4096,
    )
    .await?
    .checked()?;
    let previous = match String::from_utf8(history)?.lines().nth(1) {
        Some(commit) => match read_at(cwd, commit).await?.map(|bytes| parse(&bytes)) {
            Some(Ok(previous)) => Some(previous),
            Some(Err(_)) | None => None,
        },
        None => None,
    };
    Ok(current
        .rules
        .iter()
        .map(|rule| {
            let count = rule.allowed_count();
            RuleCount {
                id: rule.id().into(),
                name: rule.name().into(),
                count,
                previous_count: previous
                    .as_ref()
                    .and_then(|previous| previous.rules.iter().find(|old| old.id() == rule.id()))
                    .map_or(count, Rule::allowed_count),
            }
        })
        .collect())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    pub paths: Vec<String>,
    pub lines: u32,
}

fn split_names(listed: &[u8]) -> Result<Vec<String>> {
    listed
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| Ok(String::from_utf8(name.to_vec())?))
        .collect()
}

fn count_lines(bytes: &[u8]) -> u64 {
    let breaks = bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
    breaks + u64::from(bytes.last().is_some_and(|last| *last != b'\n'))
}

pub(crate) async fn changed_since(cwd: &Path, base: &str) -> Result<Changes> {
    let numstat = git_read(
        cwd,
        &[
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            base,
            "--",
        ],
        MAX_LISTED_BYTES,
    )
    .await?
    .checked()?;
    let mut paths = BTreeSet::new();
    let mut lines = 0_u64;
    for record in split_names(&numstat)? {
        let mut fields = record.splitn(3, '\t');
        let (added, deleted) = (fields.next(), fields.next());
        let path = fields
            .next()
            .with_context(|| format!("Git reported an unreadable change: {record:?}"))?;
        for count in [added, deleted].into_iter().flatten() {
            lines += match count {
                "-" => 0,
                count => count.parse::<u64>()?,
            };
        }
        paths.insert(path.to_owned());
    }
    let untracked = git_read(
        cwd,
        &["ls-files", "-z", "--others", "--exclude-standard"],
        MAX_LISTED_BYTES,
    )
    .await?
    .checked()?;
    for path in split_names(&untracked)? {
        let full = cwd.join(&path);
        if tokio::fs::symlink_metadata(&full).await?.is_file() {
            lines += count_lines(&tokio::fs::read(&full).await?);
        }
        paths.insert(path);
    }
    Ok(Changes {
        paths: paths.into_iter().collect(),
        lines: u32::try_from(lines).unwrap_or(u32::MAX),
    })
}

pub(crate) async fn files_at(cwd: &Path, commit: &str, patterns: &[&str]) -> Result<Vec<String>> {
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    let prefixes: BTreeSet<&str> = patterns
        .iter()
        .map(|pattern| match pattern.find(['*', '?', '[']) {
            None => pattern,
            Some(wildcard) => pattern[..wildcard]
                .rfind('/')
                .map_or("", |slash| &pattern[..slash]),
        })
        .collect();
    let mut args = vec!["ls-tree", "-r", "-z", "--name-only", "--full-tree", commit];
    if !prefixes.contains("") {
        args.push("--");
        args.extend(prefixes);
    }
    let listed = git_read(cwd, &args, MAX_LISTED_BYTES)
        .await
        .context("the claimed paths hold more files than can be listed; claim narrower folders")?
        .checked()?;
    Ok(split_names(&listed)?
        .into_iter()
        .filter(|path| patterns.iter().any(|pattern| covers(pattern, path)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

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
                serde_json::json!({"rules": [{"id": "rules-file", "name": "A", "kind": "fixed_files", "files": ["x"]}]}),
                "reserved for a check the engine runs",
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
            content: content.map(|text| text.as_bytes().to_vec()),
        }
    }

    fn one_verdict(
        file: &RulesFile,
        files: &[ChangedFile],
        approved: &BTreeSet<String>,
    ) -> RuleVerdict {
        let mut verdicts = evaluate(file, files, approved);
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
                            verdict.findings[0].starts_with(&format!("{path}: {occurrences} "))
                        );
                    }
                }
            }
        }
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
                let verdict =
                    one_verdict(&file, &[changed("src/a.rs", Some(&text))], &BTreeSet::new());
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
    fn a_fixed_file_changes_only_under_the_owners_decision_for_its_exact_content() {
        let file = rules(serde_json::json!({"rules": [{"id": "locks", "name": "Lock files", "kind": "fixed_files", "files": ["Cargo.lock"]}]})).unwrap();
        for (path, is_listed) in [("Cargo.lock", true), ("src/a.rs", false)] {
            for content in [Some("changed"), None] {
                let digest = content_digest(content.map(str::as_bytes));
                for decision in [
                    None,
                    Some(content_digest(Some(b"other"))),
                    Some(digest.clone()),
                ] {
                    let approved: BTreeSet<String> = decision.iter().cloned().collect();
                    let verdict = one_verdict(&file, &[changed(path, content)], &approved);
                    let is_decided = decision.as_deref() == Some(digest.as_str());
                    assert_eq!(
                        verdict.is_passed,
                        !is_listed || is_decided,
                        "{path} {content:?} {decision:?}"
                    );
                    assert_eq!(
                        verdict.findings.is_empty(),
                        !is_listed,
                        "{:?}",
                        verdict.findings
                    );
                    if is_listed {
                        assert!(verdict.findings[0].contains(&digest));
                    }
                }
            }
        }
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
                    except: Vec::new(),
                    counts,
                },
                Rule::FixedFiles {
                    id: "fixed".into(),
                    name: "Fixed".into(),
                    files: strings(fixed),
                },
            ],
            risk_paths: strings(risk),
            features: BTreeMap::from([("area".to_owned(), vec!["src".to_owned()])]),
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
                Some(
                    |l| matches!(l, Loosening::ExceptionAdded { pattern, .. } if pattern == "new"),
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
                "change a feature",
                Box::new(|file| {
                    edited(file, |file| {
                        file.features.insert("area".into(), vec!["lib".into()]);
                    })
                }),
                Some(|l| matches!(l, Loosening::FeatureChanged { feature } if feature == "area")),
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

    #[test]
    fn an_edit_of_the_rules_file_takes_effect_only_when_it_tightens_or_the_owner_decided() {
        let before = base_rules(Some(2), None, &[], &["a"], &[]);
        let lowered = edited(&before, |file| {
            counts_of(file).insert("a".into(), 1);
        });
        let raised = edited(&before, |file| {
            counts_of(file).insert("a".into(), 3);
        });
        let bytes = |file: &RulesFile| serde_json::to_vec(file).unwrap();
        let none = BTreeSet::new();

        let tightened = review_rules_edit(&before, Some(&bytes(&lowered)), &none);
        assert!(tightened.verdict.is_passed, "{:?}", tightened.verdict);
        assert_eq!(tightened.effective, lowered);

        let refused = review_rules_edit(&before, Some(&bytes(&raised)), &none);
        let digest = content_digest(Some(&bytes(&raised)));
        assert!(!refused.verdict.is_passed);
        assert_eq!(refused.effective, before);
        assert!(
            refused
                .verdict
                .findings
                .iter()
                .any(|finding| finding.contains("raises the count for a from 2 to 3"))
        );
        assert!(
            refused
                .verdict
                .findings
                .iter()
                .any(|finding| finding.contains(&digest))
        );

        let other = BTreeSet::from([content_digest(Some(&bytes(&lowered)))]);
        assert!(
            !review_rules_edit(&before, Some(&bytes(&raised)), &other)
                .verdict
                .is_passed
        );
        let decided = review_rules_edit(&before, Some(&bytes(&raised)), &BTreeSet::from([digest]));
        assert!(decided.verdict.is_passed);
        assert_eq!(decided.effective, raised);
        assert!(
            decided
                .verdict
                .findings
                .iter()
                .any(|finding| finding.contains("raises the count"))
        );

        let invalid = b"{not json".to_vec();
        let decided_invalid = BTreeSet::from([content_digest(Some(&invalid))]);
        let broken = review_rules_edit(&before, Some(&invalid), &decided_invalid);
        assert!(!broken.verdict.is_passed);
        assert_eq!(broken.effective, before);

        let deleted = review_rules_edit(&before, None, &none);
        assert!(!deleted.verdict.is_passed);
        assert!(
            review_rules_edit(&before, None, &BTreeSet::from([content_digest(None)]))
                .verdict
                .is_passed
        );
        assert!(
            review_rules_edit(&RulesFile::default(), None, &none)
                .verdict
                .is_passed
        );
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
}
