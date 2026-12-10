//! What agents can write on this machine, as the sandbox mounts it, so that a
//! card never runs something an agent can change after the owner read it.

use super::{CardError, run::MAX_FOLDER_BYTES, text::token};
use crate::{
    controller::{executable_path, is_executable},
    harness::{ChatLaunch, Writable, chat_launches, writable},
    state::StateStore,
};
use std::path::{Component, Path, PathBuf};

pub(super) struct Reach {
    asker: ChatLaunch,
    agent_folders: Vec<PathBuf>,
}

/// The path as the system would reach it: links resolved as far as it exists.
fn settled(path: &Path) -> PathBuf {
    let resolved = path.ancestors().find_map(|ancestor| {
        let rest = path.strip_prefix(ancestor).ok()?;
        Some(ancestor.canonicalize().ok()?.join(rest))
    });
    let mut settled = PathBuf::new();
    for component in resolved.as_deref().unwrap_or(path).components() {
        match component {
            Component::ParentDir => {
                settled.pop();
            }
            Component::CurDir => {}
            other => settled.push(other),
        }
    }
    settled
}

fn shown(what: &str, path: &Path) -> Result<(), CardError> {
    let text = path
        .to_str()
        .ok_or_else(|| CardError::Invalid(format!("{what} must be a UTF-8 path")))?;
    token(what, text, MAX_FOLDER_BYTES)
}

impl Reach {
    pub(super) async fn of(
        store: &StateStore,
        state_dir: &Path,
        chat_id: &str,
    ) -> Result<Self, CardError> {
        let (launches, projects) = store
            .call(|db, _| {
                let projects = db
                    .prepare("SELECT cwd FROM projects_v1")?
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((chat_launches(db)?, projects))
            })
            .await?;
        let mut agent_folders = vec![state_dir.to_owned()];
        agent_folders.extend(projects.into_iter().map(PathBuf::from));
        let mut asker = None;
        for (id, launch) in launches {
            if let Writable::Folder(folder) = writable(launch.mode, &launch.cwd) {
                agent_folders.push(folder.to_owned());
            }
            if id == chat_id {
                asker = Some(launch);
            }
        }
        Ok(Self {
            asker: asker.ok_or_else(|| {
                CardError::Invalid(
                    "the engine has no record of the asking conversation, so it cannot tell what that conversation may write".into(),
                )
            })?,
            agent_folders: agent_folders.iter().map(|folder| settled(folder)).collect(),
        })
    }

    fn asker_writes(&self, path: &Path) -> bool {
        match writable(self.asker.mode, &self.asker.cwd) {
            Writable::Everything => true,
            Writable::Folder(folder) => path.starts_with(settled(folder)),
            Writable::Nothing => false,
        }
    }

    fn asker_writes_within(&self, folder: &Path) -> bool {
        matches!(
            writable(self.asker.mode, &self.asker.cwd),
            Writable::Folder(written) if settled(written).starts_with(folder)
        )
    }

    fn agents_write(&self, path: &Path) -> bool {
        self.agent_folders
            .iter()
            .any(|folder| path.starts_with(folder))
    }

    pub(super) fn folder(&self, named: &str) -> Result<PathBuf, CardError> {
        let folder = Path::new(named)
            .canonicalize()
            .map_err(|_| CardError::Invalid("the folder does not exist".into()))?;
        if !folder.is_dir() {
            return Err(CardError::Invalid("the folder must be a directory".into()));
        }
        shown("the folder", &folder)?;
        if self.asker_writes(&folder) || self.asker_writes_within(&folder) {
            return Err(CardError::Invalid(
                "the asking agent can write this folder, so what runs there could change after the owner reads the card; name a folder it cannot write".into(),
            ));
        }
        Ok(folder)
    }

    /// The engine's search path without the entries that would let a file an
    /// agent wrote answer to a program's name.
    pub(super) fn search_path(&self) -> Vec<PathBuf> {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|directory| directory.is_absolute() && !self.agents_write(&settled(directory)))
            .collect()
    }

    pub(super) fn program(&self, argv: &[String], folder: &Path) -> Result<PathBuf, CardError> {
        let missing =
            || CardError::Invalid("the program does not exist or cannot be executed".into());
        let named = Path::new(&argv[0]);
        let found = if named.components().count() > 1 {
            folder.join(named)
        } else {
            self.search_path()
                .into_iter()
                .map(|directory| directory.join(named))
                .find(|candidate| is_executable(candidate))
                .ok_or_else(missing)?
        };
        let program = executable_path(&found, folder).map_err(|_| missing())?;
        shown("the program", &program)?;
        if self.agents_write(&program) {
            return Err(CardError::Invalid(format!(
                "an agent can write {}, so what runs could change after the owner reads the card",
                program.display()
            )));
        }
        for argument in &argv[1..] {
            let value = argument.split_once('=').map(|(_, value)| value);
            for named in std::iter::once(argument.as_str()).chain(value) {
                if self.asker_writes(&settled(&folder.join(named))) {
                    return Err(CardError::Invalid(format!(
                        "the asking agent can write what the argument {argument} names, so it could change after the owner reads the card"
                    )));
                }
            }
        }
        Ok(program)
    }
}
