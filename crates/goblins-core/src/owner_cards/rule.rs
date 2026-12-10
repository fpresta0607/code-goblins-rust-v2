use super::{
    reach::{Reach, Walked},
    run::MAX_FOLDER_BYTES,
    text::token,
};
use crate::{
    child_process::BASE_ENVIRONMENT,
    controller::is_executable,
    harness::{ChatLaunch, SandboxMode, Writable, chat_launches, writable},
    state::{Result as StateResult, StateError},
};
use rusqlite::Connection;
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

const SCRIPT_LINE_BYTES: u64 = 256;
const MAX_INTERPRETERS: usize = 4;

pub(super) struct Rule {
    reach: Reach,
    asker: ChatLaunch,
}

pub(super) struct Accepted {
    pub(super) program: PathBuf,
    pub(super) folder: PathBuf,
    pub(super) environment: BTreeMap<String, String>,
}

fn shown(what: &str, path: &Path) -> Result<(), String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{what} must be a UTF-8 path"))?;
    token(what, text, MAX_FOLDER_BYTES).map_err(|error| error.to_string())
}

fn settled(path: &Path) -> PathBuf {
    let mut settled = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                settled.pop();
            }
            other => settled.push(other),
        }
    }
    settled
}

fn written(path: &Path) -> String {
    format!(
        "an agent can write {}, so what runs could change after the owner reads the card",
        path.display()
    )
}

impl Rule {
    pub(super) fn read(db: &Connection, state_dir: &Path, chat_id: &str) -> StateResult<Self> {
        let asker = chat_launches(db)?
            .into_iter()
            .find_map(|(id, launch)| (id == chat_id).then_some(launch))
            .ok_or_else(|| {
                StateError::InvalidInput(
                    "the engine has no record of the asking conversation, so it cannot tell what that conversation may write".into(),
                )
            })?;
        Ok(Self {
            reach: Reach::read(db, state_dir)?,
            asker,
        })
    }

    pub(super) fn accept(&self, argv: &[String], folder: &str) -> Result<Accepted, String> {
        if self.asker.mode == SandboxMode::FullAccess {
            return Err(
                "the asking conversation has full access, so it can write anything, and no run it asks for can be trusted".into(),
            );
        }
        let folder = self.folder(folder)?;
        let search_path = self.search_path();
        let program = self.program(&argv[0], &folder, &search_path)?;
        self.arguments(&argv[1..], &folder)?;
        let mut environment: BTreeMap<String, String> = BASE_ENVIRONMENT
            .into_iter()
            .filter_map(|name| Some((name.to_owned(), std::env::var(name).ok()?)))
            .collect();
        let search_path = std::env::join_paths(search_path).map_err(|error| error.to_string())?;
        environment.insert("PATH".into(), search_path.to_string_lossy().into_owned());
        Ok(Accepted {
            program,
            folder,
            environment,
        })
    }

    fn asker_writes(&self, path: &Path) -> bool {
        match writable(self.asker.mode, &self.asker.cwd) {
            Writable::Everything => true,
            Writable::Folder(folder) => path.starts_with(folder),
            Writable::Nothing => false,
        }
    }

    fn folder(&self, named: &str) -> Result<PathBuf, String> {
        let Walked::Outside(folder) = self.reach.walk(Path::new(named))? else {
            return Err(format!(
                "an agent can write the folder {named}, so what runs there could change after the owner reads the card; name a folder no agent writes"
            ));
        };
        if !folder.is_dir() {
            return Err("the folder must be a directory that exists".into());
        }
        shown("the folder", &folder)?;
        if self.reach.holds_a_root(&folder) {
            return Err(format!(
                "an agent can write a folder inside {named}, so what runs there could change after the owner reads the card; name a folder that holds none"
            ));
        }
        Ok(folder)
    }

    fn search_path(&self) -> Vec<PathBuf> {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|directory| {
                directory.is_absolute()
                    && matches!(self.reach.walk(directory), Ok(Walked::Outside(_)))
            })
            .collect()
    }

    fn outside(&self, path: &Path) -> Result<PathBuf, String> {
        match self.reach.walk(path)? {
            Walked::Inside => Err(written(path)),
            Walked::Outside(real) => Ok(real),
        }
    }

    fn program(
        &self,
        typed: &str,
        folder: &Path,
        search_path: &[PathBuf],
    ) -> Result<PathBuf, String> {
        let missing = || "the program does not exist or cannot be executed".to_owned();
        let found = if typed.starts_with('/') {
            PathBuf::from(typed)
        } else if typed.contains('/') {
            return Err("name the program by its bare name or by its absolute path".into());
        } else {
            search_path
                .iter()
                .map(|directory| directory.join(typed))
                .find(|candidate| is_executable(candidate))
                .ok_or_else(missing)?
        };
        let program = self.outside(&found)?;
        if !is_executable(&program) {
            return Err(missing());
        }
        shown("the program", &program)?;
        self.interpreters(&program, folder, search_path, 0)?;
        Ok(program)
    }

    /// A script runs the interpreter its first line names, which has to pass the
    /// same checks as the program.
    fn interpreters(
        &self,
        program: &Path,
        folder: &Path,
        search_path: &[PathBuf],
        depth: usize,
    ) -> Result<(), String> {
        let mut head = Vec::new();
        File::open(program)
            .and_then(|file| file.take(SCRIPT_LINE_BYTES).read_to_end(&mut head))
            .map_err(|_| {
                format!(
                    "{} cannot be read, so the engine cannot tell what it runs",
                    program.display()
                )
            })?;
        let Some(line) = head.strip_prefix(b"#!") else {
            return Ok(());
        };
        let line = line.split(|byte| *byte == b'\n').next().unwrap_or_default();
        let line = String::from_utf8_lossy(line);
        let (named, rest) = line
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((line.trim(), ""));
        if !named.starts_with('/') || depth == MAX_INTERPRETERS {
            return Err(format!(
                "{} names no interpreter the engine can check",
                program.display()
            ));
        }
        let interpreter = self.outside(Path::new(named))?;
        self.interpreters(&interpreter, folder, search_path, depth + 1)?;
        let words: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
        if interpreter.file_name().is_some_and(|name| name == "env")
            && let Some(found) = words
                .iter()
                .find(|word| !word.starts_with('-') && !word.contains('='))
        {
            self.program(found, folder, search_path)?;
        }
        self.arguments(&words, folder)
    }

    fn arguments(&self, arguments: &[String], folder: &Path) -> Result<(), String> {
        for argument in arguments {
            let value = argument.split_once('=').map(|(_, value)| value);
            for named in std::iter::once(argument.as_str()).chain(value) {
                if self.asker_writes(&settled(&folder.join(named))) {
                    return Err(format!(
                        "the asking agent can write what the argument {argument} names, so it could change after the owner reads the card"
                    ));
                }
            }
        }
        Ok(())
    }
}
