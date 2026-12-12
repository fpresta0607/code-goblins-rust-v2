use crate::{Event, Preparing, Update, Version, builds::Builds, transition};
use std::path::{Path, PathBuf};

pub trait Host {
    type Engine;
    type Problem;

    fn launch(&mut self, runtime: &Path) -> Result<Self::Engine, Self::Problem>;
    fn reason(&self, problem: &Self::Problem) -> String;
    fn may_still_answer(&self, problem: &Self::Problem) -> bool;
    fn back_up_state(&mut self, previous: &Path, copy: &Path) -> Result<(), String>;
    fn restore_state(&mut self, previous: &Path, copy: &Path) -> Result<(), String>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stopped<P> {
    Launch(P),
    Unavailable(String),
}

pub fn after_restart(update: &Update, shell: &Version) -> Update {
    transition(
        update,
        Event::Restart {
            shell: shell.clone(),
        },
    )
}

pub fn prepare(
    update: &Update,
    shell: &Version,
    is_engine_running: bool,
    probe: impl FnOnce() -> Result<Version, String>,
) -> Update {
    let mut update = update.clone();
    if let Update::Pending {
        upgrade,
        preparing: Preparing::Engine,
    } = &update
        && upgrade.to() == shell
    {
        let event = match probe() {
            Ok(answered) if answered == *shell => Event::Probed,
            Ok(answered) => Event::EngineFailed {
                reason: format!("the new engine says it is version {answered}, not {shell}"),
            },
            Err(why) => Event::EngineFailed {
                reason: format!("the new engine failed its check: {why}"),
            },
        };
        update = transition(&update, event);
    }
    if !is_engine_running {
        update = transition(
            &update,
            Event::Activity {
                running_turns: 0,
                queued_turns: 0,
            },
        );
    }
    update
}

pub fn engine_to_stop<'a>(update: &'a Update, shell: &Version) -> Option<&'a Version> {
    match update {
        Update::WaitingForQuiet { upgrade } if upgrade.to() == shell => Some(upgrade.from()),
        _ => None,
    }
}

pub fn interrupted(update: &Update, from: &Version, to: &Version) -> Option<Update> {
    let reason = format!("Code Goblins {to} closed before startup completed");
    match update {
        Update::Pending {
            upgrade,
            preparing: Preparing::Engine,
        }
        | Update::WaitingForQuiet { upgrade }
        | Update::Switching { upgrade }
            if upgrade.from() == from && upgrade.to() == to =>
        {
            Some(Update::Returned {
                upgrade: upgrade.clone(),
                reason,
            })
        }
        Update::Returned { upgrade, .. } | Update::RolledBack { upgrade, .. }
            if upgrade.from() == from && upgrade.to() == to =>
        {
            Some(update.clone())
        }
        _ => None,
    }
}

pub fn runtime(
    update: &Update,
    shell: &Version,
    bundled: &Path,
    builds: &Builds,
) -> Result<PathBuf, String> {
    match update {
        Update::Pending { upgrade, .. }
        | Update::WaitingForQuiet { upgrade }
        | Update::Returned { upgrade, .. }
        | Update::RolledBack { upgrade, .. }
            if upgrade.to() == shell =>
        {
            let previous = upgrade.from();
            builds.kept(previous).ok_or_else(|| {
                format!("Code Goblins {previous} is the engine to run, but no copy of it was kept")
            })
        }
        _ => Ok(bundled.to_path_buf()),
    }
}

fn launch_selected<H: Host>(
    host: &mut H,
    update: &Update,
    shell: &Version,
    bundled: &Path,
    builds: &Builds,
) -> Result<H::Engine, Stopped<H::Problem>> {
    let runtime = runtime(update, shell, bundled, builds).map_err(Stopped::Unavailable)?;
    host.launch(&runtime).map_err(Stopped::Launch)
}

