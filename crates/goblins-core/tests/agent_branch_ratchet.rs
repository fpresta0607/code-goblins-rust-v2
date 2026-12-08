//! Ratchet: outside the native fallback drivers, engine code must not gain a
//! branch on a specific agent. ACP reports what an agent can do.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const AGENT_VARIANTS: [&str; 3] = [
    "HarnessKind::ClaudeCode",
    "HarnessKind::Codex",
    "HarnessKind::Pi",
];

/// The native fallback, relative to a crate's `src`. A trailing slash exempts
/// the whole directory.
const NATIVE_FALLBACK: [&str; 6] = [
    "harness/wrapper.rs",
    "harness/pi_rpc.rs",
    "harness/types.rs",
    "harness/mcp_config.rs",
    "harness/sandbox.rs",
    "integrations/",
];

/// Occurrences that existed when the ratchet was added. Lower a number when a
/// branch is removed; never raise one and never add a file.
const RECORDED: [(&str, usize); 2] = [
    ("goblins-core/src/harness/service.rs", 2),
    ("goblins-core/src/tasks.rs", 9),
];

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

fn agent_branches(source: &str) -> usize {
    AGENT_VARIANTS
        .iter()
        .map(|variant| {
            source
                .match_indices(variant)
                .filter(|(index, _)| {
                    !source[index + variant.len()..]
                        .starts_with(|next: char| next.is_alphanumeric() || next == '_')
                })
                .count()
        })
        .sum()
}

fn slashed(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

#[test]
fn no_new_branch_on_a_specific_agent_outside_the_native_fallback() {
    assert_eq!(
        agent_branches("HarnessKind::Pi | HarnessKind::PiRpc => HarnessKind::Codex"),
        2
    );
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let recorded: BTreeMap<&str, usize> = RECORDED.into_iter().collect();
    let mut grown = Vec::new();
    for entry in fs::read_dir(crates).unwrap() {
        let source = entry.unwrap().path().join("src");
        if !source.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&source, &mut files);
        for file in files {
            let inside = slashed(file.strip_prefix(&source).unwrap());
            if NATIVE_FALLBACK.iter().any(|exempt| {
                inside == *exempt || (exempt.ends_with('/') && inside.starts_with(exempt))
            }) {
                continue;
            }
            let name = slashed(file.strip_prefix(crates).unwrap());
            let found = agent_branches(&fs::read_to_string(&file).unwrap());
            let allowed = recorded.get(name.as_str()).copied().unwrap_or(0);
            if found > allowed {
                grown.push(format!("{name} has {found}, recorded {allowed}"));
            }
        }
    }
    assert!(
        grown.is_empty(),
        "engine code gained a branch on a specific agent: {grown:?}. Use a capability the agent \
         reports over ACP instead of naming the agent; only the native fallback may name one."
    );
}
