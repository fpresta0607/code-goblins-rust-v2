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

pub(super) struct Boundaries<'a> {
    pub owner_home: &'a Path,
    pub state: &'a Path,
    pub projects: &'a [PathBuf],
}

const ALLOWED_ROOTS: [&str; 2] = ["/opt", "/usr/local"];
const SYSTEM_ROOTS: [&str; 7] = ["/proc", "/sys", "/dev", "/run", "/etc", "/var", "/mnt"];
const MAX_STORES: usize = 32;
const MAX_STORE_PATH: usize = 1024;

pub(super) fn within_count(stores: usize) -> Result<()> {
    if stores > MAX_STORES {
        return Err(HarnessError::Invalid(format!(
            "there can be at most {MAX_STORES} tool stores; remove one before adding another"
        )));
    }
    Ok(())
}

pub(super) fn admit(bounds: &Boundaries, path: &Path) -> Result<PathBuf> {
    let refused = |reason: &str| {
        Err(HarnessError::Invalid(format!(
            "{} cannot be a tool store: {reason}",
            path.display()
        )))
    };
    let is_system = |folder: &Path| {
        folder == Path::new("/")
            || folder == Path::new("/home")
            || SYSTEM_ROOTS.iter().any(|root| folder.starts_with(root))
    };
    if !path.is_absolute() || path.as_os_str().len() > MAX_STORE_PATH {
        return refused("it is not an absolute path of at most 1024 bytes");
    }
    if is_system(path) {
        return refused("it is or lies inside a system folder");
    }
    let Ok(real) = path.canonicalize() else {
        return refused("it does not exist");
    };
    if !real.is_dir() {
        return refused("it is not a folder");
    }
    if is_system(&real) {
        return refused("it leads into a system folder");
    }
    let home = bounds
        .owner_home
        .canonicalize()
        .unwrap_or_else(|_| bounds.owner_home.to_owned());
    let is_allowed = (real.starts_with(&home) && real != home)
        || ALLOWED_ROOTS
            .iter()
            .any(|root| real.starts_with(root) && real != Path::new(root));
    if !is_allowed {
        return refused("a tool store lies inside your home, /opt or /usr/local");
    }
    let overlaps = |other: &Path| real.starts_with(other) || other.starts_with(&real);
    if overlaps(bounds.state) {
        return refused("it holds or lies inside the Goblins state folder");
    }
    if let Some(project) = bounds.projects.iter().find(|project| overlaps(project)) {
        return refused(&format!(
            "it is, holds or lies inside the registered project {}",
            project.display()
        ));
    }
    for secret in &catalog().never_mounted {
        let secret = expand(bounds.owner_home, secret);
        let secret_real = secret.canonicalize().unwrap_or_else(|_| secret.clone());
        for (folder, credentials) in [(path, &secret), (real.as_path(), &secret_real)] {
            if credentials.starts_with(folder) || folder.starts_with(credentials) {
                return refused(&format!("it holds or lies inside {}", secret.display()));
            }
        }
    }
    Ok(real)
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

pub(super) fn mounts(bounds: &Boundaries, choices: &OwnerChoices) -> Result<ToolMounts> {
    let stores = effective(bounds.owner_home, choices);
    within_count(stores.len())?;
    let mut mounts = ToolMounts::default();
    for store in stores.into_iter().filter(|store| store.is_present) {
        let real = admit(bounds, &store.path).map_err(|error| {
            HarnessError::Invalid(format!("{error}; remove it from the tool stores"))
        })?;
        let listed = catalog()
            .stores
            .iter()
            .find(|entry| expand(bounds.owner_home, &entry.path) == store.path);
        match listed {
            Some(entry) => {
                for bin in &entry.bin {
                    let folder = within(&real, bin);
                    if folder.is_dir() {
                        mounts.bins.push(folder);
                    }
                }
                for (name, relative) in &entry.variables {
                    mounts
                        .variables
                        .insert(name.clone(), within(&real, relative));
                }
                for pattern in &entry.hidden {
                    mounts.hidden.extend(matching(&real, pattern));
                }
            }
            None if real.ends_with("bin") => mounts.bins.push(real.clone()),
            None => {}
        }
        mounts.folders.push(real);
    }
    Ok(mounts)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn bounds<'a>(home: &'a Path, state: &'a Path, projects: &'a [PathBuf]) -> Boundaries<'a> {
        Boundaries {
            owner_home: home,
            state,
            projects,
        }
    }

    #[test]
    fn a_tool_store_lies_inside_the_home_opt_or_usr_local_and_nowhere_dangerous() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let state = home.join(".local/state/goblins");
        let project = home.join("work/shop");
        for folder in [
            ".cargo/bin",
            ".rustup",
            ".local/bin",
            ".ssh",
            ".config/gh/hosts",
            ".config/google-chrome/Default",
            ".mozilla/firefox",
            "Documents/tools",
            ".local/state/goblins/agents",
            "work/shop/.git",
            "tools",
        ] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        std::os::unix::fs::symlink("/etc", home.join("leads-out")).unwrap();
        std::os::unix::fs::symlink(&home, home.join("leads-home")).unwrap();
        let uid = std::fs::metadata("/proc/self")
            .map(|found| std::os::unix::fs::MetadataExt::uid(&found));
        let user_runtime = PathBuf::from(format!("/run/user/{}", uid.unwrap()));
        let projects = [project.clone()];
        for (folder, admitted) in [
            (home.join(".cargo/bin"), true),
            (home.join(".rustup"), true),
            (home.join(".local/bin"), true),
            (home.join("tools"), true),
            (PathBuf::from("/proc"), false),
            (PathBuf::from("/proc/self"), false),
            (user_runtime, false),
            (PathBuf::from("/mnt/c"), false),
            (PathBuf::from("/etc"), false),
            (PathBuf::from("/home"), false),
            (PathBuf::from("/"), false),
            (PathBuf::from("/usr/local"), false),
            (home.clone(), false),
            (root.path().to_owned(), false),
            (home.join("leads-out"), false),
            (home.join("leads-home"), false),
            (project.clone(), false),
            (project.join(".git"), false),
            (home.join("work"), false),
            (home.join(".cargo"), false),
            (home.join(".ssh"), false),
            (home.join(".config/gh/hosts"), false),
            (home.join(".config/google-chrome/Default"), false),
            (home.join(".mozilla/firefox"), false),
            (home.join("Documents/tools"), false),
            (state.clone(), false),
            (state.join("agents"), false),
            (home.join("absent"), false),
            (PathBuf::from("relative/bin"), false),
            (home.join("x".repeat(1100)), false),
        ] {
            let found = admit(&bounds(&home, &state, &projects), &folder);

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
                let found = admit(&bounds(&home, &state, &[]), &path);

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
        let home = home.canonicalize().unwrap();
        let mut choices = OwnerChoices::new();
        choices.insert(home.join("tools/bin"), OwnerChoice::Added);
        choices.insert(home.join(".rustup"), OwnerChoice::Removed);

        let without_rustup = mounts(&bounds(&home, &state, &[]), &choices).unwrap();
        choices.remove(&home.join(".rustup"));
        let with_rustup = mounts(&bounds(&home, &state, &[]), &choices).unwrap();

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

    #[test]
    fn a_store_is_bound_where_its_link_led_when_it_was_admitted() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home").join("owner");
        let state = root.path().join("state");
        for folder in ["first-tools", "second-tools"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        std::fs::create_dir_all(&state).unwrap();
        let home = home.canonicalize().unwrap();
        let link = home.join("tools");
        std::os::unix::fs::symlink(home.join("first-tools"), &link).unwrap();
        let mut choices = OwnerChoices::new();
        choices.insert(link.clone(), OwnerChoice::Added);

        let admitted = mounts(&bounds(&home, &state, &[]), &choices).unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("/etc", &link).unwrap();
        let swapped = mounts(&bounds(&home, &state, &[]), &choices);

        assert_eq!(admitted.folders, [home.join("first-tools")]);
        assert!(swapped.is_err(), "{swapped:?}");
    }

    #[test]
    fn there_are_at_most_thirty_two_tool_stores() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let state = root.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let mut choices = OwnerChoices::new();
        let room = MAX_STORES - catalog().stores.len();
        for index in 0..=room {
            let folder = home.join(format!("tools-{index}"));
            std::fs::create_dir_all(&folder).unwrap();
            choices.insert(folder, OwnerChoice::Added);
        }

        let over = mounts(&bounds(&home, &state, &[]), &choices);
        choices.pop_last();
        let full = mounts(&bounds(&home, &state, &[]), &choices);

        assert!(over.unwrap_err().to_string().contains("at most 32"));
        assert!(full.is_ok(), "{full:?}");
    }
}