pub fn start<H: Host>(
    host: &mut H,
    update: &Update,
    shell: &Version,
    bundled: &Path,
    builds: &Builds,
) -> (Update, Result<H::Engine, Stopped<H::Problem>>) {
    let Update::Switching { upgrade } = update else {
        return (
            update.clone(),
            launch_selected(host, update, shell, bundled, builds),
        );
    };
    let Some(previous) = builds.kept(upgrade.from()) else {
        return (
            update.clone(),
            Err(Stopped::Unavailable(
                "no copy of the previous build was kept".into(),
            )),
        );
    };
    let copy = builds.state_copy(upgrade);
    let restore = |host: &mut H, reason: String| {
        if let Err(why) = host.restore_state(&previous, &copy) {
            return (
                update.clone(),
                Err(Stopped::Unavailable(format!(
                    "the state from before the switch could not be restored, so the previous engine was not started: {why}"
                ))),
            );
        }
        let returned = transition(update, Event::EngineFailed { reason });
        let started = launch_selected(host, &returned, shell, bundled, builds);
        (returned, started)
    };
    match copy.try_exists() {
        Ok(true) => return restore(host, "the previous startup was interrupted".into()),
        Ok(false) => {}
        Err(error) => return (update.clone(), Err(Stopped::Unavailable(error.to_string()))),
    }
    let backup = std::fs::create_dir_all(copy.parent().expect("state copies folder"))
        .map_err(|error| error.to_string())
        .and_then(|()| host.back_up_state(&previous, &copy));
    if let Err(why) = backup {
        let returned = transition(
            update,
            Event::EngineFailed {
                reason: format!(
                    "the state could not be copied before the switch, so the switch was not made: {why}"
                ),
            },
        );
        let started = launch_selected(host, &returned, shell, bundled, builds);
        return (returned, started);
    }
    match host.launch(bundled) {
        Ok(engine) => (
            transition(
                update,
                Event::EngineAnswered {
                    version: upgrade.to().clone(),
                },
            ),
            Ok(engine),
        ),
        Err(problem) if host.may_still_answer(&problem) => {
            (update.clone(), Err(Stopped::Launch(problem)))
        }
        Err(problem) => {
            let reason = format!("the new engine did not start: {}", host.reason(&problem));
            restore(host, reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Upgrade;
    use std::fs;
    use tempfile::TempDir;

    const OLD: &str = "2.0.0";
    const NEW: &str = "2.1.0";
    const SLOW: &str = "the engine did not answer in time";

    fn version(text: &str) -> Version {
        Version::try_from(text.to_string()).expect("a release version")
    }

    fn upgrade() -> Upgrade {
        Upgrade::new(version(OLD), version(NEW)).unwrap()
    }

    #[derive(Default)]
    struct Machine {
        broken: Vec<PathBuf>,
        launched: Vec<PathBuf>,
        backed_up: Vec<PathBuf>,
        restored: Vec<PathBuf>,
        is_backup_refused: bool,
        is_restore_refused: bool,
        is_slow: bool,
    }

    impl Host for Machine {
        type Engine = PathBuf;
        type Problem = &'static str;

        fn launch(&mut self, runtime: &Path) -> Result<PathBuf, &'static str> {
            self.launched.push(runtime.to_path_buf());
            if self.is_slow && runtime.ends_with("runtime") {
                Err(SLOW)
            } else if self.broken.iter().any(|broken| broken == runtime) {
                Err("the engine exited before it answered")
            } else {
                Ok(runtime.to_path_buf())
            }
        }

        fn reason(&self, problem: &&'static str) -> String {
            (*problem).to_string()
        }

        fn may_still_answer(&self, problem: &&'static str) -> bool {
            *problem == SLOW
        }

        fn back_up_state(&mut self, previous: &Path, _copy: &Path) -> Result<(), String> {
            self.backed_up.push(previous.to_path_buf());
            if self.is_backup_refused {
                Err("the disk is full".into())
            } else {
                Ok(())
            }
        }

        fn restore_state(&mut self, previous: &Path, _copy: &Path) -> Result<(), String> {
            self.restored.push(previous.to_path_buf());
            if self.is_restore_refused {
                Err("an engine holds the state".into())
            } else {
                Ok(())
            }
        }
    }

    struct Installed {
        _folder: TempDir,
        bundled: PathBuf,
        builds: Builds,
        previous: PathBuf,
    }

    fn installed() -> Installed {
        let folder = TempDir::new().unwrap();
        let bundled = folder.path().join("package/runtime");
        fs::create_dir_all(&bundled).unwrap();
        fs::write(bundled.join("goblinsd"), "engine 2.0.0").unwrap();
        let builds = Builds::new(folder.path().join("updates"));
        let previous = builds.keep(&version(OLD), &bundled).unwrap();
        fs::write(bundled.join("goblinsd"), "engine 2.1.0").unwrap();
        Installed {
            _folder: folder,
            bundled,
            builds,
            previous,
        }
    }

    fn first_launch(
        machine: &mut Machine,
        installed: &Installed,
    ) -> (Update, Result<PathBuf, Stopped<&'static str>>) {
        let restarted = after_restart(
            &Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Package,
            },
            &version(NEW),
        );
        let prepared = prepare(&restarted, &version(NEW), false, || Ok(version(NEW)));
        start(
            machine,
            &prepared,
            &version(NEW),
            &installed.bundled,
            &installed.builds,
        )
    }

    #[test]
    fn a_first_launch_that_passes_its_checks_switches_to_the_new_engine() {
        let installed = installed();
        let mut machine = Machine::default();

        let (update, started) = first_launch(&mut machine, &installed);

        assert_eq!(update, Update::Switched { upgrade: upgrade() });
        assert_eq!(started, Ok(installed.bundled.clone()));
        assert_eq!(machine.backed_up, std::slice::from_ref(&installed.previous));
        assert!(machine.restored.is_empty());
    }

    #[test]
    fn a_new_engine_that_does_not_start_returns_to_the_kept_build_and_its_state() {
        let installed = installed();
        let mut machine = Machine {
            broken: vec![installed.bundled.clone()],
            ..Machine::default()
        };

        let (update, started) = first_launch(&mut machine, &installed);

        assert!(
            matches!(&update, Update::Returned { reason, .. } if reason.contains("did not start")),
            "{update:?}"
        );
        assert_eq!(*update.selected(), version(OLD));
        assert_eq!(started, Ok(installed.previous.clone()));
        assert_eq!(machine.restored, std::slice::from_ref(&installed.previous));
        assert_eq!(
            machine.launched,
            [installed.bundled.clone(), installed.previous.clone()]
        );
    }

    #[test]
    fn a_new_engine_that_fails_its_probe_is_never_started_and_the_kept_build_runs() {
        let installed = installed();
        let mut machine = Machine::default();
        let restarted = after_restart(
            &Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Package,
            },
            &version(NEW),
        );

        let prepared = prepare(&restarted, &version(NEW), false, || {
            Err("the engine file is missing".into())
        });
        let (update, started) = start(
            &mut machine,
            &prepared,
            &version(NEW),
            &installed.bundled,
            &installed.builds,
        );

        assert!(
            matches!(&update, Update::RolledBack { reason, .. } if reason.contains("failed its check")),
            "{update:?}"
        );
        assert_eq!(started, Ok(installed.previous.clone()));
        assert_eq!(machine.launched, std::slice::from_ref(&installed.previous));
        assert!(machine.backed_up.is_empty());
    }

    #[test]
    fn a_new_engine_that_reports_another_version_fails_its_probe() {
        let restarted = Update::Pending {
            upgrade: upgrade(),
            preparing: Preparing::Engine,
        };

        let prepared = prepare(&restarted, &version(NEW), true, || Ok(version(OLD)));

        assert!(
            matches!(&prepared, Update::RolledBack { reason, .. } if reason.contains("version 2.0.0")),
            "{prepared:?}"
        );
    }

    #[test]
    fn while_the_previous_engine_still_runs_the_new_one_waits_for_quiet() {
        let restarted = Update::Pending {
            upgrade: upgrade(),
            preparing: Preparing::Engine,
        };

        let prepared = prepare(&restarted, &version(NEW), true, || Ok(version(NEW)));

        assert_eq!(prepared, Update::WaitingForQuiet { upgrade: upgrade() });
    }

    #[test]
    fn only_the_new_shell_waiting_for_quiet_asks_the_previous_engine_to_stop() {
        let waiting = Update::WaitingForQuiet { upgrade: upgrade() };
        let others = [
            Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Engine,
            },
            Update::Switching { upgrade: upgrade() },
            Update::Switched { upgrade: upgrade() },
            Update::Idle {
                running: version(NEW),
            },
        ];

        assert_eq!(engine_to_stop(&waiting, &version(NEW)), Some(&version(OLD)));
        assert_eq!(engine_to_stop(&waiting, &version(OLD)), None);
        for update in others {
            assert_eq!(engine_to_stop(&update, &version(NEW)), None, "{update:?}");
        }
    }

    #[test]
    fn a_shell_exit_can_only_recover_its_own_unfinished_switch() {
        let pending = Update::Pending {
            upgrade: upgrade(),
            preparing: Preparing::Engine,
        };
        let switched = Update::Switched { upgrade: upgrade() };

        assert!(matches!(
            interrupted(&pending, &version(OLD), &version(NEW)),
            Some(Update::Returned { .. })
        ));
        assert!(interrupted(&pending, &version(OLD), &version("3.0.0")).is_none());
        assert!(interrupted(&switched, &version(OLD), &version(NEW)).is_none());
    }

    #[test]
    fn the_first_signed_build_can_switch_from_a_runtime_only_backup() {
        let installed = installed();
        let old = version("2.0.0-3");
        let new = version("2.0.0-4");
        let upgrade = Upgrade::new(old.clone(), new.clone()).unwrap();
        let kept = installed.builds.keep(&old, &installed.previous).unwrap();
        assert!(!kept.join("desktop").exists());
        let pending = Update::Pending {
            upgrade: upgrade.clone(),
            preparing: Preparing::Package,
        };
        let restarted = after_restart(&pending, &new);
        let waiting = prepare(&restarted, &new, true, || Ok(new.clone()));
        assert_eq!(engine_to_stop(&waiting, &new), Some(&old));
        let switching = prepare(&waiting, &new, false, || unreachable!());
        let mut machine = Machine::default();

        let (updated, started) = start(
            &mut machine,
            &switching,
            &new,
            &installed.bundled,
            &installed.builds,
        );

        assert_eq!(updated, Update::Switched { upgrade });
        assert_eq!(started, Ok(installed.bundled));
        assert_eq!(machine.backed_up, [kept]);
    }

    #[test]
    fn a_state_copy_that_fails_keeps_the_previous_engine_and_makes_no_switch() {
        let installed = installed();
        let mut machine = Machine {
            is_backup_refused: true,
            ..Machine::default()
        };

        let (update, started) = first_launch(&mut machine, &installed);

        assert!(
            matches!(&update, Update::Returned { reason, .. } if reason.contains("disk is full")),
            "{update:?}"
        );
        assert_eq!(started, Ok(installed.previous.clone()));
        assert_eq!(machine.launched, std::slice::from_ref(&installed.previous));
    }

    #[test]
    fn a_new_engine_that_may_still_answer_is_neither_returned_from_nor_started_twice() {
        let installed = installed();
        let mut machine = Machine {
            is_slow: true,
            ..Machine::default()
        };

        let (update, started) = first_launch(&mut machine, &installed);

        assert_eq!(update, Update::Switching { upgrade: upgrade() });
        assert_eq!(started, Err(Stopped::Launch(SLOW)));
        assert_eq!(machine.launched, std::slice::from_ref(&installed.bundled));
        assert!(machine.restored.is_empty());
    }

    #[test]
    fn a_state_that_cannot_be_restored_starts_no_engine_and_says_why() {
        let installed = installed();
        let mut machine = Machine {
            broken: vec![installed.bundled.clone()],
            is_restore_refused: true,
            ..Machine::default()
        };

        let (update, started) = first_launch(&mut machine, &installed);

        assert!(matches!(update, Update::Switching { .. }), "{update:?}");
        assert!(
            matches!(&started, Err(Stopped::Unavailable(why)) if why.contains("an engine holds the state")),
            "{started:?}"
        );
        assert_eq!(machine.launched, std::slice::from_ref(&installed.bundled));
    }

    #[test]
    fn a_crash_after_migration_restores_the_original_copy_without_relaunching_the_candidate() {
        let installed = installed();
        let mut machine = Machine {
            is_slow: true,
            ..Machine::default()
        };
        let (switching, _) = first_launch(&mut machine, &installed);
        let copy = installed.builds.state_copy(&upgrade());
        fs::create_dir_all(&copy).unwrap();
        fs::write(copy.join("before"), "original").unwrap();

        let (returned, started) = start(
            &mut machine,
            &switching,
            &version(NEW),
            &installed.bundled,
            &installed.builds,
        );

        assert!(matches!(returned, Update::Returned { .. }));
        assert_eq!(started, Ok(installed.previous.clone()));
        assert_eq!(machine.backed_up.len(), 1);
        assert_eq!(machine.restored, std::slice::from_ref(&installed.previous));
        assert_eq!(machine.launched, [installed.bundled, installed.previous]);
        assert_eq!(fs::read_to_string(copy.join("before")).unwrap(), "original");
    }

    #[test]
    fn a_switch_without_the_kept_runtime_never_launches_the_candidate() {
        let installed = installed();
        fs::remove_dir_all(&installed.previous).unwrap();
        let mut machine = Machine::default();

        let (_, started) = first_launch(&mut machine, &installed);

        assert!(matches!(started, Err(Stopped::Unavailable(_))));
        assert!(machine.launched.is_empty());
    }

    #[test]
    fn a_returned_build_keeps_running_the_kept_engine_on_later_launches() {
        let installed = installed();
        let returned = Update::Returned {
            upgrade: upgrade(),
            reason: "the new engine did not start".into(),
        };
        let mut machine = Machine::default();

        let (update, started) = start(
            &mut machine,
            &returned,
            &version(NEW),
            &installed.bundled,
            &installed.builds,
        );

        assert_eq!(update, returned);
        assert_eq!(started, Ok(installed.previous.clone()));
    }

    #[test]
    fn a_missing_copy_of_the_previous_build_is_said_and_nothing_is_started() {
        let installed = installed();
        installed
            .builds
            .tidy(
                &Update::Idle {
                    running: version(NEW),
                },
                &version(NEW),
            )
            .unwrap();
        let returned = Update::RolledBack {
            upgrade: upgrade(),
            reason: "the new engine failed its check".into(),
        };
        let mut machine = Machine::default();

        let (_, started) = start(
            &mut machine,
            &returned,
            &version(NEW),
            &installed.bundled,
            &installed.builds,
        );

        assert!(
            matches!(&started, Err(Stopped::Unavailable(why)) if why.contains("no copy")),
            "{started:?}"
        );
        assert!(machine.launched.is_empty());
    }

    #[test]
    fn a_shell_that_was_not_updated_or_was_installed_by_hand_runs_its_own_engine() {
        let installed = installed();
        let cases = [
            Update::Idle {
                running: version(OLD),
            },
            Update::RolledBack {
                upgrade: Upgrade::new(version(NEW), version("2.2.0")).unwrap(),
                reason: "the package's signature does not verify".into(),
            },
        ];

        for update in cases {
            let read = runtime(
                &update,
                &version(NEW),
                &installed.bundled,
                &installed.builds,
            );

            assert_eq!(read, Ok(installed.bundled.clone()), "{update:?}");
        }
    }
}
