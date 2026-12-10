use super::{
    reach::{Reach, Walked, is_name_byte},
    run::MAX_FOLDER_BYTES,
    text::token,
};
use crate::{
    controller::is_executable,
    harness::{ChatLaunch, SandboxMode, chat_launches},
    state::{Result as StateResult, StateError},
};
use rusqlite::Connection;
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// Shells, launchers and interpreters, which run text they are handed, where
/// a path can be built that no check sees.
const TEXT_PROGRAMS: [&str; 65] = [
    "ash",
    "bash",
    "busybox",
    "csh",
    "dash",
    "fish",
    "ksh",
    "mksh",
    "rbash",
    "sh",
    "tcsh",
    "toybox",
    "zsh",
    "chroot",
    "chrt",
    "env",
    "find",
    "flock",
    "gdb",
    "ionice",
    "ltrace",
    "nice",
    "nohup",
    "nsenter",
    "parallel",
    "runuser",
    "screen",
    "script",
    "setpriv",
    "setsid",
    "ssh",
    "stdbuf",
    "strace",
    "su",
    "systemd-run",
    "taskset",
    "time",
    "timeout",
    "tmux",
    "unshare",
    "watch",
    "xargs",
    "awk",
    "bun",
    "cmd",
    "deno",
    "expect",
    "gawk",
    "lua",
    "luajit",
    "mawk",
    "nawk",
    "node",
    "nodejs",
    "perl",
    "php",
    "powershell",
    "pwsh",
    "pypy",
    "python",
    "rscript",
    "ruby",
    "sed",
    "tclsh",
    "wish",
];
const LOADERS: [&str; 3] = ["ld-linux", "ld-musl", "ld.so"];
const ELEVATORS: [&str; 3] = ["doas", "pkexec", "sudo"];
pub(super) const PASSED_VARIABLES: [&str; 10] = [
    "HOME",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "TERM",
    "COLORTERM",
    "DISPLAY",
    "WAYLAND_DISPLAY",
];
const MAX_NAMED_FOLDERS: usize = 32;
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

/// The environment of a run holds these names and nothing else, so no
/// variable can steer what the program loads or runs.
fn environment(search_path: &[PathBuf]) -> Result<BTreeMap<String, String>, String> {
    let mut environment: BTreeMap<String, String> = PASSED_VARIABLES
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), std::env::var(name).ok()?)))
        .collect();
    let search_path = std::env::join_paths(search_path).map_err(|error| error.to_string())?;
    environment.insert("PATH".into(), search_path.to_string_lossy().into_owned());
    let runtime = format!("/run/user/{}", unsafe { libc::getuid() });
    if Path::new(&runtime).is_dir() {
        environment.insert("XDG_RUNTIME_DIR".into(), runtime);
    }
    Ok(environment)
}

/// Where a leading `~` or `~owner` leads, as programs read it.
fn home_path(ending: &str) -> Option<PathBuf> {
    let after = ending.strip_prefix('~')?;
    let (user, rest) = after.split_once('/').unwrap_or((after, ""));
    let is_owner = user.is_empty() || std::env::var("USER").is_ok_and(|owner| owner == user);
    let home = std::env::var_os("HOME")?;
    is_owner.then(|| PathBuf::from(home).join(rest.trim_start_matches('/')))
}

/// A `$` can name a variable and a `file:` address can spell letters as
/// numbers, and either becomes a path only inside the program.
fn is_expanded_by_programs(argument: &str) -> bool {
    argument.contains('$')
        || (argument.contains('%') && argument.to_ascii_lowercase().contains("file:"))
}

fn takes_text(name: &str) -> bool {
    let family = name
        .strip_suffix(".exe")
        .unwrap_or(name)
        .trim_end_matches(|last: char| last.is_ascii_digit() || last == '.' || last == '-');
    TEXT_PROGRAMS.contains(&family) || LOADERS.iter().any(|loader| name.starts_with(loader))
}

fn holds_parent_component(argument: &str) -> bool {
    let bytes = argument.as_bytes();
    (0..bytes.len()).any(|start| {
        bytes[start..].starts_with(b"..")
            && (start == 0 || bytes[start - 1] != b'.')
            && bytes.get(start + 2).is_none_or(|next| !is_name_byte(*next))
    })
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
        let program = self.command(argv, &folder, &search_path)?;
        self.arguments(&argv[1..], &folder)?;
        Ok(Accepted {
            program,
            folder,
            environment: environment(&search_path)?,
        })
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

    /// The program a command starts, and for one that starts another as an
    /// administrator, that other one too.
    fn command(
        &self,
        argv: &[String],
        folder: &Path,
        search_path: &[PathBuf],
    ) -> Result<PathBuf, String> {
        let program = self.program(&argv[0], folder, search_path)?;
        let names: Vec<String> = [Path::new(&argv[0]), &program]
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .collect();
        if names.iter().any(|name| takes_text(name)) {
            return Err(format!(
                "{} takes a command as text, which can build a path no check can see; run the program itself",
                argv[0]
            ));
        }
        if names.iter().any(|name| ELEVATORS.contains(&name.as_str())) {
            if argv
                .get(1)
                .is_none_or(|next| next.starts_with('-') || next.contains('='))
            {
                return Err(format!(
                    "{} runs here only with the program right after it, with no options and no variables",
                    argv[0]
                ));
            }
            self.command(&argv[1..], folder, search_path)?;
        }
        Ok(program)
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
        if head.starts_with(b"MZ") {
            return Err(format!(
                "{} is a Windows program, which names files in ways these checks cannot read",
                program.display()
            ));
        }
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

    /// A path can be attached to anything in an argument, so every ending of
    /// it is read as one: from the folder, from the root, from home, and from
    /// every folder the arguments themselves name, which a program may move to.
    fn arguments(&self, arguments: &[String], folder: &Path) -> Result<(), String> {
        for argument in arguments {
            if holds_parent_component(argument) {
                return Err(format!(
                    "the argument {argument} holds a .. component, which can reach what an agent writes; write the path in full"
                ));
            }
            if is_expanded_by_programs(argument) {
                return Err(format!(
                    "a program may expand the argument {argument} into a path no check can see; write the path in full"
                ));
            }
        }
        let mut bases = vec![folder.to_owned()];
        let mut next = 0;
        while let Some(base) = bases.get(next).cloned() {
            for argument in arguments {
                for (start, _) in argument.char_indices() {
                    let ending = &argument[start..];
                    let at_home = home_path(ending);
                    if next > 0 && (at_home.is_some() || ending.starts_with('/')) {
                        continue;
                    }
                    let path = at_home.unwrap_or_else(|| base.join(ending));
                    let Walked::Outside(real) = self.reach.walk(&path)? else {
                        return Err(format!(
                            "an agent can write what the argument {argument} names, so it could change after the owner reads the card"
                        ));
                    };
                    if real.join(".").is_dir() && !bases.contains(&real) {
                        if bases.len() == MAX_NAMED_FOLDERS {
                            return Err(
                                "the arguments name too many folders to check each against the others".into(),
                            );
                        }
                        bases.push(real);
                    }
                }
            }
            next += 1;
        }
        Ok(())
    }
}
