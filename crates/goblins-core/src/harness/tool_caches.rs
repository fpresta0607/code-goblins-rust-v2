use super::types::*;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    caches: Vec<CatalogCache>,
    worktree_folders: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheKind {
    BuildCaches,
    PackageStores,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogCache {
    #[serde(rename = "tool")]
    _tool: String,
    variable: String,
    folder: String,
    kind: CacheKind,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../catalog/tool-caches.json"))
            .expect("the embedded tool cache catalog parses")
    })
}

pub const CACHES: &str = "caches";

pub fn worktree_folders() -> Vec<&'static str> {
    catalog()
        .worktree_folders
        .iter()
        .map(String::as_str)
        .collect()
}

pub fn kind_of(folder: &str) -> Option<CacheKind> {
    catalog()
        .caches
        .iter()
        .find(|cache| cache.folder == folder)
        .map(|cache| cache.kind)
}

fn project_of_worktree(state: &Path, cwd: &Path) -> Option<String> {
    let inside = cwd.strip_prefix(state.join("worktrees")).ok()?;
    let mut parts = inside.components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(project)), Some(Component::Normal(_))) => {
            let project = project.to_str()?;
            crate::projects::validate_id(project).ok()?;
            Some(project.to_owned())
        }
        _ => None,
    }
}

pub(crate) fn for_worktree(state: &Path, cwd: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let Some(project) = project_of_worktree(state, cwd) else {
        return Ok(BTreeMap::new());
    };
    let mut caches = BTreeMap::new();
    for cache in &catalog().caches {
        let folder = state.join(CACHES).join(&project).join(&cache.folder);
        crate::controller::private_dir(&folder)
            .map_err(|error| HarnessError::Invalid(error.to_string()))?;
        if folder.canonicalize()? != folder {
            return Err(HarnessError::Invalid(format!(
                "{} leads through a link, so it is not shared as a cache",
                folder.display()
            )));
        }
        caches.insert(cache.variable.clone(), folder);
    }
    Ok(caches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_worktrees_share_one_store_and_another_project_keeps_its_own() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().canonicalize().unwrap();

        let first = for_worktree(&state, &state.join("worktrees/shop/task-1/web")).unwrap();
        let second = for_worktree(&state, &state.join("worktrees/shop/task-2")).unwrap();
        let other = for_worktree(&state, &state.join("worktrees/blog/task-3")).unwrap();
        let checkout = for_worktree(&state, Path::new("/srv/checkout")).unwrap();
        let project_folder = for_worktree(&state, &state.join("worktrees/shop")).unwrap();

        assert_eq!(first, second);
        assert_eq!(
            first["CARGO_TARGET_DIR"],
            state.join("caches/shop/cargo-target")
        );
        assert!(first["CARGO_TARGET_DIR"].is_dir());
        assert_ne!(first["CARGO_TARGET_DIR"], other["CARGO_TARGET_DIR"]);
        assert_eq!(first.len(), catalog().caches.len());
        assert!(checkout.is_empty());
        assert!(project_folder.is_empty());
        let tools = ToolMounts {
            caches: first.clone(),
            ..ToolMounts::default()
        };
        let mut args = Vec::new();
        super::super::sandbox::tool_arguments(&mut args, &tools, &[]);
        let cache = first["npm_config_cache"].to_string_lossy().into_owned();
        assert!(
            args.windows(3)
                .any(|window| window == ["--bind", cache.as_str(), cache.as_str()]),
            "{args:?}"
        );
        assert!(
            args.windows(3)
                .any(|window| window == ["--setenv", "npm_config_cache", cache.as_str()]),
            "{args:?}"
        );
    }

    #[test]
    fn a_cache_folder_that_became_a_link_is_never_shared() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let state = root.path().canonicalize().unwrap();
        std::fs::create_dir_all(state.join("caches/shop")).unwrap();
        std::os::unix::fs::symlink(outside.path(), state.join("caches/shop/cargo-target")).unwrap();

        let refused = for_worktree(&state, &state.join("worktrees/shop/task-1"));

        assert!(refused.is_err(), "{refused:?}");
    }

    #[test]
    fn every_cache_names_its_own_folder_and_variable() {
        let caches = &catalog().caches;
        for (index, cache) in caches.iter().enumerate() {
            assert!(crate::projects::validate_id(&cache.folder).is_ok());
            assert!(caches[..index].iter().all(
                |earlier| earlier.folder != cache.folder && earlier.variable != cache.variable
            ));
        }
    }
}
