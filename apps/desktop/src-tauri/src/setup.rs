use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ELEVATED_FLAG: &str = "--prepare-windows";
pub const ELEVATED_REFUSED_EXIT: i32 = 3;
pub const ELEVATED_DONE_EXIT: i32 = 0;
pub const ELEVATED_FAILED_EXIT: i32 = 1;
pub const ELEVATED_UNKNOWN_EXIT: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    WindowsComponents,
    WindowsUpdate,
    Restart,
    Distribution,
    LinuxUser,
    Packages,
}

impl Step {
    pub const ALL: [Self; 6] = [
        Self::WindowsComponents,
        Self::WindowsUpdate,
        Self::Restart,
        Self::Distribution,
        Self::LinuxUser,
        Self::Packages,
    ];

    pub fn is_elevated(self) -> bool {
        matches!(self, Self::WindowsComponents | Self::WindowsUpdate)
    }

    pub fn needs_press(self) -> bool {
        self.is_elevated() || self == Self::Restart
    }

    pub fn elevated_argument(self) -> Option<&'static str> {
        match self {
            Self::WindowsComponents => Some("components"),
            Self::WindowsUpdate => Some("update"),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    Shell,
    Elevated(Step),
    Refused,
}

pub fn launch_of(arguments: &[String]) -> Launch {
    match arguments {
        [_, flag, rest @ ..] if flag == ELEVATED_FLAG => match rest {
            [name] => Step::ALL
                .into_iter()
                .find(|step| step.elevated_argument() == Some(name.as_str()))
                .map_or(Launch::Refused, Launch::Elevated),
            _ => Launch::Refused,
        },
        _ => Launch::Shell,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Boot(pub u64);

impl Boot {
    const SAME_WITHIN_SECONDS: u64 = 120;

    pub fn is_same(self, other: Self) -> bool {
        self.0.abs_diff(other.0) <= Self::SAME_WITHIN_SECONDS
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ended {
    Done,
    Failed(String),
    Unknown,
    Declined,
}

pub fn ended_from_elevated_exit(code: u32) -> Ended {
    match i32::try_from(code) {
        Ok(ELEVATED_DONE_EXIT) => Ended::Done,
        Ok(ELEVATED_FAILED_EXIT) => {
            Ended::Failed("Windows Subsystem for Linux reported an error".to_string())
        }
        Ok(ELEVATED_REFUSED_EXIT) => {
            Ended::Failed("the elevated start did not recognize its step".to_string())
        }
        _ => Ended::Unknown,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Attempt {
    Started,
    Done { boot: Boot },
    Failed { detail: String },
    Unknown,
    Declined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Restart {
    pub boot: Boot,
    pub reopens: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Progress {
    pub attempts: BTreeMap<Step, Attempt>,
    pub restart: Option<Restart>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Linux {
    Unreachable,
    NoUser,
    Lacking,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Subsystem {
    Missing,
    Outdated,
    NoDistribution,
    Unreadable,
    VersionOne,
    Ubuntu(Linux),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Machine {
    pub boot: Boot,
    pub subsystem: Subsystem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blocked {
    Unreadable,
    VersionOne,
    Unreachable,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Wait {
    Consent(Step),
    Declined(Step),
    Failed { step: Step, detail: String },
    Stalled(Step),
    Unknown(Step),
    Restart { reopens: bool },
    Blocked(Blocked),
}

impl Wait {
    pub fn consents_to(&self) -> Option<Step> {
        match self {
            Self::Consent(step)
            | Self::Declined(step)
            | Self::Failed { step, .. }
            | Self::Stalled(step)
            | Self::Unknown(step) => Some(*step),
            Self::Restart { .. } => Some(Step::Restart),
            Self::Blocked(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Idle,
    Observing { consent: Option<Step> },
    Running { step: Step, boot: Boot },
    Registering,
    Waiting(Wait),
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    Start,
    Pressed,
    Observed(Machine),
    Finished(Step, Ended),
    Resumable(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Running(Step),
    Waiting(Wait),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Observe,
    Record(Progress),
    Forget,
    RegisterResume,
    Show(Shown),
    Run(Step),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Setup {
    pub phase: Phase,
    pub progress: Progress,
}

impl Setup {
    pub fn resume(mut progress: Progress) -> Self {
        for attempt in progress.attempts.values_mut() {
            if *attempt == Attempt::Started {
                *attempt = Attempt::Unknown;
            }
        }
        Self {
            phase: Phase::Idle,
            progress,
        }
    }
}

enum Need {
    Nothing,
    Blocked(Blocked),
    Step(Step),
}

fn need(subsystem: Subsystem) -> Need {
    match subsystem {
        Subsystem::Missing => Need::Step(Step::WindowsComponents),
        Subsystem::Outdated => Need::Step(Step::WindowsUpdate),
        Subsystem::NoDistribution => Need::Step(Step::Distribution),
        Subsystem::Unreadable => Need::Blocked(Blocked::Unreadable),
        Subsystem::VersionOne => Need::Blocked(Blocked::VersionOne),
        Subsystem::Ubuntu(Linux::Unreachable) => Need::Blocked(Blocked::Unreachable),
        Subsystem::Ubuntu(Linux::NoUser) => Need::Step(Step::LinuxUser),
        Subsystem::Ubuntu(Linux::Lacking) => Need::Step(Step::Packages),
        Subsystem::Ubuntu(Linux::Ready) => Need::Nothing,
    }
}

pub fn transition(setup: &Setup, event: Event) -> (Setup, Vec<Action>) {
    let mut next = setup.clone();
    let actions = match (&setup.phase, event) {
        (Phase::Idle | Phase::Ready | Phase::Waiting(_), Event::Start)
        | (Phase::Idle | Phase::Ready, Event::Pressed) => observe(&mut next, None),
        (Phase::Waiting(wait), Event::Pressed) => observe(&mut next, wait.consents_to()),
        (Phase::Observing { consent }, Event::Observed(machine)) => {
            decide(&mut next, machine, *consent)
        }
        (Phase::Running { step, boot }, Event::Finished(finished, ended)) if finished == *step => {
            finish(&mut next, *step, *boot, ended)
        }
        (Phase::Registering, Event::Resumable(reopens)) => resumable(&mut next, reopens),
        _ => Vec::new(),
    };
    (next, actions)
}

fn observe(next: &mut Setup, consent: Option<Step>) -> Vec<Action> {
    next.phase = Phase::Observing { consent };
    vec![Action::Observe]
}

fn wait(next: &mut Setup, wait: Wait) -> Vec<Action> {
    next.phase = Phase::Waiting(wait.clone());
    vec![Action::Show(Shown::Waiting(wait))]
}

fn run(next: &mut Setup, step: Step, boot: Boot) -> Vec<Action> {
    next.progress.attempts.insert(step, Attempt::Started);
    next.phase = Phase::Running { step, boot };
    vec![
        Action::Record(next.progress.clone()),
        Action::Show(Shown::Running(step)),
        Action::Run(step),
    ]
}

fn ask_restart(next: &mut Setup, boot: Boot) -> Vec<Action> {
    next.progress.restart = Some(Restart {
        boot,
        reopens: false,
    });
    next.progress.attempts.remove(&Step::Restart);
    next.phase = Phase::Registering;
    vec![
        Action::Record(next.progress.clone()),
        Action::RegisterResume,
    ]
}

fn decide(next: &mut Setup, machine: Machine, consent: Option<Step>) -> Vec<Action> {
    let step = match need(machine.subsystem) {
        Need::Nothing => {
            next.phase = Phase::Ready;
            next.progress = Progress::default();
            return vec![Action::Forget];
        }
        Need::Blocked(blocked) => return wait(next, Wait::Blocked(blocked)),
        Need::Step(step) => step,
    };
    let pending_restart = next
        .progress
        .restart
        .filter(|restart| restart.boot.is_same(machine.boot));
    if let (true, Some(restart)) = (step.is_elevated(), pending_restart) {
        if consent == Some(Step::Restart) {
            return run(next, Step::Restart, machine.boot);
        }
        let shown = match next.progress.attempts.get(&Step::Restart) {
            Some(Attempt::Failed { detail }) => Wait::Failed {
                step: Step::Restart,
                detail: detail.clone(),
            },
            _ => Wait::Restart {
                reopens: restart.reopens,
            },
        };
        return wait(next, shown);
    }
    if consent == Some(step) {
        return run(next, step, machine.boot);
    }
    match next.progress.attempts.get(&step).cloned() {
        None if step.needs_press() => wait(next, Wait::Consent(step)),
        None => run(next, step, machine.boot),
        Some(Attempt::Started | Attempt::Unknown) => wait(next, Wait::Unknown(step)),
        Some(Attempt::Declined) => wait(next, Wait::Declined(step)),
        Some(Attempt::Failed { detail }) => wait(next, Wait::Failed { step, detail }),
        Some(Attempt::Done { boot }) if step.is_elevated() && boot.is_same(machine.boot) => {
            ask_restart(next, machine.boot)
        }
        Some(Attempt::Done { .. }) => wait(next, Wait::Stalled(step)),
    }
}

fn finish(next: &mut Setup, step: Step, boot: Boot, ended: Ended) -> Vec<Action> {
    let attempt = match ended {
        Ended::Done => Attempt::Done { boot },
        Ended::Failed(detail) => Attempt::Failed { detail },
        Ended::Unknown => Attempt::Unknown,
        Ended::Declined => Attempt::Declined,
    };
    let is_declined = attempt == Attempt::Declined;
    next.progress.attempts.insert(step, attempt);
    let mut actions = vec![Action::Record(next.progress.clone())];
    if is_declined {
        actions.extend(wait(next, Wait::Declined(step)));
    } else {
        actions.extend(observe(next, None));
    }
    actions
}

fn resumable(next: &mut Setup, reopens: bool) -> Vec<Action> {
    if let Some(restart) = next.progress.restart.as_mut() {
        restart.reopens = reopens;
    }
    let mut actions = vec![Action::Record(next.progress.clone())];
    actions.extend(wait(next, Wait::Restart { reopens }));
    actions
}

pub trait Port {
    fn observe(&mut self) -> Machine;
    fn run(&mut self, step: Step) -> Ended;
    fn register_resume(&mut self) -> bool;
    fn record(&mut self, progress: &Progress) -> bool;
    fn forget(&mut self);
    fn show(&mut self, shown: &Shown);
}

pub fn drive(setup: Setup, event: Event, port: &mut impl Port) -> Setup {
    let mut setup = setup;
    let mut next_event = Some(event);
    while let Some(event) = next_event.take() {
        let (after, actions) = transition(&setup, event);
        setup = after;
        let mut is_recorded = false;
        for action in actions {
            match action {
                Action::Observe => next_event = Some(Event::Observed(port.observe())),
                Action::Record(progress) => is_recorded = port.record(&progress),
                Action::Forget => port.forget(),
                Action::RegisterResume => {
                    next_event = Some(Event::Resumable(port.register_resume()))
                }
                Action::Show(shown) => port.show(&shown),
                Action::Run(step) if is_recorded => {
                    next_event = Some(Event::Finished(step, port.run(step)))
                }
                Action::Run(step) => {
                    next_event = Some(Event::Finished(
                        step,
                        Ended::Failed("Code Goblins could not save its progress".to_string()),
                    ))
                }
            }
        }
    }
    setup
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet, VecDeque};

    const FIRST_BOOT: Boot = Boot(1_000);
    const SECOND_BOOT: Boot = Boot(90_000);
    const EXPLORATION_DEPTH: usize = 10;
    const EXPLORATION_LIMIT: usize = 400_000;
    const DETAIL: &str = "refused";

    const SUBSYSTEMS: [Subsystem; 9] = [
        Subsystem::Missing,
        Subsystem::Outdated,
        Subsystem::NoDistribution,
        Subsystem::Unreadable,
        Subsystem::VersionOne,
        Subsystem::Ubuntu(Linux::Unreachable),
        Subsystem::Ubuntu(Linux::NoUser),
        Subsystem::Ubuntu(Linux::Lacking),
        Subsystem::Ubuntu(Linux::Ready),
    ];

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Awaiting {
        Nothing,
        Observation,
        Run(Step),
        Resume,
    }

    fn awaiting(actions: &[Action]) -> Awaiting {
        let mut requests = actions.iter().filter_map(|action| match action {
            Action::Observe => Some(Awaiting::Observation),
            Action::Run(step) => Some(Awaiting::Run(*step)),
            Action::RegisterResume => Some(Awaiting::Resume),
            _ => None,
        });
        let first = requests.next().unwrap_or(Awaiting::Nothing);
        assert_eq!(requests.next(), None, "two requests in flight: {actions:?}");
        first
    }

    fn machines() -> Vec<Machine> {
        [FIRST_BOOT, SECOND_BOOT]
            .into_iter()
            .flat_map(|boot| {
                SUBSYSTEMS
                    .into_iter()
                    .map(move |subsystem| Machine { boot, subsystem })
            })
            .collect()
    }

    fn endings(step: Step) -> Vec<Ended> {
        let mut endings = vec![Ended::Done, Ended::Failed(DETAIL.into()), Ended::Unknown];
        if step.is_elevated() {
            endings.push(Ended::Declined);
        }
        endings
    }

    fn answers(awaiting: Awaiting) -> Vec<Event> {
        match awaiting {
            Awaiting::Nothing => vec![Event::Start, Event::Pressed],
            Awaiting::Observation => machines().into_iter().map(Event::Observed).collect(),
            Awaiting::Run(step) => endings(step)
                .into_iter()
                .map(|ended| Event::Finished(step, ended))
                .collect(),
            Awaiting::Resume => vec![Event::Resumable(true), Event::Resumable(false)],
        }
    }

    fn strays(awaiting: Awaiting) -> Vec<Event> {
        let mut strays = vec![Event::Start, Event::Pressed];
        if awaiting != Awaiting::Observation {
            strays.push(Event::Observed(Machine {
                boot: FIRST_BOOT,
                subsystem: Subsystem::NoDistribution,
            }));
        }
        if awaiting != Awaiting::Resume {
            strays.push(Event::Resumable(true));
        }
        for step in Step::ALL {
            if awaiting != Awaiting::Run(step) {
                strays.push(Event::Finished(step, Ended::Done));
            }
        }
        strays
    }

    fn initial_setups() -> Vec<Setup> {
        let mut progresses = vec![Progress::default()];
        for step in Step::ALL {
            for attempt in [
                Attempt::Started,
                Attempt::Done { boot: FIRST_BOOT },
                Attempt::Failed {
                    detail: DETAIL.into(),
                },
                Attempt::Unknown,
                Attempt::Declined,
            ] {
                progresses.push(Progress {
                    attempts: BTreeMap::from([(step, attempt)]),
                    restart: None,
                });
            }
        }
        for reopens in [true, false] {
            progresses.push(Progress {
                attempts: BTreeMap::from([(
                    Step::WindowsComponents,
                    Attempt::Done { boot: FIRST_BOOT },
                )]),
                restart: Some(Restart {
                    boot: FIRST_BOOT,
                    reopens,
                }),
            });
        }
        progresses.into_iter().map(Setup::resume).collect()
    }

    fn check_edge(before: &Setup, event: &Event, after: &Setup, actions: &[Action]) -> Awaiting {
        let next = awaiting(actions);
        for (index, action) in actions.iter().enumerate() {
            let Action::Run(step) = action else { continue };
            assert!(
                matches!(event, Event::Observed(_)),
                "{step:?} ran without a fresh observation, after {event:?}"
            );
            assert!(
                actions[..index].iter().any(|earlier| matches!(
                    earlier,
                    Action::Record(progress) if progress.attempts.get(step) == Some(&Attempt::Started)
                )),
                "{step:?} ran before it was recorded as started: {actions:?}"
            );
            let had_attempt = before.progress.attempts.contains_key(step);
            if had_attempt || step.needs_press() {
                assert_eq!(
                    before.phase,
                    Phase::Observing {
                        consent: Some(*step)
                    },
                    "{step:?} ran again or without the owner's press, from {before:?}"
                );
            }
        }
        if let Phase::Observing { consent: Some(_) } = after.phase
            && after.phase != before.phase
        {
            assert_eq!(*event, Event::Pressed, "consent without a press: {event:?}");
        }
        if next == Awaiting::Nothing {
            match &after.phase {
                Phase::Ready => {}
                Phase::Waiting(wait) => assert!(
                    after.phase == before.phase
                        || actions.contains(&Action::Show(Shown::Waiting(wait.clone()))),
                    "{wait:?} entered without being shown"
                ),
                other => panic!("settled in {other:?} with nothing in flight after {event:?}"),
            }
        }
        next
    }

    type Node = (Setup, Awaiting);

    struct Explored {
        nodes: Vec<Node>,
        automatic: Vec<Vec<usize>>,
    }

    fn explore() -> Explored {
        let mut index: HashMap<Node, usize> = HashMap::new();
        let mut explored = Explored {
            nodes: Vec::new(),
            automatic: Vec::new(),
        };
        let mut frontier = VecDeque::new();
        let mut add = |node: Node,
                       depth: usize,
                       explored: &mut Explored,
                       frontier: &mut VecDeque<(usize, usize)>| {
            if let Some(known) = index.get(&node) {
                return *known;
            }
            let id = explored.nodes.len();
            assert!(
                id < EXPLORATION_LIMIT,
                "the explored state space passed {EXPLORATION_LIMIT}"
            );
            index.insert(node.clone(), id);
            explored.nodes.push(node);
            explored.automatic.push(Vec::new());
            frontier.push_back((id, depth));
            id
        };
        for setup in initial_setups() {
            add((setup, Awaiting::Nothing), 0, &mut explored, &mut frontier);
        }
        while let Some((id, depth)) = frontier.pop_front() {
            if depth == EXPLORATION_DEPTH {
                continue;
            }
            let (setup, waiting_for) = explored.nodes[id].clone();
            if waiting_for != Awaiting::Nothing {
                for stray in strays(waiting_for) {
                    let (after, actions) = transition(&setup, stray.clone());
                    assert_eq!(
                        (&after, actions.as_slice()),
                        (&setup, &[][..]),
                        "{stray:?} was not ignored while awaiting {waiting_for:?}"
                    );
                }
            }
            for event in answers(waiting_for) {
                let (after, actions) = transition(&setup, event.clone());
                let next = check_edge(&setup, &event, &after, &actions);
                let child = add((after, next), depth + 1, &mut explored, &mut frontier);
                if waiting_for != Awaiting::Nothing {
                    explored.automatic[id].push(child);
                }
            }
        }
        explored
    }

    fn longest_automatic_run(
        id: usize,
        automatic: &[Vec<usize>],
        on_path: &mut HashSet<usize>,
        known: &mut HashMap<usize, usize>,
    ) -> usize {
        if let Some(length) = known.get(&id) {
            return *length;
        }
        assert!(
            on_path.insert(id),
            "automatic events loop through state {id}"
        );
        let length = automatic[id]
            .iter()
            .map(|child| 1 + longest_automatic_run(*child, automatic, on_path, known))
            .max()
            .unwrap_or(0);
        on_path.remove(&id);
        known.insert(id, length);
        length
    }

    fn waits_in(nodes: &[Node]) -> HashSet<Wait> {
        nodes
            .iter()
            .filter_map(|(setup, _)| match &setup.phase {
                Phase::Waiting(wait) => Some(wait.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn reachable_waits() -> HashSet<Wait> {
        waits_in(&explore().nodes)
    }

    #[test]
    fn every_event_sequence_keeps_the_invariants_and_settles_where_the_owner_can_act() {
        let explored = explore();
        assert!(
            explored.nodes.len() > 50_000,
            "explored only {} states",
            explored.nodes.len()
        );
        let mut known = HashMap::new();
        let longest = (0..explored.nodes.len())
            .map(|id| {
                longest_automatic_run(id, &explored.automatic, &mut HashSet::new(), &mut known)
            })
            .max()
            .unwrap_or(0);
        let observe_and_finish_each_step_then_settle = 2 * Step::ALL.len() + 2;
        assert!(
            longest <= observe_and_finish_each_step_then_settle,
            "an automatic run took {longest} events"
        );
        let waits = waits_in(&explored.nodes);
        for step in [Step::WindowsComponents, Step::WindowsUpdate] {
            assert!(waits.contains(&Wait::Consent(step)));
            assert!(waits.contains(&Wait::Declined(step)));
        }
        assert!(waits.contains(&Wait::Restart { reopens: true }));
        assert!(waits.contains(&Wait::Restart { reopens: false }));
        for step in [Step::Distribution, Step::LinuxUser, Step::Packages] {
            assert!(waits.contains(&Wait::Unknown(step)));
            assert!(waits.contains(&Wait::Stalled(step)));
        }
    }

    #[derive(Default)]
    struct Scripted {
        observations: VecDeque<Machine>,
        endings: VecDeque<Ended>,
        is_record_refused: bool,
        is_resume_refused: bool,
        ran: Vec<Step>,
        recorded: Vec<Progress>,
        forgotten: usize,
        shown: Vec<Shown>,
    }

    impl Port for Scripted {
        fn observe(&mut self) -> Machine {
            self.observations
                .pop_front()
                .expect("an observation was scripted")
        }

        fn run(&mut self, step: Step) -> Ended {
            self.ran.push(step);
            self.endings.pop_front().expect("an ending was scripted")
        }

        fn register_resume(&mut self) -> bool {
            !self.is_resume_refused
        }

        fn record(&mut self, progress: &Progress) -> bool {
            self.recorded.push(progress.clone());
            !self.is_record_refused
        }

        fn forget(&mut self) {
            self.forgotten += 1;
        }

        fn show(&mut self, shown: &Shown) {
            self.shown.push(shown.clone());
        }
    }

    fn at(boot: Boot, subsystem: Subsystem) -> Machine {
        Machine { boot, subsystem }
    }

    fn scripted(observations: &[Machine], endings: &[Ended]) -> Scripted {
        Scripted {
            observations: observations.iter().copied().collect(),
            endings: endings.iter().cloned().collect(),
            ..Scripted::default()
        }
    }

    #[test]
    fn a_machine_without_wsl_is_prepared_across_one_restart() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
            ],
            &[Ended::Done],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Consent(Step::WindowsComponents))
        );
        assert!(
            port.ran.is_empty(),
            "nothing changes before the owner's press"
        );

        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, Phase::Waiting(Wait::Restart { reopens: true }));
        assert_eq!(port.ran, [Step::WindowsComponents]);
        let saved = port.recorded.last().expect("progress recorded").clone();
        assert_eq!(
            saved.restart,
            Some(Restart {
                boot: FIRST_BOOT,
                reopens: true
            })
        );

        let mut after_restart = scripted(
            &[
                at(SECOND_BOOT, Subsystem::NoDistribution),
                at(SECOND_BOOT, Subsystem::Ubuntu(Linux::NoUser)),
                at(SECOND_BOOT, Subsystem::Ubuntu(Linux::Lacking)),
                at(SECOND_BOOT, Subsystem::Ubuntu(Linux::Ready)),
            ],
            &[Ended::Done, Ended::Done, Ended::Done],
        );
        let setup = drive(Setup::resume(saved), Event::Start, &mut after_restart);
        assert_eq!(setup.phase, Phase::Ready);
        assert_eq!(
            after_restart.ran,
            [Step::Distribution, Step::LinuxUser, Step::Packages]
        );
        assert_eq!(after_restart.forgotten, 1);
        assert_eq!(setup.progress, Progress::default());
    }

    #[test]
    fn reopening_before_the_restart_asks_for_the_restart_again_and_runs_nothing() {
        let saved = Progress {
            attempts: BTreeMap::from([(
                Step::WindowsComponents,
                Attempt::Done { boot: FIRST_BOOT },
            )]),
            restart: Some(Restart {
                boot: FIRST_BOOT,
                reopens: true,
            }),
        };
        let mut port = scripted(&[at(Boot(FIRST_BOOT.0 + 60), Subsystem::Missing)], &[]);
        let setup = drive(Setup::resume(saved), Event::Start, &mut port);
        assert_eq!(setup.phase, Phase::Waiting(Wait::Restart { reopens: true }));
        assert!(port.ran.is_empty());
    }

    #[test]
    fn the_restart_press_restarts_and_a_restart_that_changed_nothing_is_shown() {
        let saved = Progress {
            attempts: BTreeMap::from([(
                Step::WindowsComponents,
                Attempt::Done { boot: FIRST_BOOT },
            )]),
            restart: Some(Restart {
                boot: FIRST_BOOT,
                reopens: false,
            }),
        };
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
            ],
            &[Ended::Done],
        );
        let setup = drive(Setup::resume(saved), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(port.ran, [Step::Restart]);
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Restart { reopens: false })
        );

        let mut later = scripted(&[at(SECOND_BOOT, Subsystem::Missing)], &[]);
        let setup = drive(Setup::resume(setup.progress), Event::Start, &mut later);
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Stalled(Step::WindowsComponents))
        );
        assert!(later.ran.is_empty());
    }

    #[test]
    fn a_declined_prompt_is_shown_and_the_same_press_asks_again() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Outdated),
                at(FIRST_BOOT, Subsystem::Outdated),
                at(FIRST_BOOT, Subsystem::Outdated),
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Ready)),
            ],
            &[Ended::Declined, Ended::Done, Ended::Done],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Consent(Step::WindowsUpdate))
        );
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Declined(Step::WindowsUpdate))
        );
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, Phase::Ready);
        assert_eq!(
            port.ran,
            [Step::WindowsUpdate, Step::WindowsUpdate, Step::Distribution]
        );
    }

    #[test]
    fn a_step_interrupted_by_a_crash_is_observed_and_never_repeated_by_itself() {
        let interrupted = Progress {
            attempts: BTreeMap::from([(Step::Distribution, Attempt::Started)]),
            restart: None,
        };
        let mut still_missing = scripted(&[at(FIRST_BOOT, Subsystem::NoDistribution)], &[]);
        let setup = drive(
            Setup::resume(interrupted.clone()),
            Event::Start,
            &mut still_missing,
        );
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Unknown(Step::Distribution))
        );
        assert!(still_missing.ran.is_empty());

        let mut it_happened = scripted(&[at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Ready))], &[]);
        let setup = drive(Setup::resume(interrupted), Event::Start, &mut it_happened);
        assert_eq!(setup.phase, Phase::Ready);
        assert!(it_happened.ran.is_empty());
    }

    #[test]
    fn a_timed_out_step_is_observed_before_anything_else_and_left_to_the_owner() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Lacking)),
                at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Lacking)),
            ],
            &[Ended::Unknown],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        assert_eq!(setup.phase, Phase::Waiting(Wait::Unknown(Step::Packages)));
        assert_eq!(port.ran, [Step::Packages]);
    }

    #[test]
    fn a_step_whose_start_cannot_be_recorded_is_not_run() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::NoDistribution),
            ],
            &[],
        );
        port.is_record_refused = true;
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        assert!(port.ran.is_empty());
        assert!(matches!(
            setup.phase,
            Phase::Waiting(Wait::Failed {
                step: Step::Distribution,
                ..
            })
        ));
    }

    #[test]
    fn a_resume_that_cannot_be_registered_asks_the_owner_to_reopen() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
            ],
            &[Ended::Done],
        );
        port.is_resume_refused = true;
        let setup = drive(
            Setup::resume(Progress::default()),
            Event::Pressed,
            &mut port,
        );
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Consent(Step::WindowsComponents))
        );
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(
            setup.phase,
            Phase::Waiting(Wait::Restart { reopens: false })
        );
    }

    #[test]
    fn components_that_work_without_a_restart_go_straight_on() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Ready)),
            ],
            &[Ended::Done, Ended::Done],
        );
        let setup = drive(
            Setup {
                phase: Phase::Waiting(Wait::Consent(Step::WindowsComponents)),
                progress: Progress::default(),
            },
            Event::Pressed,
            &mut port,
        );
        assert_eq!(setup.phase, Phase::Ready);
        assert_eq!(port.ran, [Step::WindowsComponents, Step::Distribution]);
    }

    #[test]
    fn progress_survives_its_record() {
        let progress = Progress {
            attempts: BTreeMap::from([
                (Step::WindowsComponents, Attempt::Done { boot: FIRST_BOOT }),
                (
                    Step::Packages,
                    Attempt::Failed {
                        detail: "E: Unable to locate package".into(),
                    },
                ),
                (Step::Distribution, Attempt::Started),
            ]),
            restart: Some(Restart {
                boot: FIRST_BOOT,
                reopens: true,
            }),
        };
        let text = serde_json::to_string(&progress).expect("serializable");
        assert_eq!(serde_json::from_str::<Progress>(&text).ok(), Some(progress));
    }

    #[test]
    fn the_elevated_start_names_exactly_one_known_step() {
        let arguments =
            |list: &[&str]| list.iter().map(|item| item.to_string()).collect::<Vec<_>>();
        for (list, expected) in [
            (&["app"][..], Launch::Shell),
            (&["app", "--other"][..], Launch::Shell),
            (
                &["app", ELEVATED_FLAG, "components"][..],
                Launch::Elevated(Step::WindowsComponents),
            ),
            (
                &["app", ELEVATED_FLAG, "update"][..],
                Launch::Elevated(Step::WindowsUpdate),
            ),
            (&["app", ELEVATED_FLAG][..], Launch::Refused),
            (&["app", ELEVATED_FLAG, "restart"][..], Launch::Refused),
            (&["app", ELEVATED_FLAG, "packages"][..], Launch::Refused),
            (
                &["app", ELEVATED_FLAG, "components", "update"][..],
                Launch::Refused,
            ),
        ] {
            assert_eq!(launch_of(&arguments(list)), expected, "{list:?}");
        }
    }

    #[test]
    fn the_elevated_exit_code_maps_to_what_is_known() {
        assert_eq!(ended_from_elevated_exit(0), Ended::Done);
        assert!(matches!(ended_from_elevated_exit(1), Ended::Failed(_)));
        assert_eq!(ended_from_elevated_exit(2), Ended::Unknown);
        assert!(matches!(ended_from_elevated_exit(3), Ended::Failed(_)));
        assert_eq!(ended_from_elevated_exit(u32::MAX), Ended::Unknown);
        assert_eq!(ended_from_elevated_exit(0xC000_0005), Ended::Unknown);
    }

    #[test]
    fn a_boot_is_the_same_within_clock_noise_and_different_after_a_restart() {
        assert!(FIRST_BOOT.is_same(Boot(FIRST_BOOT.0 + 119)));
        assert!(Boot(FIRST_BOOT.0 + 119).is_same(FIRST_BOOT));
        assert!(!FIRST_BOOT.is_same(SECOND_BOOT));
    }
}
