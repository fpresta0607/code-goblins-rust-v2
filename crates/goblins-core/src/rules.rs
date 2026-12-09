use crate::{
    checking::glob_matches,
    projects::{git_read, validate_id},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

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
        if !tokio::fs::symlink_metadata(&full).await?.is_symlink() {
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
}
