use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use proc_macro2::{TokenStream, TokenTree};
use syn::{ItemUse, Token, UseTree, parse::ParseStream, parse::Parser};

const AGENTS: [&str; 3] = ["ClaudeCode", "Codex", "Pi"];

/// Occurrences that existed when the ratchet was added. Lower a number when a
/// branch is removed; never raise one and never add a file.
const RECORDED: [(&str, [usize; 2]); 11] = [
    ("goblins-core/src/delivery_policy.rs", [0, 2]),
    ("goblins-core/src/harness/mcp_config.rs", [3, 0]),
    ("goblins-core/src/harness/sandbox.rs", [1, 0]),
    ("goblins-core/src/harness/service.rs", [2, 0]),
    ("goblins-core/src/harness/wrapper.rs", [29, 0]),
    ("goblins-core/src/integrations/dispatch.rs", [4, 7]),
    ("goblins-core/src/integrations/mod.rs", [0, 3]),
    ("goblins-core/src/integrations/route.rs", [0, 1]),
    ("goblins-core/src/integrations/types.rs", [0, 3]),
    ("goblins-core/src/tasks.rs", [9, 0]),
    ("goblinsd/src/application.rs", [0, 10]),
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

#[derive(Clone, Default)]
struct Imports {
    types: BTreeSet<String>,
    variants: BTreeSet<String>,
}

impl Imports {
    fn register(&mut self, tree: &UseTree, from_agent: bool) {
        match tree {
            UseTree::Path(path) => {
                self.register(&path.tree, self.types.contains(&path.ident.to_string()));
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.register(item, from_agent);
                }
            }
            UseTree::Glob(_) if from_agent => self.variants.extend(AGENTS.map(String::from)),
            UseTree::Rename(name)
                if self.types.contains(&name.ident.to_string())
                    || (from_agent && name.ident == "self") =>
            {
                self.types.insert(name.rename.to_string());
            }
            UseTree::Rename(name)
                if from_agent && AGENTS.contains(&name.ident.to_string().as_str()) =>
            {
                self.variants.insert(name.rename.to_string());
            }
            UseTree::Name(name)
                if from_agent && AGENTS.contains(&name.ident.to_string().as_str()) =>
            {
                self.variants.insert(name.ident.to_string());
            }
            _ => {}
        }
    }

    fn count(&self, stream: TokenStream) -> usize {
        let mut scope = self.clone();
        let mut tokens = Vec::new();
        let collect = |input: ParseStream| {
            while !input.is_empty() {
                if input.peek(Token![use]) && !input.peek2(Token![<]) {
                    scope.register(&input.parse::<ItemUse>()?.tree, false);
                } else {
                    tokens.push(input.parse::<TokenTree>()?);
                }
            }
            Ok(())
        };
        collect.parse2(stream).unwrap();

        let mut count = 0;
        for (index, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Group(group) => count += scope.count(group.stream()),
                TokenTree::Ident(name) => {
                    let name = name.to_string();
                    let is_branch = match &tokens[..index] {
                        [
                            ..,
                            TokenTree::Ident(owner),
                            TokenTree::Punct(left),
                            TokenTree::Punct(right),
                        ] if left.as_char() == ':' && right.as_char() == ':' => {
                            AGENTS.contains(&name.as_str())
                                && scope.types.contains(&owner.to_string())
                        }
                        _ => scope.variants.contains(&name),
                    };
                    count += usize::from(is_branch);
                }
                _ => {}
            }
        }
        count
    }
}

fn agent_branches(source: &str) -> [usize; 2] {
    ["HarnessKind", "HarnessVendor"].map(|name| {
        if !source.contains(name) {
            return 0;
        }
        let mut imports = Imports::default();
        imports.types.insert(name.into());
        imports.count(source.parse().unwrap())
    })
}

#[test]
fn counts_each_concrete_agent_in_paths_patterns_and_imports() {
    for (source, expected) in [
        (
            "HarnessKind::Pi | HarnessKind::PiRpc => HarnessKind::Codex",
            [2, 0],
        ),
        (
            "matches!(v, crate::integrations::HarnessVendor::Codex | HarnessVendor::Pi)",
            [0, 2],
        ),
        (
            "use crate::HarnessVendor as Vendor; if let Vendor::ClaudeCode = v {}",
            [0, 1],
        ),
        (
            "use HarnessVendor::*; matches!(v, Pi | Codex | Custom)",
            [0, 2],
        ),
        (
            "use HarnessVendor::{Pi as Agent, Codex}; match v { Agent | Codex => Agent, _ => v }",
            [0, 3],
        ),
        (
            "use crate::{HarnessKind as K, HarnessVendor::Pi}; if let K::Pi = k { Pi }",
            [1, 1],
        ),
    ] {
        let found = agent_branches(source);
        assert_eq!(found, expected, "{source}");
    }
}

#[test]
fn ignores_comments_strings_and_similar_names() {
    let source = r##"
        // HarnessKind::Codex
        /* HarnessVendor::ClaudeCode */
        "HarnessVendor::Pi"; r#"HarnessKind::Pi"#;
        OtherHarnessKind::Pi; HarnessKind::PiRpc; HarnessVendor::Custom;
        { use HarnessVendor::*; Other::Pi; } Pi;
    "##;

    let found = agent_branches(source);

    assert_eq!(found, [0, 0]);
}

#[test]
fn no_new_branch_on_a_specific_agent() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for name in ["goblins-core", "goblinsd"] {
        rust_files(&crates.join(name).join("src"), &mut files);
    }

    let mut found = BTreeMap::new();
    for file in files {
        let counts = agent_branches(&fs::read_to_string(&file).unwrap());
        if counts != [0, 0] {
            let name = file.strip_prefix(crates).unwrap().to_str().unwrap();
            found.insert(name.replace('\\', "/"), counts);
        }
    }

    let recorded = BTreeMap::from(RECORDED.map(|(name, counts)| (name.to_owned(), counts)));
    assert_eq!(
        found, recorded,
        "Counts are [HarnessKind, HarnessVendor]. Lower the record for removed branches. \
         Use ACP capabilities for new behavior."
    );
}
