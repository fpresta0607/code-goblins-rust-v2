use super::types::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    stores: Vec<CatalogStore>,
    never_mounted: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogStore {
    kind: String,
    path: String,
    #[serde(default)]
    bin: Vec<String>,
    #[serde(default)]
    variables: BTreeMap<String, String>,
    #[serde(default)]
    hidden: Vec<String>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../catalog/tool-stores.json"))
            .expect("the embedded tool store catalog parses")
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStoreSource {
    Catalog,
    Owner,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolStore {
    pub kind: String,
    pub path: PathBuf,
    pub source: ToolStoreSource,
    pub is_present: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OwnerChoice {
    Added,
    Removed,
}

pub(super) type OwnerChoices = BTreeMap<PathBuf, OwnerChoice>;

fn expand(owner_home: &Path, path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(inside) => owner_home.join(inside),
        None => PathBuf::from(path),
    }
}

fn within(store: &Path, relative: &str) -> PathBuf {
    if relative == "." {
        store.to_owned()
    } else {
        store.join(relative)
    }
}

pub(super) fn is_in_catalog(owner_home: &Path, path: &Path) -> bool {
    catalog()
        .stores
        .iter()
        .any(|store| expand(owner_home, &store.path) == path)
}

pub(super) fn effective(owner_home: &Path, choices: &OwnerChoices) -> Vec<ToolStore> {
    let removed = |path: &Path| choices.get(path) == Some(&OwnerChoice::Removed);
    let listed = catalog()
        .stores
        .iter()
        .map(|store| (store.kind.clone(), expand(owner_home, &store.path)))
        .filter(|(_, path)| !removed(path))
        .map(|(kind, path)| (kind, path, ToolStoreSource::Catalog));
    let added = choices
        .iter()
        .filter(|(_, choice)| **choice == OwnerChoice::Added)
        .map(|(path, _)| ("owner".to_owned(), path.clone(), ToolStoreSource::Owner));
    listed
        .chain(added)
        .map(|(kind, path, source)| ToolStore {
            kind,
            is_present: path.is_dir(),
            path,
            source,
        })
        .collect()
}

pub(super) fn admit(owner_home: &Path, state: &Path, path: &Path) -> Result<()> {
    let refused = |reason: &str| {
        Err(HarnessError::Invalid(format!(
            "{} cannot be a tool store: {reason}",
            path.display()
        )))
    };
    if !path.is_absolute() {
        return refused("it is not an absolute path");
    }
    let Ok(real) = path.canonicalize() else {
        return refused("it does not exist");
    };
    if !real.is_dir() {
        return refused("it is not a folder");
    }
    let home = owner_home
        .canonicalize()
        .unwrap_or_else(|_| owner_home.to_owned());
    if home.starts_with(&real) {
        return refused("it is your home or holds it");
    }
    if state.starts_with(&real) || real.starts_with(state) {
        return refused("it holds or lies inside the Goblins state folder");
    }
    for secret in &catalog().never_mounted {
        let secret = expand(owner_home, secret);
        let secret_real = secret.canonicalize().unwrap_or_else(|_| secret.clone());
        for (folder, credentials) in [(path, &secret), (real.as_path(), &secret_real)] {
            if credentials.starts_with(folder) || folder.starts_with(credentials) {
                return refused(&format!("it holds or lies inside {}", secret.display()));
            }
        }
    }
    Ok(())
}

fn matching(folder: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut found = vec![folder.to_owned()];
    for part in pattern.split('/') {
        found = found
            .into_iter()
            .flat_map(|path| match part {
                "*" => std::fs::read_dir(&path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path())
                    .collect(),
                _ => vec![path.join(part)],
            })
            .collect();
    }
    found.retain(|path| path.symlink_metadata().is_ok());
    found
}

pub(super) fn mounts(
    owner_home: &Path,
    state: &Path,
    choices: &OwnerChoices,
) -> Result<ToolMounts> {
    let mut mounts = ToolMounts::default();
    for store in effective(owner_home, choices) {
        if !store.is_present {
            continue;
        }
        admit(owner_home, state, &store.path).map_err(|error| {
            HarnessError::Invalid(format!("{error}; remove it from the tool stores"))
        })?;
        let listed = catalog()
            .stores
            .iter()
            .find(|entry| expand(owner_home, &entry.path) == store.path);
        match listed {
            Some(entry) => {
                for bin in &entry.bin {
                    let folder = within(&store.path, bin);
                    if folder.is_dir() {
                        mounts.bins.push(folder);
                    }
                }
                for (name, relative) in &entry.variables {
                    mounts
                        .variables
                        .insert(name.clone(), within(&store.path, relative));
                }
                for pattern in &entry.hidden {
                    mounts.hidden.extend(matching(&store.path, pattern));
                }
            }
            None if store.path.ends_with("bin") => mounts.bins.push(store.path.clone()),
            None => {}
        }
        mounts.folders.push(store.path);
    }
    Ok(mounts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_or_holds_the_home_the_state_or_credentials_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let state = home.join(".local/state/goblins");
        for folder in [
            ".cargo/bin",
            ".rustup",
            ".local/bin",
            ".ssh",
            ".config/gh/hosts",
            ".local/state/goblins/agents",
            "tools",
        ] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        std::fs::write(home.join(".cargo/credentials.toml"), "stand-in").unwrap();
        for (folder, admitted) in [
            (home.join(".cargo/bin"), true),
            (home.join(".rustup"), true),
            (home.join(".local/bin"), true),
            (home.join("tools"), true),
            (home.clone(), false),
            (root.path().to_owned(), false),
            (home.join(".cargo"), false),
            (home.join(".ssh"), false),
            (home.join(".config"), false),
            (home.join(".config/gh/hosts"), false),
            (state.clone(), false),
            (state.join("agents"), false),
            (home.join(".local"), false),
            (home.join("absent"), false),
            (PathBuf::from("relative/bin"), false),
        ] {
            let found = admit(&home, &state, &folder);

            assert_eq!(found.is_ok(), admitted, "{folder:?}: {found:?}");
        }
    }

    #[test]
    fn every_catalog_store_passes_its_own_rules_and_names_no_credentials() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let state = root.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        for store in &catalog().stores {
            let path = expand(&home, &store.path);
            if path.starts_with(&home) {
                std::fs::create_dir_all(&path).unwrap();
                let found = admit(&home, &state, &path);

                assert!(found.is_ok(), "{}: {found:?}", store.kind);
            }
        }
    }

    #[test]
    fn a_store_brings_its_path_entries_variables_and_hides_credential_files() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let state = root.path().join("state");
        for folder in [
            ".cargo/bin",
            ".rustup",
            ".nvm/versions/node/v22.1.0/etc",
            "tools/bin",
        ] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            home.join(".nvm/versions/node/v22.1.0/etc/npmrc"),
            "stand-in",
        )
        .unwrap();
        let mut choices = OwnerChoices::new();
        choices.insert(home.join("tools/bin"), OwnerChoice::Added);
        choices.insert(home.join(".rustup"), OwnerChoice::Removed);

        let without_rustup = mounts(&home, &state, &choices).unwrap();
        choices.remove(&home.join(".rustup"));
        let with_rustup = mounts(&home, &state, &choices).unwrap();

        assert_eq!(
            without_rustup.folders,
            [
                home.join(".cargo/bin"),
                home.join(".nvm/versions"),
                home.join("tools/bin")
            ]
        );
        assert_eq!(
            without_rustup.bins,
            [home.join(".cargo/bin"), home.join("tools/bin")]
        );
        assert_eq!(
            without_rustup.hidden,
            [home.join(".nvm/versions/node/v22.1.0/etc/npmrc")]
        );
        assert!(without_rustup.variables.is_empty());
        assert_eq!(
            with_rustup.variables.get("RUSTUP_HOME"),
            Some(&home.join(".rustup"))
        );
    }
}
