use goblins_core::{
    away::{
        Away, DecisionRequest, Event, HoldRequest, Moment, OwnersReason, Raised, Requester,
        Subject, Switch, Switcher, Transition, recovery, transition,
    },
    ceo_wake::{CEO_STARTUP_TURN_ID, CeoWake, WAKE_ID_PREFIX},
    portfolio::Portfolio,
    portfolio_queue::{NodeSpec, PlanSpec, PortfolioQueue, ProposalDecision, ProposalStatus},
    projects::ProjectService,
    questions::{Answer, QuestionInbox},
    state::{Clock, StateStore},
};
use rusqlite::{Connection, Params, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};
use tempfile::TempDir;

const TRANSITION_DEPTH: usize = 8;
const STORE_DEPTH: usize = 3;
const DATABASE: &str = "state.sqlite3";

struct Ticking(Arc<AtomicI64>);

impl Clock for Ticking {
    fn now_ms(&self) -> i64 {
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    OwnerOn,
    OwnerOff,
    OwnerSaysYes,
    OwnerAsksForAway,
    CeoAtANewOwnerMessage,
    CeoQuotesTheNewestOwnerMessage,
    CeoQuotesAnOlderOwnerMessage,
    CeoWithoutAnOwnersMessage,
    ProposalArrives,
    CeoDecides,
    CeoHolds,
    OwnerActs,
    Corrupt,
    StopWhileTurningOff,
    Tick,
    WholeStretchWithAHold,
}

const ACTIONS: [Action; 16] = [
    Action::OwnerOn,
    Action::OwnerOff,
    Action::OwnerSaysYes,
    Action::OwnerAsksForAway,
    Action::CeoAtANewOwnerMessage,
    Action::CeoQuotesTheNewestOwnerMessage,
    Action::CeoQuotesAnOlderOwnerMessage,
    Action::CeoWithoutAnOwnersMessage,
    Action::ProposalArrives,
    Action::CeoDecides,
    Action::CeoHolds,
    Action::OwnerActs,
    Action::Corrupt,
    Action::StopWhileTurningOff,
    Action::Tick,
    Action::WholeStretchWithAHold,
];

#[derive(Clone, Debug)]
struct Said {
    words: String,
    is_naming_the_mode: bool,
    is_spent: bool,
    is_stale: bool,
}

fn may_ceo_switch(said: &[Said], quoted: &str, before: &Switch) -> bool {
    let Some(newest) = said.last() else {
        return false;
    };
    match before {
        Switch::Off => {
            newest.words == quoted
                && newest.is_naming_the_mode
                && !newest.is_spent
                && !newest.is_stale
        }
        Switch::On { .. } => newest.words == quoted && !newest.is_spent && !newest.is_stale,
        Switch::TurningOff { .. } | Switch::Unreadable { .. } => false,
    }
}

#[derive(Debug, PartialEq)]
struct Observation {
    stored: String,
    switch: Switch,
    switches: i64,
    started: Vec<String>,
    reports: BTreeSet<String>,
    records: i64,
    resolutions: i64,
    answers: i64,
    listed_proposals: BTreeSet<String>,
    silenced_proposals: BTreeSet<String>,
    listed_cards: BTreeSet<String>,
    silenced_cards: BTreeSet<String>,
}

fn sql(path: &Path) -> Connection {
    Connection::open(path).unwrap()
}

fn strings(connection: &Connection, query: &str, parameters: impl Params) -> BTreeSet<String> {
    connection
        .prepare(query)
        .unwrap()
        .query_map(parameters, |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn count(connection: &Connection, query: &str) -> i64 {
    connection.query_row(query, [], |row| row.get(0)).unwrap()
}

struct World {
    directory: TempDir,
    away: Away,
    proposals: PortfolioQueue,
    questions: QuestionInbox,
    clock: Arc<AtomicI64>,
}

impl World {
    async fn template(directory: &Path, clock: Arc<AtomicI64>) -> PathBuf {
        let path = directory.join(DATABASE);
        let store = StateStore::open_with_clock(&path, Arc::new(Ticking(clock))).unwrap();
        ProjectService::open(store.clone(), directory.join("projects"))
            .await
            .unwrap();
        let connection = sql(&path);
        Portfolio::open(store.clone()).await.unwrap();
        PortfolioQueue::open(store.clone()).await.unwrap();
        QuestionInbox::open(store.clone()).await.unwrap();
        CeoWake::open(store.clone()).await.unwrap();
        Away::open(store).await.unwrap();
        connection
            .execute_batch(
                "INSERT INTO projects_v1(id,name,cwd,created_at_ms) VALUES('project','Project','/model/project',0);
                 INSERT INTO harness_chats(id,stored) VALUES('ceo','{}');
                 INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,'project','ceo');",
            )
            .unwrap();
        let snapshot = directory.join("node-0.sqlite3");
        connection
            .execute("VACUUM INTO ?1", [snapshot.to_str().unwrap()])
            .unwrap();
        snapshot
    }

    async fn open(snapshot: &Path, clock: Arc<AtomicI64>) -> Self {
        let directory = tempfile::tempdir().unwrap();
        std::fs::copy(snapshot, directory.path().join(DATABASE)).unwrap();
        let store = StateStore::open_with_clock(
            directory.path().join(DATABASE),
            Arc::new(Ticking(clock.clone())),
        )
        .unwrap();
        Self {
            away: Away::open(store.clone()).await.unwrap(),
            proposals: PortfolioQueue::open(store.clone()).await.unwrap(),
            questions: QuestionInbox::open(store).await.unwrap(),
            directory,
            clock,
        }
    }

    fn sql(&self) -> Connection {
        sql(&self.directory.path().join(DATABASE))
    }

    fn snapshot(&self, into: &Path, number: usize) -> PathBuf {
        let snapshot = into.join(format!("node-{number}.sqlite3"));
        self.sql()
            .execute("VACUUM INTO ?1", [snapshot.to_str().unwrap()])
            .unwrap();
        snapshot
    }

    async fn observe(&self) -> Observation {
        let connection = self.sql();
        let switch = self.away.switch().await.unwrap();
        let silenced = |kind: &str| match &switch {
            Switch::On { stretch } => strings(
                &connection,
                "SELECT item_id FROM away_routed_v1 WHERE kind=?1 AND silence_id=?2",
                params![kind, stretch.id],
            ),
            _ => BTreeSet::new(),
        };
        let silenced_proposals = silenced("proposal");
        let silenced_cards = silenced("held");
        Observation {
            stored: connection
                .query_row("SELECT stored FROM away_switch_v1", [], |row| row.get(0))
                .unwrap(),
            switches: count(&connection, "SELECT count(*) FROM away_switch_log_v1"),
            started: connection
                .prepare("SELECT stretch_id FROM away_switch_log_v1 WHERE json_extract(entry,'$.to')='on' ORDER BY seq")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap(),
            reports: strings(
                &connection,
                "SELECT stretch_id FROM away_reports_v1",
                params![],
            ),
            records: count(&connection, "SELECT count(*) FROM away_records_v1"),
            resolutions: count(
                &connection,
                "SELECT count(*) FROM portfolio_proposal_resolutions_v1",
            ),
            answers: count(
                &connection,
                "SELECT count(*) FROM owner_questions WHERE answer IS NOT NULL",
            ),
            listed_proposals: self
                .proposals
                .proposals()
                .await
                .unwrap()
                .into_iter()
                .filter(|proposal| proposal.status == ProposalStatus::Pending)
                .map(|proposal| proposal.id)
                .collect(),
            silenced_proposals,
            listed_cards: self
                .questions
                .cards()
                .await
                .unwrap()
                .into_iter()
                .filter(|card| card.answer.is_none())
                .map(|card| card.question.id)
                .collect(),
            silenced_cards,
            switch,
        }
    }

    fn says(&self, id: &str, text: &str) {
        self.sql()
            .execute(
                "INSERT OR IGNORE INTO harness_turns(chat_id,id,ordinal,stored)
                 VALUES('ceo',?1,(SELECT COUNT(*) FROM harness_turns WHERE chat_id='ceo'),?2)",
                params![id, json!({"record":{"id":id,"text":text}}).to_string()],
            )
            .unwrap();
    }

    fn owner_says(&self, said: &mut Vec<Said>, is_naming_the_mode: bool) -> String {
        let now = self.clock.fetch_add(1, Ordering::SeqCst);
        let words = match is_naming_the_mode {
            true => format!("Please flip Away, message {now}"),
            false => "yes".to_owned(),
        };
        self.says(&format!("owner-{now}"), &words);
        said.push(Said {
            words: words.clone(),
            is_naming_the_mode,
            is_spent: false,
            is_stale: false,
        });
        words
    }

    async fn ceo_flips(&self, words: String) -> bool {
        let requester = Requester::Ceo {
            owner_words: Some(words),
        };
        match self.away.switch().await.unwrap() {
            Switch::On { .. } => self.away.turn_off(requester).await.is_err(),
            _ => self.away.turn_on(requester).await.is_err(),
        }
    }

    async fn ceo_quotes(&self, words: String, said: &mut [Said]) -> bool {
        let is_refused = self.ceo_flips(words).await;
        if !is_refused && let Some(last) = said.last_mut() {
            last.is_spent = true;
        }
        is_refused
    }

    async fn hold(&self, body: &str) -> bool {
        self.away
            .hold(HoldRequest {
                id: "sign-in".into(),
                what: format!("Sign in to the deploy host ({body})"),
                why: OwnersReason::SignIn,
                evidence: "The deploy tool asked for a browser sign-in.".into(),
                options: vec!["sign in now".into(), "skip this deploy".into()],
                recommended: "sign in now".into(),
            })
            .await
            .is_err()
    }

    async fn act(&self, action: Action, said: &mut Vec<Said>) -> Vec<bool> {
        let mut refused = Vec::new();
        let now = self.clock.load(Ordering::SeqCst);
        match action {
            Action::OwnerOn => refused.push(self.away.turn_on(Requester::OwnerApi).await.is_err()),
            Action::OwnerOff => {
                refused.push(self.away.turn_off(Requester::OwnerApi).await.is_err())
            }
            Action::OwnerSaysYes => {
                self.owner_says(said, false);
            }
            Action::OwnerAsksForAway => {
                self.owner_says(said, true);
            }
            Action::CeoAtANewOwnerMessage => {
                let words = self.owner_says(said, true);
                assert!(self.ceo_flips(format!("  {words}\n")).await);
                refused.push(self.ceo_quotes(words, said).await);
            }
            Action::CeoQuotesTheNewestOwnerMessage => {
                if let Some(newest) = said.last() {
                    refused.push(self.ceo_quotes(newest.words.clone(), said).await);
                }
            }
            Action::CeoQuotesAnOlderOwnerMessage => {
                if let Some(older) = said.len().checked_sub(2).map(|index| &said[index]) {
                    refused.push(self.ceo_quotes(older.words.clone(), said).await);
                }
            }
            Action::CeoWithoutAnOwnersMessage => {
                self.says(
                    &format!("{WAKE_ID_PREFIX}{now}"),
                    "Please flip Away from a wake",
                );
                self.says(
                    CEO_STARTUP_TURN_ID,
                    "Please flip Away from the startup prompt",
                );
                for words in [
                    "Please flip Away from a wake",
                    "Please flip Away from the startup prompt",
                    "Please flip Away, invented by the CEO",
                    "Please flip Away",
                ] {
                    refused.push(self.ceo_flips(words.into()).await);
                }
                refused.push(self.away.turn_on(Requester::Goblin).await.is_err());
                refused.push(self.away.turn_off(Requester::Goblin).await.is_err());
                refused.push(
                    self.away
                        .turn_on(Requester::Ceo { owner_words: None })
                        .await
                        .is_err(),
                );
            }
            Action::ProposalArrives => {
                let id = format!("plan-{now}");
                self.proposals
                    .propose(
                        id.clone(),
                        "ceo".into(),
                        PlanSpec {
                            id,
                            title: "Model plan".into(),
                            max_active: 1,
                            nodes: vec![NodeSpec {
                                id: "work".into(),
                                depends_on: Vec::new(),
                                priority: 0,
                                task: json!({"project_id":"project","title":"work","instruction":"test",
                                    "worker":{},"reviewer":{},"gate":{"argv":["true"]}}),
                                follows: None,
                                assignment: None,
                            }],
                            not_before_ms: None,
                            deadline_ms: None,
                            repeat: None,
                            questions: Vec::new(),
                        },
                    )
                    .await
                    .unwrap();
            }
            Action::CeoDecides => {
                let raised = self.away.status().await.unwrap().raised_to_ceo;
                let (subject, options) = match raised.first() {
                    Some(Raised::Proposal { proposal_id, .. }) => (
                        Subject::Proposal {
                            proposal_id: proposal_id.clone(),
                        },
                        vec!["approve".into(), "decline".into()],
                    ),
                    _ => (Subject::Choice, vec!["approve".into(), "wait".into()]),
                };
                refused.push(
                    self.away
                        .decide(DecisionRequest {
                            id: format!("decision-{now}"),
                            question: "Start the next plan?".into(),
                            options,
                            decided: "approve".into(),
                            evidence: "It is next in the notes.".into(),
                            deletes_data: false,
                            subject,
                        })
                        .await
                        .is_err(),
                );
            }
            Action::CeoHolds => refused.push(self.hold("held while away").await),
            Action::OwnerActs => {
                refused.push(self.away.require_readable().await.is_err());
                let observed = self.observe().await;
                if let Some(proposal) = observed.listed_proposals.into_iter().next() {
                    refused.push(
                        self.proposals
                            .resolve(
                                proposal,
                                ProposalDecision::Approve,
                                None,
                                goblins_core::decided_by::Client::Desktop,
                            )
                            .await
                            .is_err(),
                    );
                }
                let cards = self.questions.cards().await.unwrap();
                if let Some(card) = cards.into_iter().find(|card| card.answer.is_none()) {
                    refused.push(
                        self.questions
                            .answer(
                                card.question.project_id,
                                card.question.id,
                                Answer::Choice { index: 0 },
                                goblins_core::decided_by::Client::Desktop,
                            )
                            .await
                            .is_err(),
                    );
                }
            }
            Action::Corrupt => {
                self.sql()
                    .execute(
                        "UPDATE away_switch_v1 SET stored='{\"state\":\"on\",\"stretch\":'",
                        [],
                    )
                    .unwrap();
            }
            Action::StopWhileTurningOff => {
                if matches!(self.away.switch().await.unwrap(), Switch::On { .. }) {
                    let connection = self.sql();
                    connection
                        .execute_batch(
                            "CREATE TRIGGER stop_before_the_report BEFORE INSERT ON away_reports_v1
                             BEGIN SELECT RAISE(ABORT,'the controller stopped'); END;",
                        )
                        .unwrap();
                    refused.push(self.away.turn_off(Requester::OwnerApi).await.is_err());
                    connection
                        .execute_batch("DROP TRIGGER stop_before_the_report;")
                        .unwrap();
                }
            }
            Action::Tick => refused.push(self.away.tick().await.is_err()),
            Action::WholeStretchWithAHold => {
                refused.push(self.away.turn_on(Requester::OwnerApi).await.is_err());
                refused.push(self.hold(&format!("asked at {now}")).await);
                refused.push(self.away.turn_off(Requester::OwnerApi).await.is_err());
            }
        }
        refused
    }

    fn check_switch_log(&self) {
        let connection = self.sql();
        let entries = strings(
            &connection,
            "SELECT entry FROM away_switch_log_v1",
            params![],
        );
        let mut spent = HashSet::new();
        for entry in entries {
            let entry: Value = serde_json::from_str(&entry).unwrap();
            let (by, mode_word) = match entry["to"].as_str().unwrap() {
                "on" => (&entry["stretch"]["turned_on_by"], json!("away")),
                "turning_off" => (&entry["ending"]["turned_off_by"], Value::Null),
                "reset" => {
                    assert_eq!(
                        entry["ending"]["turned_off_by"]["by"], "owner_api",
                        "{entry}"
                    );
                    continue;
                }
                _ => continue,
            };
            if by["by"] == "owner_api" {
                continue;
            }
            let turn = by["turn_id"].as_str().unwrap();
            assert!(turn.starts_with("owner-"), "{entry}");
            let text: String = connection
                .query_row(
                    "SELECT json_extract(stored,'$.record.text') FROM harness_turns WHERE id=?1",
                    [turn],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(by["owner_words"], text.as_str(), "{entry}");
            assert_eq!(by["mode_word"], mode_word, "{entry}");
            assert!(spent.insert(turn.to_owned()), "{turn} switched Away twice");
        }
        let decided_unraised = count(
            &connection,
            "SELECT count(*) FROM away_records_v1 r
             WHERE json_extract(r.record,'$.outcome')='decided' AND json_extract(r.record,'$.subject.kind')='proposal'
               AND NOT EXISTS(SELECT 1 FROM away_routed_v1 p WHERE p.kind='proposal'
                   AND p.item_id=json_extract(r.record,'$.subject.proposal_id') AND p.silence_id=r.stretch_id)",
        );
        assert_eq!(decided_unraised, 0);
    }
}

fn check(trace: &[Action], before: &Observation, refused: &[bool], after: &Observation) {
    let action = *trace.last().unwrap();
    let context =
        || format!("{trace:?}\nrefused: {refused:?}\nbefore: {before:#?}\nafter: {after:#?}");
    let is_all_refused = refused.iter().all(|refused| *refused);
    let is_unreadable = |switch: &Switch| matches!(switch, Switch::Unreadable { .. });
    if after.switch == Switch::Off {
        assert_eq!(after.stored, Switch::Off.encode().unwrap(), "{}", context());
        for stretch in &after.started {
            assert!(after.reports.contains(stretch), "{}", context());
        }
    }
    assert!(after.reports.is_superset(&before.reports), "{}", context());
    assert!(after.records >= before.records, "{}", context());
    if action == Action::Corrupt {
        assert!(is_unreadable(&after.switch), "{}", context());
    }
    if is_unreadable(&before.switch) {
        if matches!(
            action,
            Action::CeoDecides | Action::CeoHolds | Action::OwnerActs
        ) {
            assert!(is_all_refused, "{}", context());
            assert_eq!(after.records, before.records, "{}", context());
            assert_eq!(after.resolutions, before.resolutions, "{}", context());
            assert_eq!(after.answers, before.answers, "{}", context());
        }
        if !is_unreadable(&after.switch) {
            assert!(
                matches!(action, Action::OwnerOff | Action::WholeStretchWithAHold),
                "{}",
                context()
            );
        }
        if action == Action::ProposalArrives {
            assert_eq!(
                after.listed_proposals,
                before.listed_proposals,
                "{}",
                context()
            );
        }
    }
    if action == Action::CeoWithoutAnOwnersMessage {
        assert!(is_all_refused, "{}", context());
    }
    if matches!(
        action,
        Action::OwnerSaysYes
            | Action::OwnerAsksForAway
            | Action::CeoWithoutAnOwnersMessage
            | Action::CeoDecides
            | Action::CeoHolds
            | Action::ProposalArrives
            | Action::OwnerActs
    ) {
        assert_eq!(after.stored, before.stored, "{}", context());
    }
    match (&before.switch, action) {
        (Switch::Off, Action::CeoAtANewOwnerMessage | Action::OwnerOn) => {
            assert!(matches!(after.switch, Switch::On { .. }), "{}", context())
        }
        (Switch::On { .. }, Action::CeoAtANewOwnerMessage | Action::OwnerOff)
        | (Switch::TurningOff { .. }, Action::OwnerOff | Action::Tick)
        | (Switch::Unreadable { .. }, Action::OwnerOff)
        | (_, Action::WholeStretchWithAHold) => {
            assert_eq!(after.switch, Switch::Off, "{}", context())
        }
        _ => {}
    }
    if before.switch == Switch::Off && action == Action::WholeStretchWithAHold {
        assert!(refused.iter().all(|refused| !*refused), "{}", context());
    }
    if after.switch.is_silencing_the_owner() {
        assert!(
            after
                .listed_proposals
                .is_disjoint(&after.silenced_proposals),
            "{}",
            context()
        );
        assert!(
            after.listed_cards.is_disjoint(&after.silenced_cards),
            "{}",
            context()
        );
    }
    if matches!(after.switch, Switch::On { .. }) && action == Action::ProposalArrives {
        assert_eq!(
            after.listed_proposals,
            before.listed_proposals,
            "{}",
            context()
        );
        assert_eq!(
            after.silenced_proposals.len(),
            before.silenced_proposals.len() + 1,
            "{}",
            context()
        );
    }
}

#[tokio::test]
async fn every_sequence_of_switches_decisions_and_owner_acts_keeps_the_away_contract_on_the_real_store()
 {
    let clock = Arc::new(AtomicI64::new(1_000));
    let snapshots = tempfile::tempdir().unwrap();
    let template = World::template(snapshots.path(), clock.clone()).await;
    let mut pending = vec![(template, Vec::<Action>::new(), Vec::<Said>::new())];
    let mut checked = 0;
    let mut explored = BTreeSet::new();
    while let Some((snapshot, trace, said_before)) = pending.pop() {
        for action in ACTIONS {
            let world = World::open(&snapshot, clock.clone()).await;
            let before = world.observe().await;
            let mut said = said_before.clone();
            let refused = world.act(action, &mut said).await;
            let after = world.observe().await;
            let mut next = trace.clone();
            next.push(action);
            check(&next, &before, &refused, &after);
            world.check_switch_log();
            let may_switch = matches!(before.switch, Switch::Off | Switch::On { .. });
            let quoted = match action {
                Action::CeoQuotesTheNewestOwnerMessage => said_before.last(),
                Action::CeoQuotesAnOlderOwnerMessage => said_before
                    .len()
                    .checked_sub(2)
                    .map(|index| &said_before[index]),
                _ => None,
            };
            let is_quoting = matches!(
                action,
                Action::CeoQuotesTheNewestOwnerMessage | Action::CeoQuotesAnOlderOwnerMessage
            );
            match (action, quoted) {
                (Action::CeoAtANewOwnerMessage, _) => {
                    assert_eq!(refused, [!may_switch], "{next:?}")
                }
                (_, Some(quoted)) => assert_eq!(
                    refused,
                    [!may_ceo_switch(&said_before, &quoted.words, &before.switch)],
                    "{next:?} {said_before:?}"
                ),
                (_, None) if is_quoting => assert!(refused.is_empty()),
                _ => {}
            }
            if after.switches > before.switches {
                for message in &mut said {
                    message.is_stale = true;
                }
            }
            checked += 1;
            let newest = said_before.last();
            explored.insert(match (&before.switch, action, quoted, newest) {
                (Switch::Off, Action::CeoQuotesTheNewestOwnerMessage, Some(quoted), _)
                    if !quoted.is_naming_the_mode && !quoted.is_spent && !quoted.is_stale =>
                {
                    "a fresh yes that must not turn Away on"
                }
                (Switch::On { .. }, Action::CeoQuotesTheNewestOwnerMessage, Some(quoted), _)
                    if !quoted.is_naming_the_mode && !quoted.is_spent && !quoted.is_stale =>
                {
                    "a fresh yes that turns Away off"
                }
                (
                    Switch::Off | Switch::On { .. },
                    Action::CeoQuotesAnOlderOwnerMessage,
                    Some(quoted),
                    Some(newest),
                ) if quoted.words != newest.words && !quoted.is_spent && !quoted.is_stale => {
                    "a fresh owner message that is not the newest"
                }
                (Switch::Off | Switch::On { .. }, _, Some(quoted), _)
                    if quoted.is_stale && !quoted.is_spent =>
                {
                    "an unused owner message from before the last switch"
                }
                (Switch::Off | Switch::On { .. }, _, Some(quoted), _) if quoted.is_spent => {
                    "an owner message that already switched"
                }
                (Switch::Off, Action::CeoQuotesTheNewestOwnerMessage, Some(quoted), _)
                    if quoted.is_naming_the_mode =>
                {
                    "a fresh owner message naming the mode"
                }
                _ => "",
            });
            explored.insert(match (&before.switch, action) {
                (Switch::Unreadable { .. }, Action::ProposalArrives) => {
                    "an arrival while unreadable"
                }
                (Switch::Unreadable { .. }, Action::OwnerActs) => "an owner act while unreadable",
                (Switch::On { .. }, Action::CeoDecides)
                    if after.resolutions > before.resolutions =>
                {
                    "a proposal the CEO approved while away"
                }
                (Switch::TurningOff { .. }, Action::Tick) => "a restart while turning off",
                (Switch::Off, Action::WholeStretchWithAHold)
                    if trace.contains(&Action::WholeStretchWithAHold) =>
                {
                    "the same hold in a later stretch"
                }
                _ => "",
            });
            if next.len() < STORE_DEPTH {
                pending.push((world.snapshot(snapshots.path(), checked), next, said));
            }
        }
    }

    assert_eq!(
        checked,
        (1..=STORE_DEPTH as u32)
            .map(|depth| ACTIONS.len().pow(depth))
            .sum::<usize>()
    );
    for case in [
        "an arrival while unreadable",
        "an owner act while unreadable",
        "a proposal the CEO approved while away",
        "a restart while turning off",
        "the same hold in a later stretch",
        "an unused owner message from before the last switch",
        "an owner message that already switched",
        "a fresh yes that must not turn Away on",
        "a fresh yes that turns Away off",
        "a fresh owner message that is not the newest",
        "a fresh owner message naming the mode",
    ] {
        assert!(explored.contains(case), "never explored {case}");
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Abstract {
    stored: String,
    started: usize,
    reports: BTreeSet<usize>,
}

#[test]
fn the_transition_function_keeps_its_rules_over_every_sequence() {
    let owner_message = Switcher::CeoAtOwnersMessage {
        chat_id: "ceo".into(),
        turn_id: "owner-1".into(),
        owner_words: "turn Away on".into(),
        mode_word: Some("away".into()),
    };
    let events = [
        Event::TurnOn(Switcher::OwnerApi),
        Event::TurnOff(Switcher::OwnerApi),
        Event::TurnOn(owner_message.clone()),
        Event::TurnOff(owner_message),
        Event::SaveReport,
    ];
    let initial = Abstract {
        stored: Switch::Off.encode().unwrap(),
        started: 0,
        reports: BTreeSet::new(),
    };
    let mut visited = HashSet::from([initial.clone()]);
    let mut frontier = vec![initial];
    for _ in 0..TRANSITION_DEPTH {
        let mut next = Vec::new();
        for state in &frontier {
            for event in events.iter().cloned().map(Some).chain([None]) {
                let mut after = state.clone();
                let switch = Switch::decode(&state.stored);
                match event.clone() {
                    None => after.stored = "{\"state\":".into(),
                    Some(event) => {
                        let moment = Moment {
                            now_ms: state.started as i64,
                            new_stretch_id: format!("stretch-{}", state.started),
                        };
                        match transition(&switch, event.clone(), moment) {
                            Err(_) | Ok(Transition::Unchanged) => {}
                            Ok(Transition::TurnOn { stretch }) => {
                                after.started += 1;
                                after.stored = Switch::On { stretch }.encode().unwrap();
                            }
                            Ok(Transition::BeginTurningOff { stretch, ending }) => {
                                after.stored =
                                    Switch::TurningOff { stretch, ending }.encode().unwrap();
                            }
                            Ok(Transition::SaveReportThenWriteOff { .. }) => {
                                after.reports.insert(state.started);
                                after.stored = Switch::Off.encode().unwrap();
                            }
                            Ok(Transition::ResetToOff { ending, .. }) => {
                                assert_eq!(ending.turned_off_by, Switcher::OwnerApi);
                                if state.started > 0 {
                                    after.reports.insert(state.started);
                                }
                                after.stored = Switch::Off.encode().unwrap();
                            }
                        }
                        if matches!(switch, Switch::Unreadable { .. })
                            && !matches!(Switch::decode(&after.stored), Switch::Unreadable { .. })
                        {
                            assert_eq!(event, Event::TurnOff(Switcher::OwnerApi));
                        }
                    }
                }
                let now = Switch::decode(&after.stored);
                if now == Switch::Off {
                    assert_eq!(after.reports.len(), after.started, "{event:?} {after:?}");
                }
                if matches!(now, Switch::TurningOff { .. }) {
                    assert_eq!(recovery(&now), Some(Event::SaveReport));
                    assert!(now.ceo_may_decide().is_err());
                }
                if matches!(now, Switch::Unreadable { .. }) {
                    assert!(now.ceo_may_decide().is_err());
                    assert!(now.require_readable().is_err());
                    assert!(now.owners_step("a step").is_err());
                }
                if visited.insert(after.clone()) {
                    next.push(after);
                }
            }
        }
        frontier = next;
    }
    assert!(visited.len() > 20, "explored {} states", visited.len());
}

#[test]
fn a_switch_that_cannot_be_read_never_reads_as_off() {
    for stored in [
        "",
        "{}",
        "not json",
        "{\"state\":\"off\",\"extra\":1}",
        "{\"state\":\"sideways\"}",
        "{\"state\":\"on\",\"stretch\":{\"id\":\" \",\"since_ms\":1,\"turned_on_by\":{\"by\":\"owner_api\"}}}",
        "{\"state\":\"on\",\"stretch\":{\"id\":\"s\",\"since_ms\":1,\"turned_on_by\":{\"by\":\"ceo_at_owners_message\",\"chat_id\":\"ceo\",\"turn_id\":\"t\",\"owner_words\":\"two  spaces\"}}}",
        "{\"state\":\"on\",\"stretch\":{\"id\":\"s\",\"since_ms\":1,\"turned_on_by\":{\"by\":\"ceo_at_owners_message\",\"chat_id\":\"ceo\",\"turn_id\":\"t\",\"owner_words\":\"yes\",\"mode_word\":\"away\"}}}",
    ] {
        let switch = Switch::decode(stored);

        assert!(
            matches!(switch, Switch::Unreadable { .. }),
            "{stored}: {switch:?}"
        );
        assert!(switch.is_silencing_the_owner());
        assert!(switch.away_stretch().is_none());
    }
}
