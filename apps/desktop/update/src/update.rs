use serde::{Deserialize, Serialize};
use std::fmt;

pub const RECORD_FILE: &str = "update.json";
const RECORD_SCHEMA: u32 = 1;
const CUT_OFF: &str =
    "Code Goblins started again without the new version; ask for the update again";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version {
    core: [u64; 3],
    release: Release,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Release {
    Pre(Vec<Identifier>),
    Final,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Identifier {
    Number(u64),
    Text(String),
}

fn number(text: &str) -> Option<u64> {
    let is_plain = !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    is_plain.then(|| text.parse().ok()).flatten()
}

fn identifier(text: &str) -> Option<Identifier> {
    if text.is_empty()
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return None;
    }
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return number(text).map(Identifier::Number);
    }
    Some(Identifier::Text(text.to_string()))
}

impl TryFrom<String> for Version {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let (core, pre) = text
            .split_once('-')
            .map_or((text.as_str(), None), |(core, pre)| (core, Some(pre)));
        let core = core
            .split('.')
            .map(number)
            .collect::<Option<Vec<_>>>()
            .and_then(|parts| <[u64; 3]>::try_from(parts).ok());
        let release = match pre {
            None => Some(Release::Final),
            Some(pre) => pre
                .split('.')
                .map(identifier)
                .collect::<Option<_>>()
                .map(Release::Pre),
        };
        match (core, release) {
            (Some(core), Some(release)) => Ok(Self { core, release }),
            _ => Err(format!(
                "{text:?} is not a release version such as 2.0.0 or 2.0.0-1"
            )),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.core;
        write!(formatter, "{major}.{minor}.{patch}")?;
        if let Release::Pre(identifiers) = &self.release {
            for (index, identifier) in identifiers.iter().enumerate() {
                let separator = if index == 0 { '-' } else { '.' };
                match identifier {
                    Identifier::Number(number) => write!(formatter, "{separator}{number}")?,
                    Identifier::Text(text) => write!(formatter, "{separator}{text}")?,
                }
            }
        }
        Ok(())
    }
}

impl Version {
    pub fn is_pre_release(&self) -> bool {
        matches!(self.release, Release::Pre(_))
    }
}

impl From<Version> for String {
    fn from(version: Version) -> Self {
        version.to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "UncheckedUpgrade")]
pub struct Upgrade {
    from: Version,
    to: Version,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UncheckedUpgrade {
    from: Version,
    to: Version,
}

impl Upgrade {
    pub fn new(from: Version, to: Version) -> Option<Self> {
        (to > from).then_some(Self { from, to })
    }

    pub fn from(&self) -> &Version {
        &self.from
    }

    pub fn to(&self) -> &Version {
        &self.to
    }
}

impl TryFrom<UncheckedUpgrade> for Upgrade {
    type Error = String;

