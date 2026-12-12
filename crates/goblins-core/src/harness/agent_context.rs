use super::{sandbox::SandboxedCommand, types::*};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Paths {
    rules: String,
    skills: String,
    empty_directories: Vec<String>,
    empty_files: Vec<String>,
}

pub(super) fn shared_text(state: &Path, relative: &str) -> Result<Option<String>> {
    use std::io::Read;
    const MAX_FILE_BYTES: u64 = 16 * 1024;
    let Some((directory, name)) = crate::housekeeping::parent_of(state, relative)? else {
        return Ok(None);
    };
    match directory.symlink_metadata(name) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(HarnessError::Invalid(
                "shared instructions must be regular files".into(),
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match directory.open_with(Path::new(name), &options) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Err(HarnessError::Invalid(
            "shared instructions must be a regular file of at most 16 KiB".into(),
        ));
    }
    let mut rules = String::new();
    file.take(MAX_FILE_BYTES + 1).read_to_string(&mut rules)?;
    if rules.len() as u64 > MAX_FILE_BYTES || rules.contains('\0') {
        return Err(HarnessError::Invalid("invalid shared instructions".into()));
    }
    Ok((!rules.trim().is_empty()).then_some(rules))
}

fn target(home: &Path, relative: &str) -> Result<PathBuf> {
    let mut path = home.to_owned();
    if relative.is_empty() {
        return Err(HarnessError::Invalid("empty context path".into()));
    }
    for part in Path::new(relative).components() {
        let Component::Normal(name) = part else {
            return Err(HarnessError::Invalid(
                "context paths must stay inside the account home".into(),
            ));
        };
        path.push(name);
        match path.symlink_metadata() {
            Ok(info) if info.is_symlink() => {
                return Err(HarnessError::Invalid("linked context path".into()));
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

pub(super) fn mount(
    launch: &mut SandboxedCommand,
    home: Option<&Path>,
    instructions: &AcpInstructions,
) -> Result<()> {
    crate::delivery_policy::validate_skills(&instructions.skills)?;
    for skill in &instructions.skills {
        let path = Path::new("/run/goblins/skills")
            .join(&skill.name)
            .join("SKILL.md");
        launch.context_files.insert(path, skill.body.clone());
    }
    let Some(home) = home else {
        return Ok(());
    };
    let agent = home
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| HarnessError::Invalid("invalid agent home".into()))?;
    let catalog: BTreeMap<String, Paths> =
        serde_json::from_str(include_str!("../../catalog/agent-context.json"))?;
    let Some(paths) = agent
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| catalog.get(name))
    else {
        return Ok(());
    };
    let state = agent
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| HarnessError::Invalid("invalid agent folder".into()))?;
    let mut masks = Vec::new();
    for relative in paths.empty_directories.iter().chain([&paths.skills]) {
        let path = target(home, relative)?;
        masks.extend(["--tmpfs".to_owned(), path.to_string_lossy().into_owned()]);
    }
    let position = launch.options_end;
    launch.options_end += masks.len();
    launch.args.splice(position..position, masks);
    for relative in &paths.empty_files {
        let text = if relative.ends_with(".json") {
            "{}"
        } else {
            ""
        };
        launch
            .context_files
            .insert(target(home, relative)?, text.to_owned());
    }
    launch.context_files.insert(
        target(home, &paths.rules)?,
        instructions.owner_rules.clone().unwrap_or_default(),
    );
    let root = crate::housekeeping::open_root(state)?;
    let directory = match crate::housekeeping::open_folder(&root, Path::new("shared"))
        .and_then(|shared| crate::housekeeping::open_folder(&shared, Path::new("skills")))
    {
        Ok(directory) => directory,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let mut total = 0;
    for (index, entry) in directory.entries()?.enumerate() {
        if index >= 32 {
            return Err(HarnessError::Invalid("more than 32 shared skills".into()));
        }
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| HarnessError::Invalid("invalid skill name".into()))?;
        super::validate_id(&name)?;
        let text = shared_text(state, &format!("shared/skills/{name}/SKILL.md"))?
            .ok_or_else(|| HarnessError::Invalid("missing shared skill instructions".into()))?;
        total += text.len();
        if total > 128 * 1024 {
            return Err(HarnessError::Invalid("shared skills exceed 128 KiB".into()));
        }
        let path = home.join(&paths.skills).join(name).join("SKILL.md");
        launch.context_files.insert(path, text);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn context_rejects_paths_outside_the_account_and_changed_stage_skills() {
        let root = tempfile::tempdir().unwrap();
        for path in ["", "../other", "skills/../../outside", "/absolute"] {
            assert!(target(root.path(), path).is_err());
        }
        let mut skills = crate::delivery_policy::freeze_skills(None, "project", &[]).unwrap();
        skills[0].body.push_str("Changed");
        let instructions = AcpInstructions {
            role: "worker".into(),
            owner_rules: None,
            skills,
        };
        let mut command = launch();
        assert!(mount(&mut command, None, &instructions).is_err());
        assert!(command.context_files.is_empty());
    }

    fn launch() -> SandboxedCommand {
        SandboxedCommand {
            executable: "bwrap".into(),
            args: vec!["--".into()],
            is_contained: true,
            is_terminal: false,
            options_end: 0,
            environment: BTreeMap::new(),
            context_files: BTreeMap::new(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn shared_context_uses_only_reviewed_files_and_the_launching_account() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared/skills/notes");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join("SKILL.md"), "Read notes").unwrap();
        fs::write(shared.join("hooks.json"), "unreviewed").unwrap();
        let instructions = AcpInstructions {
            role: "worker".into(),
            owner_rules: Some("Rules".into()),
            skills: Vec::new(),
        };
        for (agent, rules, skills, settings) in [
            (
                "codex-acp",
                ".codex/AGENTS.md",
                ".agents/skills",
                ".codex/config.toml",
            ),
            (
                "claude-acp",
                ".claude/CLAUDE.md",
                ".claude/skills",
                ".claude/settings.json",
            ),
            (
                "pi-acp",
                ".pi/agent/AGENTS.md",
                ".pi/agent/skills",
                ".pi/agent/settings.json",
            ),
        ] {
            for account in ["first", "second"] {
                let home =
                    super::super::sandbox::agent_home(&root.path().join("agents"), agent, account);
                fs::create_dir_all(home.join(settings).parent().unwrap()).unwrap();
                fs::write(home.join(settings), "ambient connector").unwrap();
                let mut command = launch();
                mount(&mut command, Some(&home), &instructions).unwrap();
                assert!(
                    command
                        .context_files
                        .keys()
                        .all(|path| path.starts_with(&home))
                );
                assert_eq!(command.context_files[&home.join(rules)], "Rules");
                assert_eq!(
                    command.context_files[&home.join(skills).join("notes/SKILL.md")],
                    "Read notes"
                );
                assert!(
                    !command
                        .context_files
                        .values()
                        .any(|value| value.contains("unreviewed"))
                );
                assert!(matches!(
                    command.context_files[&home.join(settings)].as_str(),
                    "" | "{}"
                ));
                assert_eq!(
                    fs::read_to_string(home.join(settings)).unwrap(),
                    "ambient connector"
                );
                assert_eq!(command.args[command.options_end], "--");
            }
        }
        let home = root.path().join("agents/codex-acp/home/first");
        std::os::unix::fs::symlink(root.path(), home.join(".agents")).unwrap();
        assert!(mount(&mut launch(), Some(&home), &instructions).is_err());
        let home = root.path().join("agents/codex-acp/home/second");
        fs::remove_file(shared.join("SKILL.md")).unwrap();
        std::os::unix::fs::symlink(shared.join("hooks.json"), shared.join("SKILL.md")).unwrap();
        assert!(mount(&mut launch(), Some(&home), &instructions).is_err());
    }
}
