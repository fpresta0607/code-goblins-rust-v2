use crate::{Event, Update, Version, builds::Builds, launch, transition};
use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

pub struct Recorded {
    builds: Builds,
    shell: Version,
    update: Mutex<Result<Update, String>>,
}

impl Recorded {
    pub fn open(root: PathBuf, shell: Version) -> (Self, Option<String>) {
        let builds = Builds::new(root);
        let read = builds
            .read(&shell)
            .map_err(|unreadable| unreadable.to_string());
        let mut problem = read.as_ref().err().cloned();
        let update = read.map(|stored| {
            let restarted = launch::after_restart(&stored, &shell);
            let restarted = match &restarted {
                Update::Returned { upgrade, .. } | Update::RolledBack { upgrade, .. }
                    if *upgrade.to() == shell && builds.kept(upgrade.from()).is_none() =>
                {
                    problem = Some(format!(
                        "Code Goblins {shell} was installed while no copy of {} was kept, so it runs its own engine",
                        upgrade.from()
                    ));
                    Update::Idle {
                        running: shell.clone(),
                    }
                }
                _ => restarted,
            };
            if restarted != stored
                && let Err(error) = builds.write(&restarted)
            {
                problem = Some(format!("the update record could not be written: {error}"));
            }
            restarted
        });
        let recorded = Self {
            builds,
            shell,
            update: Mutex::new(update),
        };
        (recorded, problem)
    }

    pub fn builds(&self) -> &Builds {
        &self.builds
    }

    pub fn shell(&self) -> &Version {
        &self.shell
    }

    pub fn update(&self) -> Result<Update, String> {
        self.update
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, next: Update) -> Result<Update, String> {
        let mut update = self.update.lock().unwrap_or_else(PoisonError::into_inner);
        let current = update.clone()?;
        if next != current {
            self.builds
                .write(&next)
                .map_err(|error| format!("the update record could not be written: {error}"))?;
            *update = Ok(next.clone());
        }
        Ok(next)
    }

    pub fn apply(&self, event: Event) -> Result<Update, String> {
        let current = self.update()?;
        self.set(transition(&current, event))
    }

    pub fn status_line(&self) -> Option<String> {
        match self.update().ok()? {
            Update::WaitingForQuiet { upgrade } if *upgrade.to() == self.shell => Some(format!(
                "Waiting for {} to stop. If it cannot stop automatically, finish your work and stop the previous engine.",
                upgrade.from()
            )),
            Update::Returned { upgrade, reason } | Update::RolledBack { upgrade, reason }
                if *upgrade.to() == self.shell =>
            {
                Some(format!(
                    "Running the engine of {} because {}: {reason}",
                    upgrade.from(),
                    upgrade.to()
                ))
            }
            _ => None,
        }
    }

    pub fn tidy(&self) -> Result<(), String> {
        let update = self.update()?;
        self.builds
            .tidy(&update, &self.shell)
            .map_err(|error| format!("an earlier kept build could not be removed: {error}"))
    }

    pub fn mark_engine_answered(&self) -> Result<Update, String> {
        let current = self.update()?;
        let is_own = match &current {
            Update::Pending { upgrade, .. }
            | Update::WaitingForQuiet { upgrade }
            | Update::Switching { upgrade } => *upgrade.to() == self.shell,
            _ => false,
        };
        if !is_own {
            return Ok(current);
        }
        let answered = [
            Event::Probed,
            Event::Activity {
                running_turns: 0,
                queued_turns: 0,
            },
            Event::EngineAnswered {
                version: self.shell.clone(),
            },
        ]
        .into_iter()
        .fold(current, |update, event| transition(&update, event));
        self.set(answered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Preparing, Upgrade};
    use std::fs;
    use tempfile::TempDir;

    fn version(text: &str) -> Version {
        Version::try_from(text.to_string()).expect("a release version")
    }

    fn upgrade() -> Upgrade {
        Upgrade::new(version("2.0.0"), version("2.1.0")).unwrap()
    }

    #[test]
    fn the_new_shell_records_that_its_package_landed_when_it_opens_the_record() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        Builds::new(root.clone())
            .write(&Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Package,
            })
            .unwrap();

        let (recorded, problem) = Recorded::open(root.clone(), version("2.1.0"));
        let stored = Builds::new(root).read(&version("2.1.0"));

