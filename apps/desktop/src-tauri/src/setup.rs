use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const ELEVATED_FLAG: &str = "--prepare-windows";
pub const ELEVATED_DONE_EXIT: i32 = 0;
pub const ELEVATED_FAILED_EXIT: i32 = 1;
pub const ELEVATED_UNKNOWN_EXIT: i32 = 2;
pub const ELEVATED_REFUSED_EXIT: i32 = 3;
pub const ELEVATED_BUSY_EXIT: i32 = 4;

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

    pub fn elevated_argument(self) -> Option<&'static str> {
        match self {
            Self::WindowsComponents => Some("components"),
            Self::WindowsUpdate => Some("update"),
            _ => None,
        }
    }
}

pub type Names = BTreeMap<Step, BTreeSet<String>>;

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
    Busy,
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
        Ok(ELEVATED_BUSY_EXIT) => Ended::Busy,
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
    Busy,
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
    #[serde(skip)]
    pub approved: Names,
}

impl Progress {
    fn approves(&self, step: Step, names: &Names) -> bool {
        let wanted = names.get(&step).cloned().unwrap_or_default();
        self.approved
            .get(&step)
            .is_some_and(|approved| wanted.is_subset(approved))
    }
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

impl Subsystem {
    pub fn planned(self) -> &'static [Step] {
        match self {
            Self::Missing => &[
                Step::WindowsComponents,
                Step::Distribution,
                Step::LinuxUser,
                Step::Packages,
            ],
            Self::Outdated => &[
                Step::WindowsUpdate,
                Step::Distribution,
                Step::LinuxUser,
                Step::Packages,
            ],
            Self::NoDistribution => &[Step::Distribution, Step::LinuxUser, Step::Packages],
            Self::Ubuntu(Linux::NoUser) => &[Step::LinuxUser, Step::Packages],
            Self::Ubuntu(Linux::Lacking) => &[Step::Packages],
            Self::Unreadable
            | Self::VersionOne
            | Self::Ubuntu(Linux::Unreachable | Linux::Ready) => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Machine {
    pub boot: Boot,
    pub subsystem: Subsystem,
    pub names: Names,
}

impl Machine {
    fn plan(&self) -> Names {
        self.subsystem
            .planned()
            .iter()
            .map(|step| (*step, self.names.get(step).cloned().unwrap_or_default()))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blocked {
    Unreadable,
    VersionOne,
    Unreachable,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Wait {
    Plan(Names),
    Declined(Step),
    Failed { step: Step, detail: String },
    Stalled(Step),
    Unknown(Step),
    Busy(Step),
    Restart { reopens: bool },
    Blocked(Blocked),
}

impl Wait {
    pub fn consents_to(&self) -> Option<Step> {
        match self {
            Self::Plan(plan) => plan.keys().next().copied(),
            Self::Declined(step)
            | Self::Failed { step, .. }
            | Self::Stalled(step)
            | Self::Unknown(step) => Some(*step),
            Self::Restart { .. } => Some(Step::Restart),
            Self::Busy(_) | Self::Blocked(_) => None,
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
            if matches!(attempt, Attempt::Started | Attempt::Busy) {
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
        Subsystem::Unreadable => Need::Blocked(Blocked::Unreadable),
        Subsystem::VersionOne => Need::Blocked(Blocked::VersionOne),
        Subsystem::Ubuntu(Linux::Unreachable) => Need::Blocked(Blocked::Unreachable),
        other => other
            .planned()
            .first()
            .map_or(Need::Nothing, |step| Need::Step(*step)),
    }
}

pub fn transition(setup: &Setup, event: Event) -> (Setup, Vec<Action>) {
    let mut next = setup.clone();
    let actions = match (&setup.phase, event) {
        (Phase::Idle | Phase::Ready | Phase::Waiting(_), Event::Start)
        | (Phase::Idle | Phase::Ready, Event::Pressed) => observe(&mut next, None),
        (Phase::Waiting(Wait::Plan(plan)), Event::Pressed) => approve(&mut next, plan),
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

fn approve(next: &mut Setup, plan: &Names) -> Vec<Action> {
    for (step, names) in plan {
        next.progress
            .approved
            .entry(*step)
            .or_default()
            .extend(names.iter().cloned());
    }
    let mut actions = vec![Action::Record(next.progress.clone())];
    actions.extend(observe(next, plan.keys().next().copied()));
    actions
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
    let is_approved = next.progress.approves(step, &machine.names);
    match next.progress.attempts.get(&step).cloned() {
        None if is_approved => run(next, step, machine.boot),
        Some(_) if is_approved && consent == Some(step) => run(next, step, machine.boot),
        None => wait(next, Wait::Plan(machine.plan())),
        Some(_) if consent == Some(step) => wait(next, Wait::Plan(machine.plan())),
        Some(Attempt::Started | Attempt::Unknown) => wait(next, Wait::Unknown(step)),
        Some(Attempt::Busy) => wait(next, Wait::Busy(step)),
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
        Ended::Busy => Attempt::Busy,
    };
    let shown = match attempt {
        Attempt::Declined => Some(Wait::Declined(step)),
        Attempt::Busy => Some(Wait::Busy(step)),
        _ => None,
    };
    if matches!(attempt, Attempt::Failed { .. } | Attempt::Declined) {
        next.progress.approved.remove(&step);
    }
    next.progress.attempts.insert(step, attempt);
    let mut actions = vec![Action::Record(next.progress.clone())];
    match shown {
        Some(shown) => actions.extend(wait(next, shown)),
        None => actions.extend(observe(next, None)),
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
    use std::{
        collections::{HashMap, HashSet, VecDeque},
        sync::OnceLock,
    };

    const FIRST_BOOT: Boot = Boot(1_000);
    const SECOND_BOOT: Boot = Boot(90_000);
    const EXPLORATION_DEPTH: usize = 10;
    const EXPLORATION_LIMIT: usize = 600_000;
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

    fn named(packages: &[&str]) -> Names {
        let set = |items: &[&str]| items.iter().map(|item| item.to_string()).collect();
        BTreeMap::from([
            (Step::WindowsComponents, set(&["Virtual Machine Platform"])),
            (Step::WindowsUpdate, set(&["Windows Subsystem for Linux"])),
            (Step::Distribution, set(&["Ubuntu-24.04"])),
            (Step::LinuxUser, set(&["Ubuntu-24.04/ada"])),
            (Step::Packages, set(packages)),
        ])
    }

    fn usual() -> Names {
        named(&["git"])
    }

    fn approving(steps: &[Step]) -> Names {
        usual()
            .into_iter()
            .filter(|(step, _)| steps.contains(step))
            .collect()
    }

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
        let mut machines = Vec::new();
        for boot in [FIRST_BOOT, SECOND_BOOT] {
            for subsystem in SUBSYSTEMS {
                machines.push(Machine {
                    boot,
                    subsystem,
                    names: usual(),
                });
            }
            machines.push(Machine {
                boot,
                subsystem: Subsystem::Ubuntu(Linux::Lacking),
                names: named(&["git", "npm"]),
            });
        }
        machines
    }

    fn endings(step: Step) -> Vec<Ended> {
        let mut endings = vec![Ended::Done, Ended::Failed(DETAIL.into()), Ended::Unknown];
        if step.is_elevated() {
            endings.extend([Ended::Declined, Ended::Busy]);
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
                names: usual(),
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
                Attempt::Busy,
            ] {
                for approved in [Names::new(), approving(&[step])] {
                    progresses.push(Progress {
                        attempts: BTreeMap::from([(step, attempt.clone())]),
                        restart: None,
                        approved,
                    });
                }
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
                approved: approving(&[
                    Step::WindowsComponents,
                    Step::Distribution,
                    Step::LinuxUser,
                    Step::Packages,
                ]),
            });
        }
        progresses.into_iter().map(Setup::resume).collect()
    }

    fn widened(before: &Names, plan: &Names) -> Names {
        let mut after = before.clone();
        for (step, names) in plan {
            after
                .entry(*step)
                .or_default()
                .extend(names.iter().cloned());
        }
        after
    }

    fn check_edge(before: &Setup, event: &Event, after: &Setup, actions: &[Action]) -> Awaiting {
        let next = awaiting(actions);
        for (index, action) in actions.iter().enumerate() {
            let Action::Run(step) = action else { continue };
            let Event::Observed(machine) = event else {
                panic!("{step:?} ran without a fresh observation, after {event:?}");
            };
            assert!(
                actions[..index].iter().any(|earlier| matches!(
                    earlier,
                    Action::Record(progress) if progress.attempts.get(step) == Some(&Attempt::Started)
                )),
                "{step:?} ran before it was recorded as started: {actions:?}"
            );
            if *step == Step::Restart {
                assert_eq!(
                    before.phase,
                    Phase::Observing {
                        consent: Some(Step::Restart)
                    },
                    "Windows restarted without its own press"
                );
            } else {
                assert!(
                    before.progress.approves(*step, &machine.names),
                    "{step:?} changed the machine beyond what a press approved, from {before:?}"
                );
            }
            if before.progress.attempts.contains_key(step) {
                assert_eq!(
                    before.phase,
                    Phase::Observing {
                        consent: Some(*step)
                    },
                    "{step:?} ran again without the owner's press, from {before:?}"
                );
            }
            assert_ne!(
                before.progress.attempts.get(step),
                Some(&Attempt::Busy),
                "{step:?} ran a second time while another start was still running it"
            );
        }
        if let Event::Finished(step, Ended::Failed(_) | Ended::Declined) = event {
            assert!(
                !after.progress.approved.contains_key(step),
                "{step:?} kept its approval after it failed or was declined"
            );
        }
        let has_grown = after.progress.approved.iter().any(|(step, names)| {
            !before
                .progress
                .approved
                .get(step)
                .is_some_and(|approved| names.is_subset(approved))
        });
        if has_grown {
            let Phase::Waiting(Wait::Plan(plan)) = &before.phase else {
                panic!("approval changed outside a press on the plan: {event:?}");
            };
            assert_eq!(*event, Event::Pressed, "approval without a press");
            assert_eq!(
                after.progress.approved,
                widened(&before.progress.approved, plan),
                "the press approved more than the plan the window listed"
            );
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

    struct Frontier {
        index: HashMap<Node, usize>,
        queue: VecDeque<(usize, usize)>,
    }

    impl Frontier {
        fn add(&mut self, node: Node, depth: usize, explored: &mut Explored) -> usize {
            if let Some(known) = self.index.get(&node) {
                return *known;
            }
            let id = explored.nodes.len();
            assert!(
                id < EXPLORATION_LIMIT,
                "the explored state space passed {EXPLORATION_LIMIT}"
            );
            self.index.insert(node.clone(), id);
            explored.nodes.push(node);
            explored.automatic.push(Vec::new());
            self.queue.push_back((id, depth));
            id
        }
    }

    fn explore() -> Explored {
        let mut explored = Explored {
            nodes: Vec::new(),
            automatic: Vec::new(),
        };
        let mut frontier = Frontier {
            index: HashMap::new(),
            queue: VecDeque::new(),
        };
        for setup in initial_setups() {
            frontier.add((setup, Awaiting::Nothing), 0, &mut explored);
        }
        while let Some((id, depth)) = frontier.queue.pop_front() {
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
                let child = frontier.add((after, next), depth + 1, &mut explored);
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

    fn explored() -> &'static Explored {
        static EXPLORED: OnceLock<Explored> = OnceLock::new();
        EXPLORED.get_or_init(explore)
    }

    pub fn reachable_waits() -> HashSet<Wait> {
        waits_in(&explored().nodes)
    }

    #[test]
    fn every_event_sequence_keeps_the_invariants_and_settles_where_the_owner_can_act() {
        let explored = explored();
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
            assert!(waits.contains(&Wait::Declined(step)));
            assert!(waits.contains(&Wait::Busy(step)));
        }
        assert!(waits.contains(&Wait::Plan(approving(Subsystem::Missing.planned()))));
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
        Machine {
            boot,
            subsystem,
            names: usual(),
        }
    }

    fn scripted(observations: &[Machine], endings: &[Ended]) -> Scripted {
        Scripted {
            observations: observations.iter().cloned().collect(),
            endings: endings.iter().cloned().collect(),
            ..Scripted::default()
        }
    }

    fn waiting(wait: Wait) -> Phase {
        Phase::Waiting(wait)
    }

    #[test]
    fn a_first_launch_lists_everything_and_changes_nothing_before_the_press() {
        for subsystem in [
            Subsystem::Missing,
            Subsystem::Outdated,
            Subsystem::NoDistribution,
            Subsystem::Ubuntu(Linux::NoUser),
            Subsystem::Ubuntu(Linux::Lacking),
        ] {
            let mut port = scripted(&[at(FIRST_BOOT, subsystem)], &[]);
            let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
            assert_eq!(
                setup.phase,
                waiting(Wait::Plan(approving(subsystem.planned()))),
                "{subsystem:?}"
            );
            assert!(
                port.ran.is_empty(),
                "{subsystem:?} changed before the press"
            );
            assert!(port.recorded.is_empty());
        }
    }

    fn reloaded(progress: &Progress) -> Progress {
        serde_json::from_str(&serde_json::to_string(progress).expect("serializable"))
            .expect("readable")
    }

    #[test]
    fn a_machine_without_wsl_is_prepared_across_one_restart_and_asked_again_after_it() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
            ],
            &[Ended::Done],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, waiting(Wait::Restart { reopens: true }));
        assert_eq!(port.ran, [Step::WindowsComponents]);
        let saved = reloaded(port.recorded.last().expect("progress recorded"));
        assert_eq!(
            saved.restart,
            Some(Restart {
                boot: FIRST_BOOT,
                reopens: true
            })
        );
        assert!(saved.approved.is_empty(), "the press is never saved");

        let mut after_restart = scripted(
            &[
                at(SECOND_BOOT, Subsystem::NoDistribution),
                at(SECOND_BOOT, Subsystem::NoDistribution),
                at(SECOND_BOOT, Subsystem::Ubuntu(Linux::NoUser)),
                at(SECOND_BOOT, Subsystem::Ubuntu(Linux::Lacking)),
                at(SECOND_BOOT, Subsystem::Ubuntu(Linux::Ready)),
            ],
            &[Ended::Done, Ended::Done, Ended::Done],
        );
        let setup = drive(Setup::resume(saved), Event::Start, &mut after_restart);
        assert_eq!(
            setup.phase,
            waiting(Wait::Plan(approving(Subsystem::NoDistribution.planned())))
        );
        assert!(after_restart.ran.is_empty());
        let setup = drive(setup, Event::Pressed, &mut after_restart);
        assert_eq!(setup.phase, Phase::Ready);
        assert_eq!(
            after_restart.ran,
            [Step::Distribution, Step::LinuxUser, Step::Packages]
        );
        assert_eq!(after_restart.forgotten, 1);
        assert_eq!(setup.progress, Progress::default());
    }

    #[test]
    fn something_the_press_did_not_list_waits_for_another_press() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::NoDistribution),
                Machine {
                    boot: FIRST_BOOT,
                    subsystem: Subsystem::Ubuntu(Linux::Lacking),
                    names: named(&["git", "npm"]),
                },
            ],
            &[Ended::Done],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(port.ran, [Step::Distribution]);
        assert_eq!(
            setup.phase,
            waiting(Wait::Plan(BTreeMap::from([(
                Step::Packages,
                BTreeSet::from(["git".to_string(), "npm".to_string()])
            )])))
        );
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
            approved: approving(&[Step::WindowsComponents]),
        };
        let mut port = scripted(&[at(Boot(FIRST_BOOT.0 + 60), Subsystem::Missing)], &[]);
        let setup = drive(Setup::resume(saved), Event::Start, &mut port);
        assert_eq!(setup.phase, waiting(Wait::Restart { reopens: true }));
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
            approved: approving(&[Step::WindowsComponents]),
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
        assert_eq!(setup.phase, waiting(Wait::Restart { reopens: false }));

        let mut later = scripted(&[at(SECOND_BOOT, Subsystem::Missing)], &[]);
        let setup = drive(Setup::resume(setup.progress), Event::Start, &mut later);
        assert_eq!(setup.phase, waiting(Wait::Stalled(Step::WindowsComponents)));
        assert!(later.ran.is_empty());
    }

    #[test]
    fn a_declined_prompt_clears_its_approval_and_shows_the_list_again() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Outdated),
                at(FIRST_BOOT, Subsystem::Outdated),
                at(FIRST_BOOT, Subsystem::Outdated),
                at(FIRST_BOOT, Subsystem::Outdated),
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Ready)),
            ],
            &[Ended::Declined, Ended::Done, Ended::Done],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, waiting(Wait::Declined(Step::WindowsUpdate)));
        assert!(!setup.progress.approved.contains_key(&Step::WindowsUpdate));
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(
            setup.phase,
            waiting(Wait::Plan(approving(Subsystem::Outdated.planned())))
        );
        assert_eq!(port.ran, [Step::WindowsUpdate]);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, Phase::Ready);
        assert_eq!(
            port.ran,
            [Step::WindowsUpdate, Step::WindowsUpdate, Step::Distribution]
        );
    }

    #[test]
    fn a_second_elevated_start_reports_it_is_still_running_and_check_again_only_looks() {
        let presses = 6;
        let observations: Vec<Machine> = (0..presses + 2)
            .map(|_| at(FIRST_BOOT, Subsystem::Missing))
            .collect();
        let mut port = scripted(&observations, &[Ended::Busy]);
        let mut setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        setup = drive(setup, Event::Pressed, &mut port);
        for _ in 0..presses {
            assert_eq!(setup.phase, waiting(Wait::Busy(Step::WindowsComponents)));
            setup = drive(setup, Event::Pressed, &mut port);
        }
        assert_eq!(setup.phase, waiting(Wait::Busy(Step::WindowsComponents)));
        assert_eq!(port.ran, [Step::WindowsComponents]);
    }

    #[test]
    fn a_forged_record_full_of_approvals_is_not_an_approval() {
        let forged = r#"{"attempts":{},"restart":null,"approved":{"windows-components":["Windows Subsystem for Linux","Virtual Machine Platform"],"distribution":["Ubuntu-24.04"],"linux-user":["Ubuntu-24.04/ada"],"packages":["git"]}}"#;
        let progress: Progress = serde_json::from_str(forged).expect("a readable record");
        assert!(progress.approved.is_empty());
        let mut port = scripted(&[at(FIRST_BOOT, Subsystem::Missing)], &[]);
        let setup = drive(Setup::resume(progress), Event::Start, &mut port);
        assert_eq!(
            setup.phase,
            waiting(Wait::Plan(approving(Subsystem::Missing.planned())))
        );
        assert!(port.ran.is_empty());
    }

    #[test]
    fn a_step_interrupted_by_a_crash_is_observed_and_never_repeated_by_itself() {
        let interrupted = Progress {
            attempts: BTreeMap::from([(Step::Distribution, Attempt::Started)]),
            restart: None,
            approved: approving(&[Step::Distribution]),
        };
        let mut still_missing = scripted(&[at(FIRST_BOOT, Subsystem::NoDistribution)], &[]);
        let setup = drive(
            Setup::resume(interrupted.clone()),
            Event::Start,
            &mut still_missing,
        );
        assert_eq!(setup.phase, waiting(Wait::Unknown(Step::Distribution)));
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
                at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Lacking)),
            ],
            &[Ended::Unknown],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, waiting(Wait::Unknown(Step::Packages)));
        assert_eq!(port.ran, [Step::Packages]);
    }

    #[test]
    fn a_step_whose_start_cannot_be_recorded_is_not_run() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::NoDistribution),
            ],
            &[],
        );
        port.is_record_refused = true;
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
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
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, waiting(Wait::Restart { reopens: false }));
    }

    #[test]
    fn components_that_work_without_a_restart_go_straight_on() {
        let mut port = scripted(
            &[
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::Missing),
                at(FIRST_BOOT, Subsystem::NoDistribution),
                at(FIRST_BOOT, Subsystem::Ubuntu(Linux::Ready)),
            ],
            &[Ended::Done, Ended::Done],
        );
        let setup = drive(Setup::resume(Progress::default()), Event::Start, &mut port);
        let setup = drive(setup, Event::Pressed, &mut port);
        assert_eq!(setup.phase, Phase::Ready);
        assert_eq!(port.ran, [Step::WindowsComponents, Step::Distribution]);
    }

    #[test]
    fn progress_survives_its_record_without_the_press() {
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
            approved: approving(&[Step::WindowsComponents, Step::Packages]),
        };
        let text = serde_json::to_string(&progress).expect("serializable");
        assert!(!text.contains("approved"));
        assert_eq!(
            serde_json::from_str::<Progress>(&text).ok(),
            Some(Progress {
                approved: Names::new(),
                ..progress
            })
        );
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
        assert_eq!(ended_from_elevated_exit(4), Ended::Busy);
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
