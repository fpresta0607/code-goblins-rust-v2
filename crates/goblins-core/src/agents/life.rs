use super::{AgentFailure, AgentState, AgentStatus, FailureCategory, PendingSignIn};
use serde::{Deserialize, Serialize};

const CUT_OFF: &str =
    "the update was cut off by a restart before its probe finished; ask for it again";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateOutcome {
    WaitingForQuiet,
    WaitingForSignIn,
    Switched,
    RolledBack,
    Returned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRecord {
    pub version: String,
    pub from_version: String,
    pub outcome: UpdateOutcome,
    pub reason: Option<AgentFailure>,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum CandidateStage {
    Pending,
    WaitingForQuiet { waiting_for: Vec<String> },
    WaitingForSignIn { reason: AgentFailure },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub version: String,
    #[serde(flatten)]
    pub stage: CandidateStage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    NotInstalled,
    Installed,
    Ready,
    NeedsSignIn,
    Failed,
    UpdatePending,
    WaitingForQuiet,
    WaitingForSignIn,
    Switched,
    Returned,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Finding {
    Passed,
    RefusedForSignIn(AgentFailure),
    Failed(AgentFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TurnOutcome {
    Completed,
    Failed(AgentFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    Installed {
        version: String,
    },
    InstallFailed {
        version: String,
        reason: AgentFailure,
    },
    Probed {
        version: String,
        finding: Finding,
    },
    UpdateRequested {
        version: String,
    },
    Activity {
        waiting_for: Vec<String>,
    },
    TurnEnded {
        version: String,
        outcome: TurnOutcome,
    },
    LoginStarted(PendingSignIn),
    LoginEnded,
    Restart,
}

pub(crate) fn fault_of_the_version(failure: &AgentFailure) -> bool {
    matches!(
        failure.category,
        FailureCategory::Crashed | FailureCategory::NotInstalled | FailureCategory::NoAnswer
    )
}

pub(super) fn names_the_account(failure: &AgentFailure) -> bool {
    matches!(
        failure.category,
        FailureCategory::NotSignedIn | FailureCategory::UsageLimit
    )
}

pub(crate) fn in_doubt(status: &AgentStatus) -> bool {
    status.previous_version.is_some()
        && status.state == AgentState::Failed
        && status
            .reason
            .as_ref()
            .is_some_and(|reason| !names_the_account(reason))
}

pub(crate) fn catalog_version(status: &AgentStatus) -> Option<&str> {
    status.version.as_deref().filter(|_| !status.unproven)
}

pub(crate) fn routable(status: &AgentStatus) -> bool {
    status.state == AgentState::Ready && catalog_version(status).is_some()
}

pub(crate) fn candidate_version(status: &AgentStatus) -> Option<&str> {
    status
        .candidate
        .as_ref()
        .map(|candidate| candidate.version.as_str())
}

pub(crate) fn awaits_sign_in(status: &AgentStatus) -> Option<&str> {
    status
        .candidate
        .as_ref()
        .filter(|candidate| matches!(candidate.stage, CandidateStage::WaitingForSignIn { .. }))
        .map(|candidate| candidate.version.as_str())
}

pub fn stage(status: &AgentStatus) -> Stage {
    match status.candidate.as_ref().map(|candidate| &candidate.stage) {
        Some(CandidateStage::Pending) => return Stage::UpdatePending,
        Some(CandidateStage::WaitingForQuiet { .. }) => return Stage::WaitingForQuiet,
        Some(CandidateStage::WaitingForSignIn { .. }) => return Stage::WaitingForSignIn,
        None => {}
    }
    let returned = status
        .update
        .as_ref()
        .is_some_and(|update| update.outcome == UpdateOutcome::Returned);
    match status.state {
        AgentState::Ready if status.previous_version.is_some() => Stage::Switched,
        AgentState::Ready if returned => Stage::Returned,
        AgentState::Ready => Stage::Ready,
        AgentState::NeedsSignIn => Stage::NeedsSignIn,
        AgentState::Failed => Stage::Failed,
        AgentState::Installed => Stage::Installed,
        AgentState::NotInstalled => Stage::NotInstalled,
    }
}

fn record(
    status: &AgentStatus,
    version: &str,
    outcome: UpdateOutcome,
    reason: Option<AgentFailure>,
    now: i64,
) -> UpdateRecord {
    UpdateRecord {
        version: version.to_owned(),
        from_version: status.version.clone().unwrap_or_default(),
        outcome,
        reason,
        at_ms: now,
    }
}

fn run(next: &mut AgentStatus, version: String) {
    next.version = Some(version);
    next.state = AgentState::Ready;
    next.reason = None;
    next.unproven = false;
}

fn return_to_previous(
    status: &AgentStatus,
    next: &mut AgentStatus,
    failure: &AgentFailure,
    now: i64,
) {
    let (Some(failed), Some(previous)) = (&status.version, &status.previous_version) else {
        return;
    };
    next.update = Some(UpdateRecord {
        version: failed.clone(),
        from_version: previous.clone(),
        outcome: UpdateOutcome::Returned,
        reason: Some(failure.clone()),
        at_ms: now,
    });
    next.previous_version = None;
    run(next, previous.clone());
}

fn probed_current(status: &AgentStatus, next: &mut AgentStatus, finding: &Finding, now: i64) {
    match finding {
        Finding::Passed => {
            next.state = AgentState::Ready;
            next.reason = None;
            next.unproven = false;
        }
        Finding::RefusedForSignIn(reason) => {
            next.state = AgentState::NeedsSignIn;
            next.reason = Some(reason.clone());
        }
        Finding::Failed(reason)
            if status.previous_version.is_some()
                && (fault_of_the_version(reason)
                    || (in_doubt(status) && !names_the_account(reason))) =>
        {
            return_to_previous(status, next, reason, now);
        }
        Finding::Failed(reason) => {
            next.state = AgentState::Failed;
            next.reason = Some(reason.clone());
        }
    }
}

fn probed_candidate(
    status: &AgentStatus,
    next: &mut AgentStatus,
    version: &str,
    finding: &Finding,
    now: i64,
) {
    let (stage, outcome, reason) = match finding {
        Finding::Passed => (
            Some(CandidateStage::WaitingForQuiet {
                waiting_for: Vec::new(),
            }),
            UpdateOutcome::WaitingForQuiet,
            None,
        ),
        Finding::RefusedForSignIn(reason) => (
            Some(CandidateStage::WaitingForSignIn {
                reason: reason.clone(),
            }),
            UpdateOutcome::WaitingForSignIn,
            Some(reason.clone()),
        ),
        Finding::Failed(reason) => (None, UpdateOutcome::RolledBack, Some(reason.clone())),
    };
    next.candidate = stage.map(|stage| Candidate {
        version: version.to_owned(),
        stage,
    });
    next.update = Some(record(status, version, outcome, reason, now));
}

fn switch(status: &AgentStatus, next: &mut AgentStatus, version: &str, now: i64) {
    let fallback = match &status.previous_version {
        Some(previous) => Some(previous.as_str()),
        None => catalog_version(status),
    };
    next.previous_version = fallback
        .filter(|fallback| *fallback != version)
        .map(str::to_owned);
    next.candidate = None;
    next.update = Some(record(status, version, UpdateOutcome::Switched, None, now));
    run(next, version.to_owned());
}

fn turn_ended(status: &AgentStatus, next: &mut AgentStatus, outcome: &TurnOutcome, now: i64) {
    match outcome {
        TurnOutcome::Completed => {
            next.previous_version = None;
            if in_doubt(status) {
                next.state = AgentState::Ready;
                next.reason = None;
            }
        }
        TurnOutcome::Failed(failure) if failure.category == FailureCategory::NotSignedIn => {
            next.state = AgentState::NeedsSignIn;
            next.reason = Some(failure.clone());
        }
        TurnOutcome::Failed(failure)
            if status.previous_version.is_some() && fault_of_the_version(failure) =>
        {
            return_to_previous(status, next, failure, now);
        }
        TurnOutcome::Failed(failure)
            if status.previous_version.is_some()
                || matches!(
                    failure.category,
                    FailureCategory::UsageLimit | FailureCategory::NotInstalled
                ) =>
        {
            next.state = AgentState::Failed;
            next.reason = Some(failure.clone());
        }
        TurnOutcome::Failed(_) => {}
    }
}

pub(crate) fn next(status: &AgentStatus, event: &Event, now: i64) -> AgentStatus {
    let mut next = status.clone();
    let current = status.version.as_deref();
    match event {
        Event::Installed { version } if current.is_none() => {
            next.version = Some(version.clone());
            next.state = AgentState::Installed;
            next.reason = None;
            next.unproven = true;
        }
        Event::InstallFailed { version, reason } if candidate_version(status) == Some(version) => {
            next.candidate = None;
            next.update = Some(record(
                status,
                version,
                UpdateOutcome::RolledBack,
                Some(reason.clone()),
                now,
            ));
        }
        Event::InstallFailed { reason, .. } if current.is_none() || status.unproven => {
            next.version = None;
            next.state = AgentState::Failed;
            next.reason = Some(reason.clone());
            next.unproven = false;
        }
        Event::Probed { version, finding } if current == Some(version) => {
            probed_current(status, &mut next, finding, now);
        }
        Event::Probed { version, finding } if candidate_version(status) == Some(version) => {
            probed_candidate(status, &mut next, version, finding, now);
        }
        Event::UpdateRequested { version }
            if catalog_version(status).is_some_and(|running| running != version) =>
        {
            next.candidate = Some(Candidate {
                version: version.clone(),
                stage: CandidateStage::Pending,
            });
        }
        Event::Activity { waiting_for } => {
            if let Some(Candidate {
                version,
                stage: CandidateStage::WaitingForQuiet { .. },
            }) = &status.candidate
            {
                if waiting_for.is_empty() {
                    switch(status, &mut next, version, now);
                } else {
                    next.candidate = Some(Candidate {
                        version: version.clone(),
                        stage: CandidateStage::WaitingForQuiet {
                            waiting_for: waiting_for.clone(),
                        },
                    });
                }
            }
        }
        Event::TurnEnded { version, outcome } if current == Some(version) => {
            turn_ended(status, &mut next, outcome, now);
        }
        Event::LoginStarted(pending) => next.sign_in = Some(pending.clone()),
        Event::LoginEnded => next.sign_in = None,
        Event::Restart => match &status.candidate {
            Some(Candidate {
                version,
                stage: CandidateStage::Pending,
            }) => {
                next.candidate = None;
                next.update = Some(record(
                    status,
                    version,
                    UpdateOutcome::RolledBack,
                    Some(AgentFailure::new(FailureCategory::Other, CUT_OFF)),
                    now,
                ));
            }
            Some(Candidate {
                version,
                stage: CandidateStage::WaitingForQuiet { .. },
            }) => {
                next.candidate = Some(Candidate {
                    version: version.clone(),
                    stage: CandidateStage::Pending,
                });
            }
            _ => {}
        },
        _ => {}
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet, VecDeque};

    const FIRST: &str = "1.0.0";
    const NEWER: &str = "1.1.0";
    const NEWEST: &str = "1.2.0";

    fn of_the_account(failure: &AgentFailure) -> bool {
        matches!(
            failure.category,
            FailureCategory::NotSignedIn | FailureCategory::UsageLimit
        )
    }

    fn beyond_doubt(failure: &AgentFailure) -> bool {
        matches!(
            failure.category,
            FailureCategory::Crashed | FailureCategory::NotInstalled | FailureCategory::NoAnswer
        )
    }

    fn undecided(status: &AgentStatus) -> bool {
        status.previous_version.is_some()
            && status.state == AgentState::Failed
            && status
                .reason
                .as_ref()
                .is_some_and(|reason| !of_the_account(reason))
    }

    fn failure(category: FailureCategory) -> AgentFailure {
        AgentFailure {
            category,
            message: format!("{category:?}"),
            retry_at_ms: None,
            at_ms: 0,
        }
    }

    fn fresh() -> AgentStatus {
        AgentStatus {
            id: "agent".into(),
            name: "Agent".into(),
            state: AgentState::NotInstalled,
            version: None,
            reason: None,
            sign_in: None,
            unproven: false,
            previous_version: None,
            candidate: None,
            update: None,
            updated_at_ms: 0,
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Turn {
        Active,
        Uncertain,
    }

    type ActiveTurn = (String, Turn);

    #[derive(Clone, Debug)]
    enum Write {
        Finding(String, bool, bool),
        Worked(String),
        Status(Box<AgentStatus>),
        Catalog(Option<String>),
    }

    #[derive(Clone, Debug)]
    struct World {
        status: AgentStatus,
        catalog: Option<String>,
        passed: BTreeSet<String>,
        passed_since_restart: BTreeSet<String>,
        worked: BTreeSet<String>,
        turn: Option<ActiveTurn>,
        installed: BTreeSet<String>,
    }

    impl World {
        fn key(&self) -> String {
            format!(
                "{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
                serde_json::to_string(&self.status).unwrap(),
                self.catalog,
                self.passed,
                self.passed_since_restart,
                self.worked,
                self.turn,
                self.installed
            )
        }

        fn status_write(&self, next: AgentStatus) -> Vec<Write> {
            let catalog = catalog_version(&next).map(str::to_owned);
            vec![Write::Status(Box::new(next)), Write::Catalog(catalog)]
        }

        fn active(&self) -> Vec<String> {
            self.turn
                .iter()
                .map(|(version, turn)| format!("{turn:?} turn on {version}"))
                .collect()
        }
    }

    #[derive(Clone, Debug)]
    enum Step {
        Event(Event),
        StartTurn,
        TurnBecomesUncertain,
        OwnerReconciles,
        Probe(String, Finding),
        TurnEnds(TurnOutcome),
        Works,
    }

    fn every_kind_of_step() -> Vec<Step> {
        let mut steps = vec![
            Step::Event(Event::Installed {
                version: FIRST.into(),
            }),
            Step::Event(Event::UpdateRequested {
                version: NEWER.into(),
            }),
            Step::Event(Event::InstallFailed {
                version: NEWER.into(),
                reason: failure(FailureCategory::InstallFailed),
            }),
            Step::Event(Event::Activity {
                waiting_for: Vec::new(),
            }),
            Step::StartTurn,
            Step::TurnBecomesUncertain,
            Step::OwnerReconciles,
        ];
        for version in [FIRST, NEWER] {
            for finding in [
                Finding::Passed,
                Finding::RefusedForSignIn(failure(FailureCategory::NotSignedIn)),
                Finding::Failed(failure(FailureCategory::TimedOut)),
            ] {
                steps.push(Step::Probe(version.into(), finding));
            }
        }
        for outcome in [
            TurnOutcome::Completed,
            TurnOutcome::Failed(failure(FailureCategory::NoAnswer)),
            TurnOutcome::Failed(failure(FailureCategory::TimedOut)),
            TurnOutcome::Failed(failure(FailureCategory::NotSignedIn)),
            TurnOutcome::Failed(failure(FailureCategory::UsageLimit)),
        ] {
            steps.push(Step::TurnEnds(outcome));
        }
        steps
    }

    fn steps_across_three_versions() -> Vec<Step> {
        let mut steps = vec![
            Step::Event(Event::Installed {
                version: FIRST.into(),
            }),
            Step::Probe(FIRST.into(), Finding::Passed),
            Step::Event(Event::Activity {
                waiting_for: Vec::new(),
            }),
            Step::Works,
            Step::Probe(
                NEWEST.into(),
                Finding::Failed(failure(FailureCategory::TimedOut)),
            ),
        ];
        for version in [NEWER, NEWEST] {
            steps.push(Step::Event(Event::UpdateRequested {
                version: version.into(),
            }));
            steps.push(Step::Probe(version.into(), Finding::Passed));
        }
        steps
    }

    fn effects(world: &World, step: &Step) -> Option<(Vec<Write>, Option<ActiveTurn>)> {
        let mut turn = world.turn.clone();
        let writes = match step {
            Step::Event(Event::Activity { .. }) => {
                let event = Event::Activity {
                    waiting_for: world.active(),
                };
                world.status_write(next(&world.status, &event, 0))
            }
            Step::Event(event @ Event::Installed { version }) => {
                let mut writes = vec![Write::Finding(version.clone(), false, false)];
                writes.extend(world.status_write(next(&world.status, event, 0)));
                writes
            }
            Step::Event(event @ Event::UpdateRequested { version }) => {
                let mut writes = world.status_write(next(&world.status, event, 0));
                writes.push(Write::Finding(version.clone(), false, false));
                writes
            }
            Step::Event(event) => world.status_write(next(&world.status, event, 0)),
            Step::StartTurn => {
                turn.is_none().then_some(())?;
                turn = Some((catalog_version(&world.status)?.to_owned(), Turn::Active));
                Vec::new()
            }
            Step::TurnBecomesUncertain => {
                let (version, Turn::Active) = turn? else {
                    return None;
                };
                turn = Some((version, Turn::Uncertain));
                Vec::new()
            }
            Step::OwnerReconciles => {
                let (_, Turn::Uncertain) = turn? else {
                    return None;
                };
                turn = None;
                Vec::new()
            }
            Step::TurnEnds(outcome) => {
                let (version, Turn::Active) = turn? else {
                    return None;
                };
                turn = None;
                let mut writes = Vec::new();
                if *outcome == TurnOutcome::Completed {
                    writes.push(Write::Worked(version.clone()));
                }
                let event = Event::TurnEnded {
                    version,
                    outcome: outcome.clone(),
                };
                writes.extend(world.status_write(next(&world.status, &event, 0)));
                writes
            }
            Step::Works => {
                turn.is_none().then_some(())?;
                let version = catalog_version(&world.status)?.to_owned();
                let event = Event::TurnEnded {
                    version: version.clone(),
                    outcome: TurnOutcome::Completed,
                };
                let mut writes = vec![Write::Worked(version)];
                writes.extend(world.status_write(next(&world.status, &event, 0)));
                writes
            }
            Step::Probe(version, finding) => {
                world.installed.contains(version).then_some(())?;
                let passed = *finding == Finding::Passed;
                let fresh = passed && candidate_version(&world.status) == Some(version);
                let mut writes = vec![Write::Finding(version.clone(), passed, fresh)];
                let event = Event::Probed {
                    version: version.clone(),
                    finding: finding.clone(),
                };
                writes.extend(world.status_write(next(&world.status, &event, 0)));
                writes
            }
        };
        Some((writes, turn))
    }

    fn apply(world: &mut World, write: &Write) {
        match write {
            Write::Finding(version, passed, fresh) => {
                world.installed.insert(version.clone());
                if *passed {
                    world.passed.insert(version.clone());
                }
                if *fresh {
                    world.passed_since_restart.insert(version.clone());
                }
            }
            Write::Worked(version) => {
                world.worked.insert(version.clone());
            }
            Write::Status(status) => world.status = status.as_ref().clone(),
            Write::Catalog(catalog) => world.catalog = catalog.clone(),
        }
    }

    fn restart(world: &World) -> World {
        let mut restarted = world.clone();
        restarted.passed_since_restart.clear();
        if let Some((_, turn)) = &mut restarted.turn {
            *turn = Turn::Uncertain;
        }
        for write in restarted.status_write(next(&restarted.status, &Event::Restart, 0)) {
            apply(&mut restarted, &write);
        }
        restarted
    }

    fn check(before: &World, after: &World, at: &dyn Fn() -> String) {
        if let Some(catalog) = &after.catalog {
            assert!(
                after.passed.contains(catalog),
                "the catalog runs {catalog}, which never passed: {}",
                at()
            );
        }
        if let Some(version) = catalog_version(&after.status) {
            assert!(
                after.passed.contains(version),
                "the agent runs {version}, which never passed: {}",
                at()
            );
        }
        let switched = catalog_version(&before.status) != catalog_version(&after.status)
            && after.status.update.as_ref().is_some_and(|update| {
                update.outcome == UpdateOutcome::Switched
                    && after.status.version.as_deref() == Some(update.version.as_str())
            });
        assert!(
            !(switched && before.turn.is_some()),
            "switched while a turn was queued, running or uncertain: {}",
            at()
        );
        if switched {
            let version = after.status.version.clone().unwrap_or_default();
            assert!(
                after.passed_since_restart.contains(&version),
                "switched to {version} on a probe from before a restart: {}",
                at()
            );
        }
        if let Some(previous) = &after.status.previous_version {
            assert!(
                previous == FIRST || after.worked.contains(previous),
                "the fallback {previous} is a version that never worked: {}",
                at()
            );
            assert!(
                after.status.state != AgentState::Failed
                    || after
                        .status
                        .reason
                        .as_ref()
                        .is_some_and(|reason| !beyond_doubt(reason)),
                "a version at fault beyond doubt stayed on with a fallback in reach: {}",
                at()
            );
            assert!(
                !(undecided(&after.status) && routable(&after.status)),
                "work goes to a new version whose failure is still undecided: {}",
                at()
            );
        }
        if let Some(waiting) = awaits_sign_in(&after.status) {
            assert_ne!(
                after.status.version.as_deref(),
                Some(waiting),
                "a version waiting for sign-in runs: {}",
                at()
            );
            assert_ne!(
                after.catalog.as_deref(),
                Some(waiting),
                "the catalog runs a version waiting for sign-in: {}",
                at()
            );
        }
        if let Some((version, _)) = &after.turn {
            assert!(
                after.passed.contains(version),
                "work went to {version}, which never passed: {}",
                at()
            );
        }
        if routable(&after.status) && after.catalog.as_deref() == catalog_version(&after.status) {
            assert!(
                after
                    .passed
                    .contains(catalog_version(&after.status).unwrap_or_default()),
                "routing reaches a version that never passed: {}",
                at()
            );
        }
    }

    fn successors(world: &World, steps: &[Step], at: &dyn Fn() -> String) -> Vec<(World, String)> {
        let mut found = Vec::new();
        for step in steps {
            let Some((writes, turn)) = effects(world, step) else {
                continue;
            };
            let name = format!("{step:?}");
            let mut partial = world.clone();
            partial.turn = turn;
            for (index, write) in writes.iter().enumerate() {
                let before = partial.clone();
                apply(&mut partial, write);
                let here = || format!("{} -> {name} write {index}", at());
                check(&before, &partial, &here);
                if index + 1 < writes.len() {
                    let restarted = restart(&partial);
                    let stopped = || format!("{} -> stop and restart", here());
                    check(&partial, &restarted, &stopped);
                    assert_eq!(
                        restarted.catalog.as_deref(),
                        catalog_version(&restarted.status),
                        "after a restart the catalog follows the agent: {}",
                        stopped()
                    );
                    found.push((restarted, format!("{name} stopped after write {index}")));
                }
            }
            let on_current = match step {
                Step::Probe(version, Finding::Failed(reason)) => world
                    .status
                    .version
                    .as_ref()
                    .filter(|current| *current == version)
                    .map(|_| (reason, true)),
                Step::TurnEnds(TurnOutcome::Failed(reason)) => world
                    .turn
                    .as_ref()
                    .filter(|(version, _)| world.status.version.as_ref() == Some(version))
                    .map(|_| (reason, false)),
                _ => None,
            };
            let blamed = on_current.is_some_and(|(reason, probed)| {
                beyond_doubt(reason)
                    || (probed && undecided(&world.status) && !of_the_account(reason))
            });
            let doubted = on_current.is_some_and(|(reason, _)| {
                !blamed && !beyond_doubt(reason) && !of_the_account(reason)
            });
            if let Step::Probe(version, Finding::Passed) = step
                && world.status.version.as_ref() == Some(version)
                && undecided(&world.status)
            {
                assert!(
                    partial.status.version == world.status.version && routable(&partial.status),
                    "a fresh probe that passed did not settle the doubt: {} -> {name}",
                    at()
                );
            }
            if let (true, Some(_)) = (doubted, &world.status.previous_version) {
                assert!(
                    partial.status.version == world.status.version && undecided(&partial.status),
                    "a failure that may not be the new version's own was not held for a fresh probe: {} -> {name}",
                    at()
                );
            }
            if let (true, Some(fallback)) = (blamed, &world.status.previous_version) {
                let record = partial.status.update.as_ref();
                assert!(
                    partial.status.version.as_ref() == Some(fallback)
                        && record.is_some_and(|record| {
                            record.outcome == UpdateOutcome::Returned && record.reason.is_some()
                        }),
                    "a failed update did not roll back by itself and say why: {} -> {name}",
                    at()
                );
            }
            found.push((partial, name));
        }
        found.push((restart(world), "restart".into()));
        found
    }

    fn explore(steps: &[Step], max_depth: usize) -> usize {
        let start = World {
            status: fresh(),
            catalog: None,
            passed: BTreeSet::new(),
            passed_since_restart: BTreeSet::new(),
            worked: BTreeSet::new(),
            turn: None,
            installed: BTreeSet::new(),
        };
        let mut seen = HashSet::from([start.key()]);
        let mut explored: Vec<(Option<usize>, String)> = vec![(None, "start".into())];
        let mut queue = VecDeque::from([(start, 0_usize, 0_usize)]);
        while let Some((world, index, depth)) = queue.pop_front() {
            if depth >= max_depth {
                continue;
            }
            let at = || {
                let mut names = Vec::new();
                let mut cursor = Some(index);
                while let Some(position) = cursor {
                    names.push(explored[position].1.clone());
                    cursor = explored[position].0;
                }
                names.reverse();
                names.join(" -> ")
            };
            for (successor, step) in successors(&world, steps, &at) {
                if seen.insert(successor.key()) {
                    explored.push((Some(index), step));
                    queue.push_back((successor, explored.len() - 1, depth + 1));
                }
            }
        }
        seen.len()
    }

    #[test]
    fn every_bounded_sequence_of_events_and_stops_keeps_the_update_invariants() {
        let states = explore(&every_kind_of_step(), 9);
        assert!(states > 5_000, "explored {states} states");
    }

    #[test]
    fn updates_across_three_versions_keep_a_fallback_that_worked() {
        let states = explore(&steps_across_three_versions(), 8);
        assert!(states > 5_000, "explored {states} states");
    }

    #[test]
    fn a_new_version_whose_first_turn_fails_for_an_unclear_reason_waits_for_a_fresh_probe() {
        let mut switched = fresh();
        for event in [
            Event::Installed {
                version: FIRST.into(),
            },
            Event::Probed {
                version: FIRST.into(),
                finding: Finding::Passed,
            },
            Event::UpdateRequested {
                version: NEWER.into(),
            },
            Event::Probed {
                version: NEWER.into(),
                finding: Finding::Passed,
            },
            Event::Activity {
                waiting_for: Vec::new(),
            },
        ] {
            switched = next(&switched, &event, 0);
        }
        let timed_out = failure(FailureCategory::TimedOut);
        let probed = |status: &AgentStatus, finding: Finding| {
            let event = Event::Probed {
                version: NEWER.into(),
                finding,
            };
            next(status, &event, 0)
        };

        let held = next(
            &switched,
            &Event::TurnEnded {
                version: NEWER.into(),
                outcome: TurnOutcome::Failed(timed_out.clone()),
            },
            0,
        );
        let kept = probed(&held, Finding::Passed);
        let returned = probed(&held, Finding::Failed(timed_out.clone()));

        assert_eq!(held.version.as_deref(), Some(NEWER));
        assert_eq!(held.previous_version.as_deref(), Some(FIRST));
        assert_eq!(held.state, AgentState::Failed);
        assert_eq!(held.reason.as_ref(), Some(&timed_out));
        assert!(in_doubt(&held) && !routable(&held));
        assert_eq!(kept.version.as_deref(), Some(NEWER));
        assert!(routable(&kept) && !in_doubt(&kept));
        assert_eq!(returned.version.as_deref(), Some(FIRST));
        assert_eq!(returned.update.unwrap().outcome, UpdateOutcome::Returned);
    }

    #[test]
    fn a_newer_version_refused_for_sign_in_waits_and_takes_over_only_once_signed_in() {
        let mut status = fresh();
        for event in [
            Event::Installed {
                version: FIRST.into(),
            },
            Event::Probed {
                version: FIRST.into(),
                finding: Finding::Passed,
            },
            Event::UpdateRequested {
                version: NEWER.into(),
            },
            Event::Probed {
                version: NEWER.into(),
                finding: Finding::RefusedForSignIn(failure(FailureCategory::NotSignedIn)),
            },
        ] {
            status = next(&status, &event, 0);
        }
        let waiting = status.clone();
        let still = next(
            &status,
            &Event::Activity {
                waiting_for: Vec::new(),
            },
            0,
        );
        status = next(
            &still,
            &Event::Probed {
                version: NEWER.into(),
                finding: Finding::Passed,
            },
            0,
        );
        let switched = next(
            &status,
            &Event::Activity {
                waiting_for: Vec::new(),
            },
            0,
        );

        assert_eq!(stage(&waiting), Stage::WaitingForSignIn);
        assert_eq!(waiting.version.as_deref(), Some(FIRST));
        assert_eq!(waiting.state, AgentState::Ready);
        assert_eq!(
            waiting.update.as_ref().unwrap().outcome,
            UpdateOutcome::WaitingForSignIn
        );
        assert_eq!(still.version.as_deref(), Some(FIRST));
        assert_eq!(stage(&switched), Stage::Switched);
        assert_eq!(switched.version.as_deref(), Some(NEWER));
        assert_eq!(switched.previous_version.as_deref(), Some(FIRST));
    }

    #[test]
    fn a_switched_version_whose_first_work_fails_for_its_own_fault_returns_and_says_why() {
        let mut status = fresh();
        for event in [
            Event::Installed {
                version: FIRST.into(),
            },
            Event::Probed {
                version: FIRST.into(),
                finding: Finding::Passed,
            },
            Event::UpdateRequested {
                version: NEWER.into(),
            },
            Event::Probed {
                version: NEWER.into(),
                finding: Finding::Passed,
            },
            Event::Activity {
                waiting_for: Vec::new(),
            },
        ] {
            status = next(&status, &event, 0);
        }
        let signed_out = next(
            &status,
            &Event::TurnEnded {
                version: NEWER.into(),
                outcome: TurnOutcome::Failed(failure(FailureCategory::NotSignedIn)),
            },
            0,
        );
        let returned = next(
            &status,
            &Event::TurnEnded {
                version: NEWER.into(),
                outcome: TurnOutcome::Failed(failure(FailureCategory::Crashed)),
            },
            0,
        );
        let worked = next(
            &status,
            &Event::TurnEnded {
                version: NEWER.into(),
                outcome: TurnOutcome::Completed,
            },
            0,
        );
        let later = next(
            &worked,
            &Event::TurnEnded {
                version: NEWER.into(),
                outcome: TurnOutcome::Failed(failure(FailureCategory::Crashed)),
            },
            0,
        );

        assert_eq!(signed_out.version.as_deref(), Some(NEWER));
        assert_eq!(signed_out.state, AgentState::NeedsSignIn);
        assert_eq!(returned.version.as_deref(), Some(FIRST));
        assert_eq!(stage(&returned), Stage::Returned);
        let record = returned.update.unwrap();
        assert_eq!(record.version, NEWER);
        assert_eq!(record.reason.unwrap().category, FailureCategory::Crashed);
        assert_eq!(worked.previous_version, None);
        assert_eq!(later.version.as_deref(), Some(NEWER));
    }
}
