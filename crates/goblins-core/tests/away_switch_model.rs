use goblins_core::away::{
    Event, Moment, OwnerSurface, Requester, Switch, Switcher, Transition, recovery, transition,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const DEPTH: usize = 7;
const OWNER_WORDS: &str = "I'm stepping away,   turn Away on";
const QUOTED_OWNER_WORDS: &str = "I'm stepping away, turn Away on";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Answerer {
    Owner,
    Ceo,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Item {
    routed_to: Option<String>,
    answered_by: Option<Answerer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Durable {
    stored: String,
    started: Vec<String>,
    reports: BTreeSet<String>,
    items: Vec<Item>,
    held: BTreeMap<String, BTreeSet<usize>>,
    decisions: Vec<(String, Option<usize>)>,
    landings: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct World {
    durable: Durable,
    is_saving_report: bool,
}

#[derive(Clone, Debug)]
enum Action {
    Switch(Event),
    Continue,
    Stop,
    Tick,
    Corrupt,
    ItemArrives,
    CeoDecides,
    OwnerAnswers,
    Land,
}

impl Action {
    fn is_by_ceo_or_goblin_without_owner_words(&self) -> bool {
        match self {
            Action::Switch(Event::TurnOn(requester) | Event::TurnOff(requester)) => match requester
            {
                Requester::Goblin => true,
                Requester::Ceo { owner_words } => owner_words
                    .as_deref()
                    .is_none_or(|words| words.trim().is_empty()),
                Requester::Owner { .. } => false,
            },
            Action::CeoDecides | Action::ItemArrives => true,
            _ => false,
        }
    }

    fn is_owners_off(&self) -> bool {
        matches!(
            self,
            Action::Switch(Event::TurnOff(Requester::Owner { .. }))
        )
    }
}

fn actions() -> Vec<Action> {
    let ceo = |words: Option<&str>| Requester::Ceo {
        owner_words: words.map(str::to_owned),
    };
    vec![
        Action::Switch(Event::TurnOn(Requester::Owner {
            from: OwnerSurface::App,
        })),
        Action::Switch(Event::TurnOff(Requester::Owner {
            from: OwnerSurface::Terminal,
        })),
        Action::Switch(Event::TurnOn(ceo(Some(OWNER_WORDS)))),
        Action::Switch(Event::TurnOff(ceo(Some(OWNER_WORDS)))),
        Action::Switch(Event::TurnOn(ceo(None))),
        Action::Switch(Event::TurnOff(ceo(None))),
        Action::Switch(Event::TurnOn(ceo(Some("   ")))),
        Action::Switch(Event::TurnOn(Requester::Goblin)),
        Action::Switch(Event::TurnOff(Requester::Goblin)),
        Action::Continue,
        Action::Stop,
        Action::Tick,
        Action::Corrupt,
        Action::ItemArrives,
        Action::CeoDecides,
        Action::OwnerAnswers,
        Action::Land,
    ]
}

fn encode(switch: &Switch) -> String {
    switch.encode().unwrap()
}

impl World {
    fn initial() -> Self {
        Self {
            durable: Durable {
                stored: encode(&Switch::Off),
                started: Vec::new(),
                reports: BTreeSet::new(),
                items: Vec::new(),
                held: BTreeMap::new(),
                decisions: Vec::new(),
                landings: 0,
            },
            is_saving_report: false,
        }
    }

    fn switch(&self) -> Switch {
        Switch::decode(&self.durable.stored)
    }

    fn is_owner_card(&self, index: usize) -> bool {
        let item = &self.durable.items[index];
        let away = self
            .switch()
            .away_stretch()
            .map(|stretch| stretch.id.clone());
        item.answered_by.is_none() && (item.routed_to.is_none() || item.routed_to != away)
    }

    fn apply(&mut self, event: Event) {
        let switch = self.switch();
        let is_turning_off = matches!(event, Event::TurnOff(_));
        let moment = Moment {
            now_ms: self.durable.started.len() as i64,
            new_stretch_id: format!("stretch-{}", self.durable.started.len()),
        };
        match transition(&switch, event, moment) {
            Err(_) => {}
            Ok(Transition::Unchanged) => {
                if is_turning_off && matches!(switch, Switch::TurningOff { .. }) {
                    self.is_saving_report = true;
                }
            }
            Ok(Transition::TurnOn { stretch }) => {
                let waiting = (0..self.durable.items.len())
                    .filter(|index| self.is_owner_card(*index))
                    .collect();
                self.durable.started.push(stretch.id.clone());
                self.durable.held.insert(stretch.id.clone(), waiting);
                self.is_saving_report = false;
                self.durable.stored = encode(&Switch::On { stretch });
            }
            Ok(Transition::BeginTurningOff { stretch, ending }) => {
                self.is_saving_report = true;
                self.durable.stored = encode(&Switch::TurningOff { stretch, ending });
            }
            Ok(Transition::SaveReportThenWriteOff { stretch, .. }) => {
                self.durable.reports.insert(stretch.id);
                self.durable.stored = encode(&Switch::Off);
                self.is_saving_report = false;
            }
            Ok(Transition::ResetToOff { .. }) => {
                if let Some(open) = self
                    .durable
                    .started
                    .iter()
                    .rev()
                    .find(|id| !self.durable.reports.contains(*id))
                {
                    self.durable.reports.insert(open.clone());
                }
                self.durable.stored = encode(&Switch::Off);
                self.is_saving_report = false;
            }
        }
    }

    fn act(&self, action: &Action) -> Self {
        let mut world = self.clone();
        match action {
            Action::Switch(event) => world.apply(event.clone()),
            Action::Continue => {
                if world.is_saving_report {
                    world.is_saving_report = false;
                    world.apply(Event::SaveReport);
                }
            }
            Action::Stop => world.is_saving_report = false,
            Action::Tick => {
                if let Some(event) = recovery(&world.switch()) {
                    world.apply(event);
                }
            }
            Action::Corrupt => world.durable.stored = "{\"state\":\"on\",\"stretch\":".into(),
            Action::ItemArrives => {
                let routed_to = world.switch().away_stretch().map(|s| s.id.clone());
                world.durable.items.push(Item {
                    routed_to,
                    answered_by: None,
                });
            }
            Action::CeoDecides => {
                if let Ok(stretch) = world.switch().ceo_may_decide() {
                    let id = stretch.id.clone();
                    let routed = world.durable.items.iter().position(|item| {
                        item.routed_to.as_deref() == Some(id.as_str()) && item.answered_by.is_none()
                    });
                    if let Some(index) = routed {
                        world.durable.items[index].answered_by = Some(Answerer::Ceo);
                    }
                    world.durable.decisions.push((id, routed));
                }
            }
            Action::OwnerAnswers => {
                if world.switch().require_readable().is_ok()
                    && let Some(index) =
                        (0..world.durable.items.len()).find(|index| world.is_owner_card(*index))
                {
                    world.durable.items[index].answered_by = Some(Answerer::Owner);
                }
            }
            Action::Land => {
                if world.switch().require_readable().is_ok() {
                    world.durable.landings += 1;
                }
            }
        }
        world
    }
}

#[derive(Default)]
struct Seen {
    states: usize,
    edges: usize,
    stopped_between_writes: usize,
    reports_saved_by_recovery: usize,
    resets: usize,
    ceo_switches_at_owners_words: usize,
    routed_items: usize,
    held_items_through_a_stretch: usize,
}

fn is_on(switch: &Switch) -> bool {
    matches!(switch, Switch::On { .. })
}

fn check(before: &World, action: &Action, after: &World, seen: &mut Seen) {
    let (was, now) = (before.switch(), after.switch());
    let trace = || format!("{action:?}\nbefore: {before:#?}\nafter: {after:#?}");

    if now == Switch::Off {
        assert_eq!(after.durable.stored, encode(&Switch::Off), "{}", trace());
    }
    if matches!(action, Action::Corrupt) {
        assert!(matches!(now, Switch::Unreadable { .. }), "{}", trace());
    }
    if matches!(was, Switch::Unreadable { .. }) {
        assert_eq!(
            after.durable.decisions,
            before.durable.decisions,
            "{}",
            trace()
        );
        assert_eq!(
            after.durable.items[..before.durable.items.len()],
            before.durable.items,
            "{}",
            trace()
        );
        assert_eq!(
            after.durable.landings,
            before.durable.landings,
            "{}",
            trace()
        );
        if !matches!(now, Switch::Unreadable { .. }) {
            assert!(action.is_owners_off(), "{}", trace());
            seen.resets += 1;
        }
    }
    if now == Switch::Off {
        for stretch in &after.durable.started {
            assert!(after.durable.reports.contains(stretch), "{}", trace());
        }
    }
    assert!(after.durable.reports.is_superset(&before.durable.reports));
    if action.is_by_ceo_or_goblin_without_owner_words() {
        assert_eq!(after.durable.stored, before.durable.stored, "{}", trace());
    }
    if is_on(&was) != is_on(&now) && !matches!(action, Action::Corrupt) {
        let switcher = match &now {
            Switch::On { stretch } => Some(&stretch.turned_on_by),
            Switch::TurningOff { ending, .. } => Some(&ending.turned_off_by),
            _ => None,
        };
        match action {
            Action::Switch(
                Event::TurnOn(Requester::Ceo { .. }) | Event::TurnOff(Requester::Ceo { .. }),
            ) => {
                assert_eq!(
                    switcher,
                    Some(&Switcher::CeoAtOwnersWords {
                        owner_words: QUOTED_OWNER_WORDS.into()
                    }),
                    "{}",
                    trace()
                );
                seen.ceo_switches_at_owners_words += 1;
            }
            Action::Switch(
                Event::TurnOn(Requester::Owner { .. }) | Event::TurnOff(Requester::Owner { .. }),
            ) => {
                assert!(
                    matches!(switcher, Some(Switcher::Owner { .. })),
                    "{}",
                    trace()
                );
            }
            _ => panic!(
                "only the owner or the CEO at his words switches Away: {}",
                trace()
            ),
        }
    }
    for stretch in after.durable.reports.difference(&before.durable.reports) {
        for index in &after.durable.held[stretch] {
            assert_ne!(
                after.durable.items[*index].answered_by,
                Some(Answerer::Ceo),
                "{}",
                trace()
            );
            seen.held_items_through_a_stretch += 1;
        }
        if matches!(action, Action::Tick) {
            seen.reports_saved_by_recovery += 1;
        }
    }
    if matches!(action, Action::ItemArrives) {
        let item = after.durable.items.last().unwrap();
        assert_eq!(
            item.routed_to.as_ref(),
            now.away_stretch().map(|stretch| &stretch.id),
            "{}",
            trace()
        );
        seen.routed_items += usize::from(item.routed_to.is_some());
    }
    let decided: Vec<_> = after
        .durable
        .decisions
        .iter()
        .filter_map(|(_, item)| *item)
        .collect();
    assert_eq!(
        decided.len(),
        decided.iter().collect::<BTreeSet<_>>().len(),
        "{}",
        trace()
    );
    if matches!(action, Action::Stop)
        && before.is_saving_report
        && matches!(now, Switch::TurningOff { .. })
    {
        seen.stopped_between_writes += 1;
    }
    seen.edges += 1;
}

#[test]
fn every_event_sequence_keeps_the_away_contract() {
    let mut seen = Seen::default();
    let mut visited = HashSet::from([World::initial()]);
    let mut frontier = vec![World::initial()];

    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for world in &frontier {
            for action in actions() {
                let after = world.act(&action);
                check(world, &action, &after, &mut seen);
                if visited.insert(after.clone()) {
                    next.push(after);
                }
            }
        }
        frontier = next;
    }
    seen.states = visited.len();

    assert!(seen.states > 1_000, "explored {} states", seen.states);
    assert!(seen.edges > 10_000, "checked {} events", seen.edges);
    assert!(seen.stopped_between_writes > 0);
    assert!(seen.reports_saved_by_recovery > 0);
    assert!(seen.resets > 0);
    assert!(seen.ceo_switches_at_owners_words > 0);
    assert!(seen.routed_items > 0);
    assert!(seen.held_items_through_a_stretch > 0);
}

#[test]
fn a_switch_that_cannot_be_read_never_reads_as_off() {
    for stored in [
        "",
        "{}",
        "not json",
        "{\"state\":\"off\",\"extra\":1}",
        "{\"state\":\"sideways\"}",
        "{\"state\":\"on\",\"stretch\":{\"id\":\" \",\"since_ms\":1,\"turned_on_by\":{\"by\":\"owner\",\"from\":\"app\"}}}",
        "{\"state\":\"on\",\"stretch\":{\"id\":\"s\",\"since_ms\":1,\"turned_on_by\":{\"by\":\"ceo_at_owners_words\",\"owner_words\":\"\"}}}",
    ] {
        let switch = Switch::decode(stored);

        assert!(
            matches!(switch, Switch::Unreadable { .. }),
            "{stored}: {switch:?}"
        );
        assert!(switch.require_readable().is_err());
        assert!(switch.ceo_may_decide().is_err());
        assert!(switch.away_stretch().is_none());
    }
}