        let engine = Update::Pending {
            upgrade: upgrade(),
            preparing: Preparing::Engine,
        };
        assert_eq!(problem, None);
        assert_eq!(recorded.update(), Ok(engine.clone()));
        assert_eq!(stored, Ok(engine));
    }

    #[test]
    fn a_shell_that_opens_while_its_download_was_cut_off_records_the_return() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        Builds::new(root.clone())
            .write(&Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Download,
            })
            .unwrap();

        let (recorded, _) = Recorded::open(root, version("2.0.0"));

        assert!(matches!(recorded.update(), Ok(Update::RolledBack { .. })));
    }

    #[test]
    fn an_unreadable_record_refuses_every_step_and_is_never_overwritten() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("update.json"), "{").unwrap();

        let (recorded, problem) = Recorded::open(root.clone(), version("2.0.0"));
        let asked = recorded.apply(Event::Asked {
            version: version("2.1.0"),
        });

        assert!(problem.is_some_and(|problem| problem.contains("cannot be read")));
        assert!(asked.is_err());
        assert_eq!(fs::read_to_string(root.join("update.json")).unwrap(), "{");
    }

    #[test]
    fn applied_events_are_kept_on_disk_for_the_next_shell() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        let (recorded, _) = Recorded::open(root.clone(), version("2.0.0"));

        recorded
            .apply(Event::Asked {
                version: version("2.1.0"),
            })
            .unwrap();
        recorded.apply(Event::Downloaded).unwrap();
        let (reopened, _) = Recorded::open(root, version("2.0.0"));

        assert_eq!(
            recorded.update(),
            Ok(Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Verify,
            })
        );
        assert!(matches!(reopened.update(), Ok(Update::RolledBack { .. })));
    }

    fn runtime(folder: &TempDir) -> PathBuf {
        let runtime = folder.path().join("package/runtime");
        fs::create_dir_all(&runtime).unwrap();
        fs::write(runtime.join("goblinsd"), "engine 2.0.0").unwrap();
        runtime
    }

    #[test]
    fn a_package_that_failed_to_install_lets_its_kept_copy_go_and_a_later_hand_install_runs_its_own_engine()
     {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        let (old_shell, _) = Recorded::open(root.clone(), version("2.0.0"));
        for event in [
            Event::Asked {
                version: version("2.1.0"),
            },
            Event::Downloaded,
            Event::Verified,
        ] {
            old_shell.apply(event).unwrap();
        }
        old_shell
            .builds()
            .keep(&version("2.0.0"), &runtime(&folder))
            .unwrap();

        old_shell
            .apply(Event::PackageFailed {
                reason: "the package was not installed".into(),
            })
            .unwrap();
        old_shell.tidy().unwrap();
        let (by_hand, problem) = Recorded::open(root, version("2.1.0"));

        assert_eq!(old_shell.builds().kept(&version("2.0.0")), None);
        assert_eq!(
            by_hand.update(),
            Ok(Update::Idle {
                running: version("2.1.0")
            })
        );
        assert!(problem.is_some_and(|problem| problem.contains("runs its own engine")));
    }

    #[test]
    fn an_engine_without_quiet_stop_keeps_its_manual_stop_instruction_until_the_switch() {
        let folder = TempDir::new().unwrap();
        let (shell, _) = Recorded::open(folder.path().join("updates"), version("2.1.0"));
        shell
            .set(Update::WaitingForQuiet { upgrade: upgrade() })
            .unwrap();
        assert!(
            shell
                .status_line()
                .unwrap()
                .contains("stop the previous engine")
        );
        shell
            .apply(Event::Activity {
                running_turns: 0,
                queued_turns: 0,
            })
            .unwrap();
        assert_eq!(shell.status_line(), None);
    }

    #[test]
    fn a_new_shell_that_returned_keeps_running_the_kept_build_on_its_next_launch() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        let builds = Builds::new(root.clone());
        builds.keep(&version("2.0.0"), &runtime(&folder)).unwrap();
        let rolled_back = Update::RolledBack {
            upgrade: upgrade(),
            reason: "the new engine failed its check".into(),
        };
        builds.write(&rolled_back).unwrap();

        let (new_shell, problem) = Recorded::open(root, version("2.1.0"));
        new_shell.tidy().unwrap();

        assert_eq!(problem, None);
        assert_eq!(new_shell.update(), Ok(rolled_back));
        assert!(new_shell.builds().kept(&version("2.0.0")).is_some());
        assert_eq!(
            new_shell.status_line().as_deref(),
            Some("Running the engine of 2.0.0 because 2.1.0: the new engine failed its check")
        );
    }

    #[test]
    fn a_shell_that_was_never_updated_or_refused_an_update_says_nothing_about_a_return() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        let (idle, _) = Recorded::open(root.clone(), version("2.0.0"));
        let fresh = idle.status_line();
        idle.apply(Event::Asked {
            version: version("2.1.0"),
        })
        .unwrap();
        idle.apply(Event::Downloaded).unwrap();
        idle.apply(Event::SignatureRefused {
            reason: "the package's signature does not verify against this build's update key"
                .into(),
        })
        .unwrap();

        assert_eq!(fresh, None);
        assert!(matches!(idle.update(), Ok(Update::RolledBack { .. })));
        assert_eq!(idle.status_line(), None);
    }

    #[test]
    fn an_engine_that_answers_for_this_shell_finishes_only_this_shells_update() {
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("updates");
        Builds::new(root.clone())
            .write(&Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Engine,
            })
            .unwrap();
        let (new_shell, _) = Recorded::open(root.clone(), version("2.1.0"));
        let (old_shell, _) = Recorded::open(root, version("2.0.0"));

        let finished = new_shell.mark_engine_answered();

        assert_eq!(finished, Ok(Update::Switched { upgrade: upgrade() }));
        assert!(matches!(old_shell.update(), Ok(Update::RolledBack { .. })));
    }
}