    fn try_from(unchecked: UncheckedUpgrade) -> Result<Self, Self::Error> {
        let UncheckedUpgrade { from, to } = unchecked;
        let refusal = format!("the version asked for, {to}, is not higher than {from}");
        Self::new(from, to).ok_or(refusal)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preparing {
    Download,
    Verify,
    Package,
    Engine,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Update {
    Idle {
        running: Version,
    },
    Pending {
        upgrade: Upgrade,
        preparing: Preparing,
    },
    WaitingForQuiet {
        upgrade: Upgrade,
    },
    Switching {
        upgrade: Upgrade,
    },
    Switched {
        upgrade: Upgrade,
    },
    Returned {
        upgrade: Upgrade,
        reason: String,
    },
    RolledBack {
        upgrade: Upgrade,
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Asked {
        version: Version,
    },
    Downloaded,
    Verified,
    SignatureRefused {
        reason: String,
    },
    PackageInstalled,
    PackageFailed {
        reason: String,
    },
    Probed,
    Activity {
        running_turns: u64,
        queued_turns: u64,
    },
    EngineAnswered {
        version: Version,
    },
    EngineFailed {
        reason: String,
    },
    Restart {
        shell: Version,
    },
}

pub fn transition(update: &Update, event: Event) -> Update {
    match (update, event) {
        (
            Update::Idle { running }
            | Update::Switched {
                upgrade: Upgrade { to: running, .. },
            }
            | Update::Returned {
                upgrade: Upgrade { from: running, .. },
                ..
            }
            | Update::RolledBack {
                upgrade: Upgrade { from: running, .. },
                ..
            },
            Event::Asked { version },
        ) => Upgrade::new(running.clone(), version).map_or_else(
            || update.clone(),
            |upgrade| Update::Pending {
                upgrade,
                preparing: Preparing::Download,
            },
        ),
        (
            Update::Pending {
                upgrade,
                preparing: Preparing::Download,
            },
            Event::Downloaded,
        ) => Update::Pending {
            upgrade: upgrade.clone(),
            preparing: Preparing::Verify,
        },
        (
            Update::Pending {
                upgrade,
                preparing: Preparing::Verify,
            },
            Event::Verified,
        ) => Update::Pending {
            upgrade: upgrade.clone(),
            preparing: Preparing::Package,
        },
        (
            Update::Pending {
                upgrade,
                preparing: Preparing::Package,
            },
            Event::PackageInstalled,
        ) => Update::Pending {
            upgrade: upgrade.clone(),
            preparing: Preparing::Engine,
        },
        (
            Update::Pending {
                upgrade,
                preparing: Preparing::Package | Preparing::Engine,
            },
            Event::Restart { shell },
        ) if shell == upgrade.to => Update::Pending {
            upgrade: upgrade.clone(),
            preparing: Preparing::Engine,
        },
        (Update::Pending { upgrade, .. }, Event::Restart { .. }) => Update::RolledBack {
            upgrade: upgrade.clone(),
            reason: CUT_OFF.into(),
        },
        (
            Update::Pending {
                upgrade,
                preparing: Preparing::Download | Preparing::Package,
            },
            Event::PackageFailed { reason },
        )
        | (
            Update::Pending {
                upgrade,
                preparing: Preparing::Verify,
            },
            Event::SignatureRefused { reason },
        )
        | (
            Update::Pending {
                upgrade,
                preparing: Preparing::Engine,
            },
            Event::EngineFailed { reason },
        ) => Update::RolledBack {
            upgrade: upgrade.clone(),
            reason,
        },
        (
            Update::Pending {
                upgrade,
                preparing: Preparing::Engine,
            },
            Event::Probed,
        ) => Update::WaitingForQuiet {
            upgrade: upgrade.clone(),
        },
        (
            Update::WaitingForQuiet { upgrade },
            Event::Activity {
                running_turns: 0,
                queued_turns: 0,
            },
        ) => Update::Switching {
            upgrade: upgrade.clone(),
        },
        (Update::Switching { upgrade }, Event::EngineAnswered { version })
            if version == upgrade.to =>
        {
            Update::Switched {
                upgrade: upgrade.clone(),
            }
        }
        (Update::Switching { upgrade }, Event::EngineFailed { reason }) => Update::Returned {
            upgrade: upgrade.clone(),
            reason,
        },
        _ => update.clone(),
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u32,
    update: Update,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Unreadable {
    reason: String,
}

impl Unreadable {
    pub(crate) fn because(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl fmt::Display for Unreadable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{RECORD_FILE} cannot be read ({}), so no engine is switched or removed until it can",
            self.reason
        )
    }
}

impl Update {
    pub fn selected(&self) -> &Version {
        match self {
            Update::Idle { running } => running,
            Update::Switching { upgrade } | Update::Switched { upgrade } => &upgrade.to,
            Update::Pending { upgrade, .. }
            | Update::WaitingForQuiet { upgrade }
            | Update::Returned { upgrade, .. }
            | Update::RolledBack { upgrade, .. } => &upgrade.from,
        }
    }

    pub fn decode(stored: &[u8]) -> Result<Self, Unreadable> {
        let record = serde_json::from_slice::<Record>(stored).map_err(|error| Unreadable {
            reason: error.to_string(),
        })?;
        if record.schema != RECORD_SCHEMA {
            return Err(Unreadable {
                reason: format!(
                    "it is written in format {}, and this build reads format {RECORD_SCHEMA}",
                    record.schema
                ),
            });
        }
        Ok(record.update)
    }

    pub fn encode(&self) -> serde_json::Result<String> {
        serde_json::to_string(&Record {
            schema: RECORD_SCHEMA,
            update: self.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet, VecDeque};

    const FIRST: &str = "2.0.0-1";
    const SECOND: &str = "2.0.0";
    const THIRD: &str = "2.1.0";
    const REASON: &str = "the new engine exited before it answered";
    const EXPLORATION_DEPTH: usize = 16;
    const EVENTS_TO_AN_OUTCOME: usize = 4;

    fn version(text: &str) -> Version {
        Version::try_from(text.to_string()).expect("a release version")
    }

    fn upgrade(from: &str, to: &str) -> Upgrade {
        Upgrade::new(version(from), version(to)).expect("a higher version")
    }

    fn quiet() -> Event {
        Event::Activity {
            running_turns: 0,
            queued_turns: 0,
        }
    }

    fn every_event() -> Vec<Event> {
        let mut events = vec![
            Event::Downloaded,
            Event::Verified,
            Event::SignatureRefused {
                reason: REASON.into(),
            },
            Event::PackageInstalled,
            Event::PackageFailed {
                reason: REASON.into(),
            },
            Event::Probed,
            Event::Activity {
                running_turns: 1,
                queued_turns: 0,
            },
            Event::Activity {
                running_turns: 0,
                queued_turns: 1,
            },
            quiet(),
            Event::EngineFailed {
                reason: REASON.into(),
            },
        ];
        for text in [FIRST, SECOND, THIRD] {
            events.extend([
                Event::Asked {
                    version: version(text),
                },
                Event::EngineAnswered {
                    version: version(text),
                },
                Event::Restart {
                    shell: version(text),
                },
            ]);
        }
        events
    }

    fn is_settled(update: &Update) -> bool {
        matches!(
            update,
            Update::Idle { .. }
                | Update::Switched { .. }
                | Update::Returned { .. }
                | Update::RolledBack { .. }
        )
    }

    fn has_returned(update: &Update) -> bool {
        matches!(update, Update::Returned { .. } | Update::RolledBack { .. })
    }

    fn in_progress(update: &Update) -> Option<&Upgrade> {
        match update {
            Update::Pending { upgrade, .. }
            | Update::WaitingForQuiet { upgrade }
            | Update::Switching { upgrade } => Some(upgrade),
            Update::Idle { .. }
            | Update::Switched { .. }
            | Update::Returned { .. }
            | Update::RolledBack { .. } => None,
        }
    }

    fn selected(update: &Update) -> &Version {
        update.selected()
    }

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct World {
        update: Update,
        answered: BTreeSet<Version>,
        returned: BTreeSet<Version>,
    }

    fn step(world: &World, event: &Event) -> World {
        let update = transition(&world.update, event.clone());
        let is_changed = update != world.update;
        let mut answered = world.answered.clone();
        if let Event::EngineAnswered { version } = event
            && version == selected(&world.update)
        {
            answered.insert(version.clone());
        }
        let mut returned = world.returned.clone();
        if let (Event::Asked { version }, true) = (event, is_changed) {
            returned.remove(version);
        }
        if let (Update::Returned { upgrade, .. } | Update::RolledBack { upgrade, .. }, true) =
            (&update, is_changed)
        {
            returned.insert(upgrade.to.clone());
        }
        World {
            update,
            answered,
            returned,
        }
    }

    fn within_reach(start: &Update, is_goal: fn(&Update) -> bool) -> bool {
        let driven: Vec<Event> = every_event()
            .into_iter()
            .filter(|event| !matches!(event, Event::Asked { .. } | Event::Restart { .. }))
            .collect();
        let mut frontier = HashSet::from([start.clone()]);
        for _ in 0..EVENTS_TO_AN_OUTCOME {
            if frontier.iter().any(is_goal) {
                return true;
            }
            frontier = frontier
                .iter()
                .flat_map(|update| driven.iter().map(|event| transition(update, event.clone())))
                .collect();
        }
        frontier.iter().any(is_goal)
    }

    fn only_an_ask_leaves_a_settled_state(
        before: &World,
        event: &Event,
        after: &World,
        at: &dyn Fn() -> String,
    ) {
        if is_settled(&before.update) && after.update != before.update {
            assert!(
                matches!(event, Event::Asked { .. }),
                "{event:?} left {:?}: {}",
                before.update,
                at()
            );
        }
    }

    fn only_a_quiet_engine_starts_the_switch(
        before: &World,
        event: &Event,
        after: &World,
        at: &dyn Fn() -> String,
    ) {
        if matches!(after.update, Update::Switching { .. })
            && !matches!(before.update, Update::Switching { .. })
        {
            assert!(
                matches!(before.update, Update::WaitingForQuiet { .. }) && *event == quiet(),
                "the switch began on {event:?} from {:?}: {}",
                before.update,
                at()
            );
        }
    }

    fn the_selected_engine_answered_before_outside_a_switch(
        after: &World,
        at: &dyn Fn() -> String,
    ) {
        if !matches!(after.update, Update::Switching { .. }) {
            let selected = selected(&after.update);
            assert!(
                after.answered.contains(selected),
                "{selected} is selected outside a switch and never answered: {}",
                at()
            );
        }
    }

    fn the_previous_version_stays_until_switched(
        before: &World,
        after: &World,
        at: &dyn Fn() -> String,
    ) {
        if let Some(upgrade) = in_progress(&before.update) {
            let is_kept = in_progress(&after.update).is_some_and(|next| next.from == upgrade.from)
                || *selected(&after.update) == upgrade.from;
            let is_switched = after.update
                == Update::Switched {
                    upgrade: upgrade.clone(),
                };
            assert!(
                is_kept || is_switched,
                "{} was let go before {} worked: {}",
                upgrade.from,
                upgrade.to,
                at()
            );
        }
    }

    fn a_returned_version_waits_for_a_new_ask(
        before: &World,
        event: &Event,
        after: &World,
        at: &dyn Fn() -> String,
    ) {
        if let Some(upgrade) = in_progress(&after.update)
            && before.returned.contains(&upgrade.to)
        {
            assert_eq!(
                *event,
                Event::Asked {
                    version: upgrade.to.clone()
                },
                "{} was tried again without a new ask: {}",
                upgrade.to,
                at()
            );
        }
    }

    fn an_update_only_goes_to_a_higher_version(after: &World, at: &dyn Fn() -> String) {
        if let Update::Pending { upgrade, .. }
        | Update::WaitingForQuiet { upgrade }
        | Update::Switching { upgrade }
        | Update::Returned { upgrade, .. }
        | Update::RolledBack { upgrade, .. } = &after.update
        {
            assert!(
                upgrade.to > upgrade.from,
                "{} is not higher than {}: {}",
                upgrade.to,
                upgrade.from,
                at()
            );
        }
    }

    fn a_restart_lands_where_the_update_completes_or_returns(
        event: &Event,
        after: &World,
        at: &dyn Fn() -> String,
    ) {
        if let Event::Restart { .. } = event {
            assert!(
                !matches!(
                    after.update,
                    Update::Pending {
                        preparing: Preparing::Download | Preparing::Verify | Preparing::Package,
                        ..
                    }
                ),
                "a restart left the update waiting on a package step it cut off: {}",
                at()
            );
            let can_complete = within_reach(&after.update, |update| {
                matches!(update, Update::Switched { .. })
            });
            assert!(
                is_settled(&after.update)
                    || (can_complete && within_reach(&after.update, has_returned)),
                "after a restart {:?} can neither complete nor return: {}",
                after.update,
                at()
            );
        }
    }

    fn check(before: &World, event: &Event, after: &World, at: &dyn Fn() -> String) {
        only_an_ask_leaves_a_settled_state(before, event, after, at);
        only_a_quiet_engine_starts_the_switch(before, event, after, at);
        the_selected_engine_answered_before_outside_a_switch(after, at);
        the_previous_version_stays_until_switched(before, after, at);
        a_returned_version_waits_for_a_new_ask(before, event, after, at);
        an_update_only_goes_to_a_higher_version(after, at);
        a_restart_lands_where_the_update_completes_or_returns(event, after, at);
    }

    struct Explored {
        worlds: usize,
        deepest: usize,
        updates: HashSet<Update>,
    }

    fn explore() -> Explored {
        let start = World {
            update: Update::Idle {
                running: version(FIRST),
            },
            answered: BTreeSet::from([version(FIRST)]),
            returned: BTreeSet::new(),
        };
        let events = every_event();
        let mut seen = HashSet::from([start.clone()]);
        let mut paths: Vec<(Option<usize>, String)> = vec![(None, "idle".into())];
        let mut queue = VecDeque::from([(start, 0_usize, 0_usize)]);
        let mut deepest = 0;
        while let Some((world, index, depth)) = queue.pop_front() {
            deepest = depth;
            if depth == EXPLORATION_DEPTH {
                continue;
            }
            for event in &events {
                let after = step(&world, event);
                let at = || {
                    let mut names = vec![format!("{event:?}")];
                    let mut cursor = Some(index);
                    while let Some(position) = cursor {
                        names.push(paths[position].1.clone());
                        cursor = paths[position].0;
                    }
                    names.reverse();
                    names.join(" -> ")
                };
                check(&world, event, &after, &at);
                if seen.insert(after.clone()) {
                    paths.push((Some(index), format!("{event:?}")));
                    queue.push_back((after, paths.len() - 1, depth + 1));
                }
            }
        }
        Explored {
            worlds: seen.len(),
            deepest,
            updates: seen.into_iter().map(|world| world.update).collect(),
        }
    }

    #[test]
    fn every_bounded_sequence_of_events_from_idle_keeps_the_update_invariants() {
        let explored = explore();
        let kinds: [fn(&Update) -> bool; 10] = [
            |update| matches!(update, Update::Idle { .. }),
            |update| {
                matches!(
                    update,
                    Update::Pending {
                        preparing: Preparing::Download,
                        ..
                    }
                )
            },
            |update| {
                matches!(
                    update,
                    Update::Pending {
                        preparing: Preparing::Verify,
                        ..
                    }
                )
            },
            |update| {
                matches!(
                    update,
                    Update::Pending {
                        preparing: Preparing::Package,
                        ..
                    }
                )
            },
            |update| {
                matches!(
                    update,
                    Update::Pending {
                        preparing: Preparing::Engine,
                        ..
                    }
                )
            },
            |update| matches!(update, Update::WaitingForQuiet { .. }),
            |update| matches!(update, Update::Switching { .. }),
            |update| matches!(update, Update::Switched { .. }),
            |update| matches!(update, Update::Returned { .. }),
            |update| matches!(update, Update::RolledBack { .. }),
        ];

        let unreached = kinds
            .iter()
            .filter(|kind| !explored.updates.iter().any(kind))
            .count();

        assert_eq!(unreached, 0, "the exploration missed a kind of state");
        assert!(
            explored.deepest < EXPLORATION_DEPTH,
            "the bound of {EXPLORATION_DEPTH} events cut the exploration short after {} states",
            explored.worlds
        );
    }

    fn designed_moves() -> Vec<(&'static str, Update, Event, Update)> {
        let upgrade = upgrade(SECOND, THIRD);
        let pending = |preparing| Update::Pending {
            upgrade: upgrade.clone(),
            preparing,
        };
        let rolled_back = |reason: &str| Update::RolledBack {
            upgrade: upgrade.clone(),
            reason: reason.into(),
        };
        let waiting = Update::WaitingForQuiet {
            upgrade: upgrade.clone(),
        };
        let switching = Update::Switching {
            upgrade: upgrade.clone(),
        };
        let returned = Update::Returned {
            upgrade: upgrade.clone(),
            reason: REASON.into(),
        };
        let asked = || Event::Asked {
            version: version(THIRD),
        };
        let restart = |text| Event::Restart {
            shell: version(text),
        };
        vec![
            (
                "an offered higher version, once asked for, leaves idle to be downloaded",
                Update::Idle {
                    running: version(SECOND),
                },
                asked(),
                pending(Preparing::Download),
            ),
            (
                "an ask after a finished update starts the next one",
                Update::Switched {
                    upgrade: self::upgrade(FIRST, SECOND),
                },
                asked(),
                pending(Preparing::Download),
            ),
            (
                "a returned version is tried again on a new ask",
                returned.clone(),
                asked(),
                pending(Preparing::Download),
            ),
            (
                "a rolled back version is tried again on a new ask",
                rolled_back(REASON),
                asked(),
                pending(Preparing::Download),
            ),
            (
                "an offered version that is not higher than the running one is refused",
                Update::Idle {
                    running: version(THIRD),
                },
                Event::Asked {
                    version: version(SECOND),
                },
                Update::Idle {
                    running: version(THIRD),
                },
            ),
            (
                "a downloaded package goes on to its signature check",
                pending(Preparing::Download),
                Event::Downloaded,
                pending(Preparing::Verify),
            ),
            (
                "a download that failed rolls back and says why",
                pending(Preparing::Download),
                Event::PackageFailed {
                    reason: REASON.into(),
                },
                rolled_back(REASON),
            ),
            (
                "a shell started again during the download rolls back instead of waiting",
                pending(Preparing::Download),
                restart(SECOND),
                rolled_back(CUT_OFF),
            ),
            (
                "a shell started at another version during the download rolls back",
                pending(Preparing::Download),
                restart(FIRST),
                rolled_back(CUT_OFF),
            ),
            (
                "a shell at the asked version before its package was verified rolls back",
                pending(Preparing::Download),
                restart(THIRD),
                rolled_back(CUT_OFF),
            ),
            (
                "a package whose signature verifies goes on to be installed",
                pending(Preparing::Verify),
                Event::Verified,
                pending(Preparing::Package),
            ),
            (
                "a package with a bad signature is refused and the running version stays",
                pending(Preparing::Verify),
                Event::SignatureRefused {
                    reason: REASON.into(),
                },
                rolled_back(REASON),
            ),
            (
                "a shell started again during the signature check rolls back instead of waiting",
                pending(Preparing::Verify),
                restart(SECOND),
                rolled_back(CUT_OFF),
            ),
            (
                "a shell started at another version during the signature check rolls back",
                pending(Preparing::Verify),
                restart(FIRST),
                rolled_back(CUT_OFF),
            ),
            (
                "a shell at the asked version during the signature check rolls back",
                pending(Preparing::Verify),
                restart(THIRD),
                rolled_back(CUT_OFF),
            ),
            (
                "an installed package goes on to the engine beside the old one",
                pending(Preparing::Package),
                Event::PackageInstalled,
                pending(Preparing::Engine),
            ),
            (
                "a package that failed rolls back and says why",
                pending(Preparing::Package),
                Event::PackageFailed {
                    reason: REASON.into(),
                },
                rolled_back(REASON),
            ),
            (
                "a shell its installer started at the asked version goes on to its engine",
                pending(Preparing::Package),
                restart(THIRD),
                pending(Preparing::Engine),
            ),
            (
                "a shell started again at the old version rolls back instead of waiting",
                pending(Preparing::Package),
                restart(SECOND),
                rolled_back(CUT_OFF),
            ),
            (
                "a shell started at another version rolls back instead of waiting",
                pending(Preparing::Package),
                restart(FIRST),
                rolled_back(CUT_OFF),
            ),
            (
                "an engine that passed its probe waits for quiet",
                pending(Preparing::Engine),
                Event::Probed,
                waiting.clone(),
            ),
            (
                "an engine that failed its install or probe rolls back and says why",
                pending(Preparing::Engine),
                Event::EngineFailed {
                    reason: REASON.into(),
                },
                rolled_back(REASON),
            ),
            (
                "a shell started again at the old version while its engine is prepared rolls back",
                pending(Preparing::Engine),
                restart(SECOND),
                rolled_back(CUT_OFF),
            ),
            (
                "a shell started at another version while its engine is prepared rolls back",
                pending(Preparing::Engine),
                restart(FIRST),
                rolled_back(CUT_OFF),
            ),
            (
                "an engine with no running or queued turn starts the switch",
                waiting,
                quiet(),
                switching.clone(),
            ),
            (
                "the new engine answering finishes the switch",
                switching.clone(),
                Event::EngineAnswered {
                    version: version(THIRD),
                },
                Update::Switched {
                    upgrade: upgrade.clone(),
                },
            ),
            (
                "the new engine failing returns to the previous one and says why",
                switching,
                Event::EngineFailed {
                    reason: REASON.into(),
                },
                returned,
            ),
        ]
    }

    #[test]
    fn each_designed_move_takes_the_update_where_the_design_says() {
        for (behaviour, before, event, expected) in designed_moves() {
            let after = transition(&before, event);

            assert_eq!(after, expected, "{behaviour}");
        }
    }

    fn walk(start: &Update, events: Vec<Event>) -> Vec<Update> {
        events
            .into_iter()
            .scan(start.clone(), |update, event| {
                *update = transition(update, event);
                Some(update.clone())
            })
            .collect()
    }

    fn installed_and_restarted() -> Vec<Event> {
        vec![
            Event::Asked {
                version: version(THIRD),
            },
            Event::Downloaded,
            Event::Verified,
            Event::PackageInstalled,
            Event::Restart {
                shell: version(THIRD),
            },
        ]
    }

    #[test]
    fn a_signed_update_goes_from_its_offer_to_a_first_launch_that_passes_its_checks() {
        let upgrade = upgrade(SECOND, THIRD);
        let pending = |preparing| Update::Pending {
            upgrade: upgrade.clone(),
            preparing,
        };
        let mut events = installed_and_restarted();
        events.extend([
            Event::Probed,
            quiet(),
            Event::EngineAnswered {
                version: version(THIRD),
            },
        ]);

        let walked = walk(
            &Update::Idle {
                running: version(SECOND),
            },
            events,
        );

        assert_eq!(
            walked,
            [
                pending(Preparing::Download),
                pending(Preparing::Verify),
                pending(Preparing::Package),
                pending(Preparing::Engine),
                pending(Preparing::Engine),
                Update::WaitingForQuiet {
                    upgrade: upgrade.clone()
                },
                Update::Switching {
                    upgrade: upgrade.clone()
                },
                Update::Switched {
                    upgrade: upgrade.clone()
                },
            ]
        );
    }

    #[test]
    fn a_first_launch_that_fails_its_checks_returns_to_the_previous_version_until_asked_again() {
        let failed = || Event::EngineFailed {
            reason: REASON.into(),
        };
        let cases = [
            ("the new engine failed its probe", vec![failed()]),
            (
                "the new engine failed to answer after the switch",
                vec![Event::Probed, quiet(), failed()],
            ),
        ];

        for (case, checks) in cases {
            let mut events = installed_and_restarted();
            events.extend(checks);
            events.extend([
                Event::Probed,
                quiet(),
                Event::EngineAnswered {
                    version: version(THIRD),
                },
            ]);

            let walked = walk(
                &Update::Idle {
                    running: version(SECOND),
                },
                events,
            );
            let settled = walked.last().expect("a walked update");
            let asked_again = transition(
                settled,
                Event::Asked {
                    version: version(THIRD),
                },
            );

            assert!(has_returned(settled), "{case}: {settled:?}");
            assert_eq!(*settled.selected(), version(SECOND), "{case}");
            assert_eq!(
                asked_again,
                Update::Pending {
                    upgrade: upgrade(SECOND, THIRD),
                    preparing: Preparing::Download,
                },
                "{case}"
            );
        }
    }

    #[test]
    fn a_bad_signature_is_refused_before_anything_is_installed() {
        let walked = walk(
            &Update::Idle {
                running: version(SECOND),
            },
            vec![
                Event::Asked {
                    version: version(THIRD),
                },
                Event::Downloaded,
                Event::SignatureRefused {
                    reason: REASON.into(),
                },
                Event::PackageInstalled,
                Event::Restart {
                    shell: version(THIRD),
                },
            ],
        );

        assert_eq!(
            walked.last(),
            Some(&Update::RolledBack {
                upgrade: upgrade(SECOND, THIRD),
                reason: REASON.into(),
            })
        );
    }

    #[test]
    fn an_older_or_equal_version_is_refused_from_every_settled_state() {
        let settled = [
            Update::Idle {
                running: version(SECOND),
            },
            Update::Switched {
                upgrade: upgrade(FIRST, SECOND),
            },
            Update::RolledBack {
                upgrade: upgrade(SECOND, THIRD),
                reason: REASON.into(),
            },
        ];

        for update in settled {
            for older in [FIRST, SECOND] {
                let after = transition(
                    &update,
                    Event::Asked {
                        version: version(older),
                    },
                );

                assert_eq!(after, update, "{older} was taken over {update:?}");
            }
        }
    }

    #[test]
    fn every_event_the_design_does_not_name_leaves_the_update_as_it_was() {
        let moves = designed_moves();

        for (_, state, _, _) in &moves {
            for event in every_event() {
                let is_designed = moves
                    .iter()
                    .any(|(_, before, designed, _)| before == state && *designed == event);
                if is_designed {
                    continue;
                }
                let after = transition(state, event.clone());

                assert_eq!(after, *state, "{event:?} changed {state:?}");
            }
        }
    }

    #[test]
    fn every_state_the_update_can_reach_reads_back_from_its_record() {
        for update in explore().updates {
            let stored = update.encode().expect("an encodable update");

            let read = Update::decode(stored.as_bytes());

            assert_eq!(read, Ok(update), "{stored}");
        }
    }

    #[test]
    fn a_record_keeps_the_form_it_was_written_in() {
        let stored = r#"{"schema":1,"update":{"state":"pending","upgrade":{"from":"2.0.0-1","to":"2.0.0"},"preparing":"package"}}"#;
        let update = Update::Pending {
            upgrade: upgrade(FIRST, SECOND),
            preparing: Preparing::Package,
        };

        let read = Update::decode(stored.as_bytes());
        let written = update.encode().expect("an encodable update");

        assert_eq!(read, Ok(update));
        assert_eq!(written, stored);
    }

    #[test]
    fn an_unreadable_or_unknown_record_is_an_error_the_owner_is_told_about_never_idle() {
        let cases = [
            ("not JSON", "update"),
            ("an empty file", ""),
            (
                "a newer format",
                r#"{"schema":2,"update":{"state":"idle","running":"2.0.0"}}"#,
            ),
            (
                "no format",
                r#"{"update":{"state":"idle","running":"2.0.0"}}"#,
            ),
            (
                "an unknown state",
                r#"{"schema":1,"update":{"state":"paused","running":"2.0.0"}}"#,
            ),
            (
                "an unknown field in the state",
                r#"{"schema":1,"update":{"state":"idle","running":"2.0.0","since":1}}"#,
            ),
            (
                "an unknown field beside the state",
                r#"{"schema":1,"update":{"state":"idle","running":"2.0.0"},"by":"shell"}"#,
            ),
            (
                "a version that is not a release version",
                r#"{"schema":1,"update":{"state":"idle","running":"two"}}"#,
            ),
            (
                "an update to a version that is not higher",
                r#"{"schema":1,"update":{"state":"switching","upgrade":{"from":"2.1.0","to":"2.0.0"}}}"#,
            ),
            (
                "an unknown preparation",
                r#"{"schema":1,"update":{"state":"pending","upgrade":{"from":"2.0.0","to":"2.1.0"},"preparing":"unpacking"}}"#,
            ),
            (
                "a return without its reason",
                r#"{"schema":1,"update":{"state":"returned","upgrade":{"from":"2.0.0","to":"2.1.0"}}}"#,
            ),
        ];

        for (case, stored) in cases {
            let read = Update::decode(stored.as_bytes());

            let told = read.expect_err(case).to_string();
            assert!(
                told.starts_with("update.json cannot be read (") && told.contains("), so "),
                "{case}: {told}"
            );
        }
    }

    #[test]
    fn versions_follow_semantic_version_precedence() {
        let ordered = [
            ("1.9.9", "2.0.0"),
            ("2.0.9", "2.0.10"),
            ("2.0.0-1", "2.0.0"),
            ("2.0.0-2", "2.0.0-10"),
            ("2.0.0-1", "2.0.0-rc"),
            ("2.0.0-beta", "2.0.0-rc"),
            ("2.0.0-rc", "2.0.0-rc.1"),
            ("2.0.0-rc.1", "2.0.0-rc.b"),
        ];

        for (lower, higher) in ordered {
            assert!(version(lower) < version(higher), "{lower} < {higher}");
        }
    }

    #[test]
    fn a_version_reads_back_as_it_was_written() {
        for text in [
            "0.0.0",
            "2.0.0",
            "2.0.0-1",
            "2.0.0-rc.1",
            "10.20.30-alpha-beta.0.x",
        ] {
            let written = version(text).to_string();

            assert_eq!(written, text);
        }
    }

    #[test]
    fn text_that_is_not_a_release_version_is_refused() {
        for text in [
            "",
            "2",
            "2.0",
            "2.0.0.0",
            "v2.0.0",
            "02.0.0",
            "2.0.0-",
            "2.0.0-01",
            "2.0.0-rc..1",
            "2.0.0+build",
            "2.0.0-rc_1",
            "18446744073709551616.0.0",
        ] {
            let read = Version::try_from(text.to_string());

            assert!(read.is_err(), "{text:?} was read as {read:?}");
        }
    }
}
