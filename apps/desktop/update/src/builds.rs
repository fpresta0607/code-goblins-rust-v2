use crate::{
    Update, Upgrade, Version,
    update::{RECORD_FILE, Unreadable},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const VERSIONS: &str = "versions";
const PARTIAL: &str = ".partial-";
const STATE_COPIES: &str = "state-before-switch";

pub struct Builds {
    root: PathBuf,
}

impl Builds {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn versions(&self) -> PathBuf {
        self.root.join(VERSIONS)
    }

    fn folder(&self, version: &Version) -> PathBuf {
        self.versions().join(version.to_string())
    }

    pub fn read(&self, shell: &Version) -> Result<Update, Unreadable> {
        match fs::read(self.root.join(RECORD_FILE)) {
            Ok(stored) => Update::decode(&stored),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Update::Idle {
                running: shell.clone(),
            }),
            Err(error) => Err(Unreadable::because(error.to_string())),
        }
    }

    pub fn write(&self, update: &Update) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let stored = update.encode().map_err(io::Error::other)?;
        let written = self.root.join(format!("{PARTIAL}{RECORD_FILE}"));
        fs::write(&written, stored)?;
        fs::rename(written, self.root.join(RECORD_FILE))
    }

    pub fn keep(&self, version: &Version, runtime: &Path) -> io::Result<PathBuf> {
        let kept = self.folder(version);
        if kept.is_dir() {
            return Ok(kept);
        }
        let partial = self.versions().join(format!("{PARTIAL}{version}"));
        if partial.exists() {
            fs::remove_dir_all(&partial)?;
        }
        fs::create_dir_all(&partial)?;
        copy_tree(runtime, &partial)?;
        fs::rename(&partial, &kept)?;
        Ok(kept)
    }

    pub fn kept(&self, version: &Version) -> Option<PathBuf> {
        Some(self.folder(version)).filter(|folder| folder.is_dir())
    }

    pub fn state_copy(&self, upgrade: &Upgrade) -> PathBuf {
        self.root.join(STATE_COPIES).join(upgrade.to().to_string())
    }

    pub fn retire_state_copy(&self, upgrade: &Upgrade) -> io::Result<()> {
        let copy = self.state_copy(upgrade);
        if copy.try_exists()? {
            let retired = copy.with_extension(format!(
                "restored-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(io::Error::other)?
                    .as_nanos()
            ));
            fs::rename(copy, retired)?;
        }
        Ok(())
    }

    pub fn keep_installed(
        &self,
        version: &Version,
        runtime: &Path,
        executable: &Path,
    ) -> io::Result<PathBuf> {
        let kept = self.keep(version, runtime)?;
        let shell = kept
            .join("desktop")
            .with_extension(std::env::consts::EXE_EXTENSION);
        let partial = kept.join(".partial-desktop");
        fs::copy(executable, &partial)?;
        fs::rename(partial, &shell)?;
        Ok(shell)
    }

    pub fn tidy(&self, update: &Update, shell: &Version) -> io::Result<()> {
        let needed = match update {
            Update::Idle { .. } | Update::Switched { .. } => None,
            Update::Pending { upgrade, .. }
            | Update::WaitingForQuiet { upgrade }
            | Update::Switching { upgrade } => Some(upgrade.from().to_string()),
            Update::Returned { upgrade, .. } | Update::RolledBack { upgrade, .. } => {
                (upgrade.to() == shell).then(|| upgrade.from().to_string())
            }
        };
        let copies = self.root.join(STATE_COPIES);
        if needed.is_none() && copies.exists() {
            fs::remove_dir_all(copies)?;
        }
        let entries = match fs::read_dir(self.versions()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if needed.as_deref() != entry.file_name().to_str() {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), &target)?;
        } else {
            return Err(io::Error::other(format!(
                "{} is neither a file nor a folder, so the previous build is not kept",
                entry.path().display()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn version(text: &str) -> Version {
        Version::try_from(text.to_string()).expect("a release version")
    }

    fn runtime(folder: &Path, engine: &str) -> PathBuf {
        let runtime = folder.join("runtime");
        fs::create_dir_all(runtime.join("web")).unwrap();
        fs::write(runtime.join("goblinsd"), engine).unwrap();
        fs::write(runtime.join("web/index.html"), "<html>").unwrap();
        runtime
    }

    #[test]
    fn a_missing_record_reads_as_the_shell_idle_at_its_own_version() {
        let folder = TempDir::new().unwrap();
        let builds = Builds::new(folder.path().join("updates"));

        let read = builds.read(&version("2.0.0"));

        assert_eq!(
            read,
            Ok(Update::Idle {
                running: version("2.0.0")
            })
        );
    }

    #[test]
    fn a_written_record_reads_back_and_a_damaged_one_is_an_error() {
        let folder = TempDir::new().unwrap();
        let builds = Builds::new(folder.path().join("updates"));
        let update = Update::RolledBack {
            upgrade: Upgrade::new(version("2.0.0"), version("2.1.0")).unwrap(),
            reason: "the new engine failed its check".into(),
        };

        builds.write(&update).unwrap();
        let read = builds.read(&version("2.0.0"));
        fs::write(folder.path().join("updates").join(RECORD_FILE), "{").unwrap();
        let damaged = builds.read(&version("2.0.0"));

        assert_eq!(read, Ok(update));
        assert!(damaged.is_err());
    }

    #[test]
    fn keeping_a_build_copies_its_runtime_and_survives_the_package_being_replaced() {
        let folder = TempDir::new().unwrap();
        let bundled = runtime(folder.path(), "engine 2.0.0");
        let builds = Builds::new(folder.path().join("updates"));

        let kept = builds.keep(&version("2.0.0"), &bundled).unwrap();
        fs::write(bundled.join("goblinsd"), "engine 2.1.0").unwrap();

        assert_eq!(builds.kept(&version("2.0.0")), Some(kept.clone()));
        assert_eq!(
            fs::read_to_string(kept.join("goblinsd")).unwrap(),
            "engine 2.0.0"
        );
        assert_eq!(
            fs::read_to_string(kept.join("web/index.html")).unwrap(),
            "<html>"
        );
        assert_eq!(builds.kept(&version("2.1.0")), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_kept_engine_stays_executable() {
        use std::os::unix::fs::PermissionsExt;
        let folder = TempDir::new().unwrap();
        let bundled = runtime(folder.path(), "engine 2.0.0");
        fs::set_permissions(bundled.join("goblinsd"), fs::Permissions::from_mode(0o755)).unwrap();
        let builds = Builds::new(folder.path().join("updates"));

        let kept = builds.keep(&version("2.0.0"), &bundled).unwrap();

        let mode = fs::metadata(kept.join("goblinsd"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }

    #[test]
    fn the_kept_shell_engine_and_web_files_survive_replacement_together() {
        let folder = TempDir::new().unwrap();
        let bundled = runtime(folder.path(), "old engine");
        let executable = folder.path().join("desktop");
        fs::write(&executable, "old shell").unwrap();
        let builds = Builds::new(folder.path().join("updates"));

        let shell = builds
            .keep_installed(&version("2.0.0-3"), &bundled, &executable)
            .unwrap();
        fs::write(executable, "new shell").unwrap();
        fs::remove_dir_all(bundled).unwrap();

        let runtime = builds.kept(&version("2.0.0-3")).unwrap();
        assert_eq!(fs::read_to_string(shell).unwrap(), "old shell");
        assert_eq!(
            fs::read_to_string(runtime.join("goblinsd")).unwrap(),
            "old engine"
        );
        assert!(runtime.join("web/index.html").is_file());
    }

    #[test]
    fn retrying_a_release_cannot_restore_data_from_an_earlier_attempt() {
        let folder = TempDir::new().unwrap();
        let builds = Builds::new(folder.path().join("updates"));
        let upgrade = Upgrade::new(version("2.0.0-3"), version("2.0.0-4")).unwrap();
        let copy = builds.state_copy(&upgrade);
        fs::create_dir_all(&copy).unwrap();
        fs::write(copy.join("original"), "before").unwrap();

        builds.retire_state_copy(&upgrade).unwrap();

        assert!(!copy.exists());
        let retired = fs::read_dir(copy.parent().unwrap())
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(
            fs::read_to_string(retired.path().join("original")).unwrap(),
            "before"
        );
    }

    #[test]
    fn keeping_the_same_build_twice_keeps_the_first_copy() {
        let folder = TempDir::new().unwrap();
        let bundled = runtime(folder.path(), "engine 2.0.0");
        let builds = Builds::new(folder.path().join("updates"));

        builds.keep(&version("2.0.0"), &bundled).unwrap();
        fs::write(bundled.join("goblinsd"), "engine 2.1.0").unwrap();
        let kept = builds.keep(&version("2.0.0"), &bundled).unwrap();

        assert_eq!(
            fs::read_to_string(kept.join("goblinsd")).unwrap(),
            "engine 2.0.0"
        );
    }

    #[test]
    fn a_copy_cut_off_halfway_is_never_taken_for_a_kept_build() {
        let folder = TempDir::new().unwrap();
        let bundled = runtime(folder.path(), "engine 2.0.0");
        let builds = Builds::new(folder.path().join("updates"));
        let partial = folder.path().join("updates/versions/.partial-2.0.0");
        fs::create_dir_all(&partial).unwrap();
        fs::write(partial.join("goblinsd"), "half").unwrap();

        let before = builds.kept(&version("2.0.0"));
        let kept = builds.keep(&version("2.0.0"), &bundled).unwrap();

        assert_eq!(before, None);
        assert_eq!(
            fs::read_to_string(kept.join("goblinsd")).unwrap(),
            "engine 2.0.0"
        );
        assert!(!partial.exists());
    }

    #[test]
    fn tidying_keeps_the_previous_build_until_the_switch_and_then_lets_it_go() {
        let folder = TempDir::new().unwrap();
        let bundled = runtime(folder.path(), "engine");
        let builds = Builds::new(folder.path().join("updates"));
        builds.keep(&version("1.9.0"), &bundled).unwrap();
        builds.keep(&version("2.0.0"), &bundled).unwrap();
        let upgrade = Upgrade::new(version("2.0.0"), version("2.1.0")).unwrap();

        builds
            .tidy(&Update::WaitingForQuiet { upgrade }, &version("2.1.0"))
            .unwrap();
        let during = (
            builds.kept(&version("1.9.0")),
            builds.kept(&version("2.0.0")),
        );
        builds
            .tidy(
                &Update::Switched {
                    upgrade: Upgrade::new(version("2.0.0"), version("2.1.0")).unwrap(),
                },
                &version("2.1.0"),
            )
            .unwrap();
        let after = builds.kept(&version("2.0.0"));

        assert_eq!(during.0, None);
        assert!(during.1.is_some());
        assert_eq!(after, None);
    }

    #[test]
    fn a_return_keeps_the_previous_build_only_for_the_new_shell_that_runs_it() {
        let folder = TempDir::new().unwrap();
        let bundled = runtime(folder.path(), "engine");
        let builds = Builds::new(folder.path().join("updates"));
        let rolled_back = Update::RolledBack {
            upgrade: Upgrade::new(version("2.0.0"), version("2.1.0")).unwrap(),
            reason: "the package was not installed".into(),
        };

        builds.keep(&version("2.0.0"), &bundled).unwrap();
        builds.tidy(&rolled_back, &version("2.1.0")).unwrap();
        let for_the_new_shell = builds.kept(&version("2.0.0"));
        builds.tidy(&rolled_back, &version("2.0.0")).unwrap();
        let for_the_old_shell = builds.kept(&version("2.0.0"));

        assert!(for_the_new_shell.is_some());
        assert_eq!(for_the_old_shell, None);
    }
}
