use crate::{
    projects::validate_id,
    state::{Schema, StateError, StateStore},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::RangeInclusive};
use thiserror::Error;

pub(crate) const SCHEMA: Schema = Schema {
    module: "owner_settings",
    migrations: &["CREATE TABLE IF NOT EXISTS owner_settings_v1(
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL CHECK(json_valid(value)),
            updated_at_ms INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS owner_setting_changes_v1(
            operation_id TEXT PRIMARY KEY,
            setting TEXT NOT NULL,
            digest TEXT NOT NULL,
            changed_at_ms INTEGER NOT NULL);
        CREATE TRIGGER IF NOT EXISTS owner_setting_changes_no_update BEFORE UPDATE ON owner_setting_changes_v1 BEGIN SELECT RAISE(ABORT,'owner setting changes are append-only'); END;
        CREATE TRIGGER IF NOT EXISTS owner_setting_changes_no_delete BEFORE DELETE ON owner_setting_changes_v1 BEGIN SELECT RAISE(ABORT,'owner setting changes are append-only'); END;"],
};

const SEED: &str = include_str!("../policy/retention.json");
const SETTING: &str = "retention";
pub const DAY_MS: i64 = 86_400_000;
const KEEP_DAYS: RangeInclusive<u32> = 1..=3650;
const KEEP_COUNT: RangeInclusive<u32> = 0..=1000;
pub const LIMIT_BYTES: RangeInclusive<u64> = 1_000_000_000..=1_000_000_000_000_000;
const MAX_CHANGED_KINDS: usize = 64;

pub type Result<T> = std::result::Result<T, RetentionError>;

#[derive(Debug, Error)]
pub enum RetentionError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    State(#[from] StateError),
}

impl From<serde_json::Error> for RetentionError {
    fn from(error: serde_json::Error) -> Self {
        Self::State(error.into())
    }
}

impl From<rusqlite::Error> for RetentionError {
    fn from(error: rusqlite::Error) -> Self {
        Self::State(error.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Regenerable,
    History,
    Protected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Delete,
    Archive,
    Keep,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindPolicy {
    pub kind: String,
    pub class: Class,
    pub keep_days: Option<u32>,
    pub keep_count: Option<u32>,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Follows {
    Task,
    LaterTask,
    Engine,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableRule {
    pub table: String,
    pub follows: Follows,
    pub per_task_bound: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub regenerable_limit_bytes: u64,
    pub kinds: Vec<KindPolicy>,
    pub tables: Vec<TableRule>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindChange {
    pub kind: String,
    pub keep_days: Option<u32>,
    pub keep_count: Option<u32>,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetentionChange {
    pub operation_id: String,
    #[serde(default)]
    pub kinds: Vec<KindChange>,
    #[serde(default)]
    pub regenerable_limit_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerChanges {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    regenerable_limit_bytes: Option<u64>,
    #[serde(default)]
    kinds: BTreeMap<String, KindChange>,
}

#[derive(Clone, Debug, Serialize)]
pub struct KindView {
    #[serde(flatten)]
    pub current: KindPolicy,
    pub seed: KindPolicy,
}

#[derive(Clone, Debug, Serialize)]
pub struct RetentionView {
    pub regenerable_limit_bytes: u64,
    pub seed_regenerable_limit_bytes: u64,
    pub kinds: Vec<KindView>,
    pub tables: Vec<TableRule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub settled_at_ms: i64,
    pub newer_of_its_kind: u32,
    pub is_unlanded_or_dirty: bool,
    pub is_referenced: bool,
    pub is_uncertain: bool,
}

impl Facts {
    pub fn settled(settled_at_ms: i64) -> Self {
        Self {
            settled_at_ms,
            newer_of_its_kind: 0,
            is_unlanded_or_dirty: false,
            is_referenced: false,
            is_uncertain: false,
        }
    }
}

pub fn may_remove(kind: &str, facts: &Facts, policy: &Policy, now_ms: i64) -> bool {
    let Some(entry) = policy.kinds.iter().find(|entry| entry.kind == kind) else {
        return false;
    };
    let (Some(keep_days), Some(keep_count)) = (entry.keep_days, entry.keep_count) else {
        return false;
    };
    entry.class != Class::Protected
        && entry.action != Action::Keep
        && !facts.is_unlanded_or_dirty
        && !facts.is_referenced
        && !facts.is_uncertain
        && now_ms.saturating_sub(facts.settled_at_ms) >= i64::from(keep_days) * DAY_MS
        && facts.newer_of_its_kind >= keep_count
}

fn invalid(message: impl Into<String>) -> RetentionError {
    RetentionError::Invalid(message.into())
}

fn validate_entry(entry: &KindPolicy) -> Result<()> {
    let actions: &[Action] = match entry.class {
        Class::Regenerable => &[Action::Delete, Action::Keep],
        Class::History => &[Action::Archive, Action::Keep],
        Class::Protected => {
            if entry.action != Action::Keep
                || entry.keep_days.is_some()
                || entry.keep_count.is_some()
            {
                return Err(invalid(format!(
                    "{} is protected: it is always kept and cannot be made removable",
                    entry.kind
                )));
            }
            return Ok(());
        }
    };
    if !actions.contains(&entry.action) {
        return Err(invalid(format!(
            "{} cannot take the action {:?}",
            entry.kind, entry.action
        )));
    }
    match (entry.keep_days, entry.keep_count) {
        (Some(days), Some(count)) if KEEP_DAYS.contains(&days) && KEEP_COUNT.contains(&count) => {
            Ok(())
        }
        _ => Err(invalid(format!(
            "{} keeps from {} to {} days and from {} to {} of the newest",
            entry.kind,
            KEEP_DAYS.start(),
            KEEP_DAYS.end(),
            KEEP_COUNT.start(),
            KEEP_COUNT.end()
        ))),
    }
}

fn validate(policy: &Policy) -> Result<()> {
    if !LIMIT_BYTES.contains(&policy.regenerable_limit_bytes) {
        return Err(invalid(format!(
            "the limit for data that can be rebuilt is from {} to {} bytes",
            LIMIT_BYTES.start(),
            LIMIT_BYTES.end()
        )));
    }
    for (index, entry) in policy.kinds.iter().enumerate() {
        validate_entry(entry)?;
        if policy.kinds[..index]
            .iter()
            .any(|earlier| earlier.kind == entry.kind)
        {
            return Err(invalid(format!("{} is listed twice", entry.kind)));
        }
    }
    Ok(())
}

pub fn seed() -> Result<Policy> {
    let policy: Policy = serde_json::from_str(SEED)?;
    validate(&policy)?;
    Ok(policy)
}

fn applied(seed: &Policy, changes: &OwnerChanges) -> Result<Policy> {
    let mut policy = seed.clone();
    if let Some(limit) = changes.regenerable_limit_bytes {
        policy.regenerable_limit_bytes = limit;
    }
    for (kind, change) in &changes.kinds {
        let entry = policy
            .kinds
            .iter_mut()
            .find(|entry| &entry.kind == kind)
            .ok_or_else(|| invalid(format!("{kind} is not a kind this build keeps")))?;
        entry.keep_days = change.keep_days;
        entry.keep_count = change.keep_count;
        entry.action = change.action;
    }
    validate(&policy)?;
    Ok(policy)
}

fn stored_changes(db: &rusqlite::Connection) -> Result<OwnerChanges> {
    let stored: Option<String> = db
        .query_row(
            "SELECT value FROM owner_settings_v1 WHERE key=?1",
            [SETTING],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored
        .map(|value| serde_json::from_str(&value))
        .transpose()?
        .unwrap_or_default())
}

pub(crate) fn current(db: &rusqlite::Connection) -> Result<Policy> {
    applied(&seed()?, &stored_changes(db)?)
}

fn view_of(policy: Policy) -> Result<RetentionView> {
    let seed = seed()?;
    Ok(RetentionView {
        regenerable_limit_bytes: policy.regenerable_limit_bytes,
        seed_regenerable_limit_bytes: seed.regenerable_limit_bytes,
        kinds: policy
            .kinds
            .into_iter()
            .zip(seed.kinds)
            .map(|(current, seed)| KindView { current, seed })
            .collect(),
        tables: policy.tables,
    })
}

pub struct Retention(StateStore);

impl Retention {
    pub fn new(store: StateStore) -> Self {
        Self(store)
    }

    pub async fn policy(&self) -> Result<Policy> {
        self.0.call(|db, _| Ok(current(db))).await?
    }

    pub async fn view(&self) -> Result<RetentionView> {
        view_of(self.policy().await?)
    }

    pub async fn change(&self, change: RetentionChange) -> Result<RetentionView> {
        validate_id(&change.operation_id).map_err(|error| invalid(error.to_string()))?;
        if change.kinds.is_empty() && change.regenerable_limit_bytes.is_none() {
            return Err(invalid(
                "a retention change names at least one kind or the limit",
            ));
        }
        if change.kinds.len() > MAX_CHANGED_KINDS {
            return Err(invalid(format!(
                "a retention change names at most {MAX_CHANGED_KINDS} kinds"
            )));
        }
        for (index, kind) in change.kinds.iter().enumerate() {
            if change.kinds[..index]
                .iter()
                .any(|earlier| earlier.kind == kind.kind)
            {
                return Err(invalid(format!("{} is named twice", kind.kind)));
            }
        }
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&change)?));
        self.0
            .call(move |db, clock| Ok(record(db, clock.now_ms(), &change, &digest)))
            .await??;
        self.view().await
    }

    pub async fn set_limit(&self, regenerable_limit_bytes: u64) -> Result<RetentionView> {
        let operation_id = format!("limit-{regenerable_limit_bytes}");
        let change = RetentionChange {
            operation_id,
            kinds: Vec::new(),
            regenerable_limit_bytes: Some(regenerable_limit_bytes),
        };
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&change)?));
        self.0
            .call(move |db, clock| Ok(record_limit(db, clock.now_ms(), &change, &digest)))
            .await??;
        self.view().await
    }
}

fn record_limit(
    db: &mut rusqlite::Connection,
    now: i64,
    change: &RetentionChange,
    digest: &str,
) -> Result<()> {
    let tx = db.transaction()?;
    let mut changes = stored_changes(&tx)?;
    changes.regenerable_limit_bytes = change.regenerable_limit_bytes;
    applied(&seed()?, &changes)?;
    save(&tx, now, &changes)?;
    tx.execute(
        "INSERT OR IGNORE INTO owner_setting_changes_v1(operation_id,setting,digest,changed_at_ms) VALUES(?1,?2,?3,?4)",
        params![change.operation_id, SETTING, digest, now],
    )?;
    tx.commit()?;
    Ok(())
}

fn save(tx: &rusqlite::Transaction, now: i64, changes: &OwnerChanges) -> Result<()> {
    tx.execute(
        "INSERT INTO owner_settings_v1(key,value,updated_at_ms) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at_ms=excluded.updated_at_ms",
        params![SETTING, serde_json::to_string(changes)?, now],
    )?;
    Ok(())
}

fn record(
    db: &mut rusqlite::Connection,
    now: i64,
    change: &RetentionChange,
    digest: &str,
) -> Result<()> {
    let tx = db.transaction()?;
    let recorded: Option<String> = tx
        .query_row(
            "SELECT digest FROM owner_setting_changes_v1 WHERE operation_id=?1",
            [&change.operation_id],
            |row| row.get(0),
        )
        .optional()?;
    match recorded {
        Some(recorded) if recorded == digest => return Ok(()),
        Some(_) => {
            return Err(RetentionError::Conflict(format!(
                "the operation {} already changed something else",
                change.operation_id
            )));
        }
        None => {}
    }
    let mut changes = stored_changes(&tx)?;
    if let Some(limit) = change.regenerable_limit_bytes {
        changes.regenerable_limit_bytes = Some(limit);
    }
    for kind in &change.kinds {
        changes.kinds.insert(kind.kind.clone(), kind.clone());
    }
    applied(&seed()?, &changes)?;
    save(&tx, now, &changes)?;
    tx.execute(
        "INSERT INTO owner_setting_changes_v1(operation_id,setting,digest,changed_at_ms) VALUES(?1,?2,?3,?4)",
        params![change.operation_id, SETTING, digest, now],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000 * DAY_MS;
    const CLASSES: [Class; 3] = [Class::Regenerable, Class::History, Class::Protected];
    const ACTIONS: [Action; 3] = [Action::Delete, Action::Archive, Action::Keep];
    const PROTECTED: [&str; 6] = [
        "unlanded_work",
        "branches",
        "decisions",
        "receipts",
        "notes",
        "secrets",
    ];
    const TABLES_ADDED_SINCE_THE_DESIGN: [&str; 14] = [
        "task_sessions_v1",
        "chat_edits_v1",
        "task_observations_v1",
        "task_edits_v1",
        "edit_overlaps_v1",
        "edit_overlap_decisions_v2",
        "edit_overlap_running_v1",
        "shows_v1",
        "show_picture_uses_v1",
        "show_pictures_v1",
        "shows_quiet_v1",
        "merge_train_ends_v1",
        "owner_key_requests_v1",
        "agent_programs_v1",
    ];

    fn every_kind_and_malformed_ones() -> Policy {
        let mut policy = seed().unwrap();
        for class in CLASSES {
            for action in ACTIONS {
                for (keep_days, keep_count) in
                    [(Some(2), Some(1)), (None, None), (Some(0), Some(0))]
                {
                    policy.kinds.push(KindPolicy {
                        kind: format!("{class:?}-{action:?}-{keep_days:?}-{keep_count:?}"),
                        class,
                        keep_days,
                        keep_count,
                        action,
                    });
                }
            }
        }
        policy
    }

    fn around(threshold: u32) -> [u32; 4] {
        [0, threshold.saturating_sub(1), threshold, threshold + 1]
    }

    #[test]
    fn may_remove_says_yes_only_for_a_settled_unprotected_unit_of_a_kind_that_removes() {
        let policy = every_kind_and_malformed_ones();
        let mut answers = [0usize; 2];
        for entry in &policy.kinds {
            let days = entry.keep_days.unwrap_or(0);
            let count = entry.keep_count.unwrap_or(0);
            for age_days in around(days) {
                let at_threshold = i64::from(age_days) * DAY_MS;
                for age_ms in [at_threshold - 1, at_threshold] {
                    for newer_of_its_kind in around(count) {
                        for flags in 0..8u8 {
                            let facts = Facts {
                                settled_at_ms: NOW - age_ms,
                                newer_of_its_kind,
                                is_unlanded_or_dirty: flags & 1 != 0,
                                is_referenced: flags & 2 != 0,
                                is_uncertain: flags & 4 != 0,
                            };

                            let answer = may_remove(&entry.kind, &facts, &policy, NOW);

                            let expected = entry.class != Class::Protected
                                && entry.action != Action::Keep
                                && entry.keep_days.is_some()
                                && entry.keep_count.is_some()
                                && flags == 0
                                && age_ms >= i64::from(days) * DAY_MS
                                && newer_of_its_kind >= count;
                            assert_eq!(answer, expected, "{entry:?} {facts:?}");
                            answers[usize::from(answer)] += 1;
                        }
                    }
                }
            }
        }
        assert!(answers[0] > 0 && answers[1] > 0, "{answers:?}");
    }

    #[test]
    fn may_remove_says_no_for_a_kind_the_policy_does_not_name() {
        let facts = Facts {
            newer_of_its_kind: 1_000,
            ..Facts::settled(0)
        };

        assert!(!may_remove("unnamed", &facts, &seed().unwrap(), NOW));
    }

    #[test]
    fn the_seed_keeps_the_owners_work_and_records_with_no_time_limit() {
        let seed = seed().unwrap();

        let protected: Vec<&KindPolicy> = seed
            .kinds
            .iter()
            .filter(|entry| entry.class == Class::Protected)
            .collect();

        assert_eq!(
            protected
                .iter()
                .map(|entry| entry.kind.as_str())
                .collect::<Vec<_>>(),
            PROTECTED
        );
        assert!(
            protected
                .iter()
                .all(|entry| entry.action == Action::Keep && entry.keep_days.is_none())
        );
    }

    fn retention() -> (tempfile::TempDir, StateStore, Retention) {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        (directory, store.clone(), Retention::new(store))
    }

    #[tokio::test]
    async fn every_table_added_since_the_design_has_a_rule_with_its_bound() {
        let (_directory, store, _retention) = retention();
        let existing: Vec<String> = store
            .call(|db, _| {
                let mut statement =
                    db.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
                let names = statement
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                Ok(names)
            })
            .await
            .unwrap();

        let rules = seed().unwrap().tables;

        let named: Vec<&str> = rules.iter().map(|rule| rule.table.as_str()).collect();
        assert_eq!(named, TABLES_ADDED_SINCE_THE_DESIGN);
        for rule in &rules {
            assert!(
                existing.contains(&rule.table),
                "{} is not a table",
                rule.table
            );
            assert!(!rule.per_task_bound.trim().is_empty(), "{rule:?}");
        }
    }

    fn change(
        kind: &str,
        keep_days: Option<u32>,
        keep_count: Option<u32>,
        action: Action,
    ) -> RetentionChange {
        RetentionChange {
            operation_id: format!("change-{kind}"),
            kinds: vec![KindChange {
                kind: kind.into(),
                keep_days,
                keep_count,
                action,
            }],
            regenerable_limit_bytes: None,
        }
    }

    #[tokio::test]
    async fn a_change_outside_the_rules_is_refused_and_leaves_the_policy_as_it_was() {
        let (_directory, _store, retention) = retention();
        let before = retention.policy().await.unwrap();
        let mut nothing = change("leftovers", Some(2), Some(0), Action::Delete);
        nothing.kinds.clear();
        let mut twice = change("leftovers", Some(2), Some(0), Action::Delete);
        twice.kinds.push(twice.kinds[0].clone());
        let mut small_limit = change("leftovers", Some(2), Some(0), Action::Delete);
        small_limit.regenerable_limit_bytes = Some(1);
        let mut bad_operation = change("leftovers", Some(2), Some(0), Action::Delete);
        bad_operation.operation_id = "../outside".into();

        for (case, refused) in [
            (
                "a protected kind made removable",
                change("secrets", None, None, Action::Delete),
            ),
            (
                "a protected kind given a time",
                change("unlanded_work", Some(30), Some(0), Action::Keep),
            ),
            (
                "a kind this build does not keep",
                change("everything", Some(2), Some(0), Action::Delete),
            ),
            (
                "a regenerable kind archived",
                change("leftovers", Some(2), Some(0), Action::Archive),
            ),
            (
                "a history kind deleted",
                change("tasks", Some(30), Some(0), Action::Delete),
            ),
            (
                "no days",
                change("worktrees", None, Some(0), Action::Delete),
            ),
            (
                "zero days",
                change("worktrees", Some(0), Some(0), Action::Delete),
            ),
            (
                "too many days",
                change("worktrees", Some(3651), Some(0), Action::Delete),
            ),
            (
                "too many kept",
                change("worktrees", Some(3), Some(1001), Action::Delete),
            ),
            ("nothing", nothing),
            ("a kind named twice", twice),
            ("a limit below one gigabyte", small_limit),
            ("an operation that is not an identifier", bad_operation),
        ] {
            let error = retention.change(refused).await.unwrap_err();

            assert!(
                matches!(error, RetentionError::Invalid(_)),
                "{case}: {error}"
            );
        }
        assert_eq!(retention.policy().await.unwrap(), before);
    }

    #[tokio::test]
    async fn a_repeated_operation_changes_nothing_and_its_id_cannot_carry_another_change() {
        let (_directory, _store, retention) = retention();
        let longer = change("worktrees", Some(10), Some(2), Action::Delete);

        let first = retention.change(longer.clone()).await.unwrap();
        let repeated = retention.change(longer.clone()).await.unwrap();
        let mut other = longer;
        other.kinds[0].keep_days = Some(11);
        let refused = retention.change(other).await.unwrap_err();

        let worktrees = |view: &RetentionView| {
            view.kinds
                .iter()
                .find(|entry| entry.current.kind == "worktrees")
                .cloned()
                .unwrap()
        };
        assert_eq!(worktrees(&first).current.keep_days, Some(10));
        assert_eq!(worktrees(&first).seed.keep_days, Some(3));
        assert_eq!(worktrees(&repeated).current, worktrees(&first).current);
        assert!(matches!(refused, RetentionError::Conflict(_)), "{refused}");
        assert_eq!(
            worktrees(&retention.view().await.unwrap())
                .current
                .keep_days,
            Some(10)
        );
    }

    #[tokio::test]
    async fn the_limit_can_be_set_back_and_forth_and_never_below_one_gigabyte() {
        let (_directory, _store, retention) = retention();

        let raised = retention.set_limit(50_000_000_000).await.unwrap();
        let lowered = retention.set_limit(5_000_000_000).await.unwrap();
        let raised_again = retention.set_limit(50_000_000_000).await.unwrap();
        let refused = retention.set_limit(1).await.unwrap_err();

        assert_eq!(raised.regenerable_limit_bytes, 50_000_000_000);
        assert_eq!(lowered.regenerable_limit_bytes, 5_000_000_000);
        assert_eq!(raised_again.regenerable_limit_bytes, 50_000_000_000);
        assert!(matches!(refused, RetentionError::Invalid(_)), "{refused}");
        assert_eq!(
            retention.policy().await.unwrap().regenerable_limit_bytes,
            50_000_000_000
        );
    }
}
