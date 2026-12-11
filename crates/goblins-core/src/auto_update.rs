use crate::state::{StateError, StateStore};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
};

const SETTING: &str = "automatic_updates";
pub const CHECK_EVERY_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatePreference {
    pub is_automatic: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateOf {
    App,
    Agent,
    Connector,
    TerminalService,
    Browser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub of: UpdateOf,
    pub id: String,
    pub is_ready: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub agents_in_a_turn: BTreeSet<String>,
}

impl Activity {
    pub fn is_quiet(&self) -> bool {
        self.agents_in_a_turn.is_empty()
    }

    fn is_idle(&self, agent_id: &str) -> bool {
        !self.agents_in_a_turn.contains(agent_id)
    }
}

pub fn may_apply_now<'a>(
    preference: UpdatePreference,
    pending: &'a [Pending],
    activity: &Activity,
) -> Vec<&'a Pending> {
    if !preference.is_automatic {
        return Vec::new();
    }
    pending
        .iter()
        .filter(|update| update.is_ready)
        .filter(|update| match update.of {
            UpdateOf::Agent => activity.is_idle(&update.id),
            UpdateOf::Connector => activity.is_quiet(),
            UpdateOf::App | UpdateOf::TerminalService | UpdateOf::Browser => false,
        })
        .collect()
}

#[derive(Clone, Default)]
pub struct CheckSchedule(Arc<Mutex<Schedule>>);

#[derive(Default)]
struct Schedule {
    next_at_ms: Option<i64>,
    is_running: bool,
}

pub struct CheckClaim(Arc<Mutex<Schedule>>);

impl CheckSchedule {
    pub fn claim(&self, now_ms: i64) -> Option<CheckClaim> {
        let mut schedule = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_waiting = schedule
            .next_at_ms
            .is_some_and(|at| now_ms < at && at - now_ms <= CHECK_EVERY_MS);
        if schedule.is_running || is_waiting {
            return None;
        }
        schedule.is_running = true;
        schedule.next_at_ms = Some(now_ms.saturating_add(CHECK_EVERY_MS));
        Some(CheckClaim(self.0.clone()))
    }
}

impl Drop for CheckClaim {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_running = false;
    }
}

pub struct UpdatePreferences(StateStore);

impl UpdatePreferences {
    pub fn new(store: StateStore) -> Self {
        Self(store)
    }

    pub async fn get(&self) -> Result<UpdatePreference, StateError> {
        self.0.call(|db, _| stored(db)).await
    }

    pub async fn set(&self, is_automatic: bool) -> Result<UpdatePreference, StateError> {
        let preference = UpdatePreference { is_automatic };
        self.0
            .call(move |db, clock| {
                let now = clock.now_ms();
                let value = serde_json::to_string(&preference)?;
                let tx = db.transaction()?;
                if stored(&tx)? != preference {
                    tx.execute(
                        "INSERT INTO owner_settings_v1(key,value,updated_at_ms) VALUES(?1,?2,?3)
                         ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at_ms=excluded.updated_at_ms",
                        params![SETTING, value, now],
                    )?;
                    let changes: i64 = tx.query_row(
                        "SELECT COUNT(*) FROM owner_setting_changes_v1 WHERE setting=?1",
                        [SETTING],
                        |row| row.get(0),
                    )?;
                    tx.execute(
                        "INSERT INTO owner_setting_changes_v1(operation_id,setting,digest,changed_at_ms) VALUES(?1,?2,?3,?4)",
                        params![
                            format!("{SETTING}-{}", changes + 1),
                            SETTING,
                            hex::encode(Sha256::digest(value.as_bytes())),
                            now
                        ],
                    )?;
                }
                tx.commit()?;
                Ok(preference)
            })
            .await
    }
}

fn stored(db: &rusqlite::Connection) -> Result<UpdatePreference, StateError> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM owner_settings_v1 WHERE key=?1",
            [SETTING],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value
        .map(|value| serde_json::from_str(&value))
        .transpose()?
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [UpdateOf; 5] = [
        UpdateOf::App,
        UpdateOf::Agent,
        UpdateOf::Connector,
        UpdateOf::TerminalService,
        UpdateOf::Browser,
    ];

    fn pending(of: UpdateOf, id: &str, is_ready: bool) -> Pending {
        Pending {
            of,
            id: id.into(),
            is_ready,
        }
    }

    fn in_a_turn(agents: &[&str]) -> Activity {
        Activity {
            agents_in_a_turn: agents.iter().map(|agent| (*agent).to_owned()).collect(),
        }
    }

    fn ids(chosen: Vec<&Pending>) -> Vec<(UpdateOf, &str)> {
        chosen
            .into_iter()
            .map(|update| (update.of, update.id.as_str()))
            .collect()
    }

    #[test]
    fn only_ready_agent_and_connector_updates_apply_and_never_one_with_a_running_turn() {
        let agents = ["codex", "claude"];
        let mut answers = [0usize; 2];
        for of in KINDS {
            for is_ready in [false, true] {
                for running in [&[][..], &["codex"][..], &["claude"][..], &agents[..]] {
                    for is_automatic in [false, true] {
                        let id = if of == UpdateOf::Agent { "codex" } else { "x" };
                        let updates = [pending(of, id, is_ready)];
                        let activity = in_a_turn(running);

                        let chosen =
                            may_apply_now(UpdatePreference { is_automatic }, &updates, &activity);

                        let expected = is_automatic
                            && is_ready
                            && match of {
                                UpdateOf::Agent => !running.contains(&"codex"),
                                UpdateOf::Connector => running.is_empty(),
                                _ => false,
                            };
                        assert_eq!(
                            chosen.len(),
                            usize::from(expected),
                            "{of:?} ready={is_ready} running={running:?} automatic={is_automatic}"
                        );
                        answers[usize::from(expected)] += 1;
                    }
                }
            }
        }
        assert!(answers[0] > 0 && answers[1] > 0, "{answers:?}");
    }

    #[test]
    fn an_app_update_always_waits_for_the_owner_even_with_nothing_running() {
        let updates = [
            pending(UpdateOf::App, "goblins", true),
            pending(UpdateOf::Agent, "codex", true),
        ];

        let chosen = may_apply_now(
            UpdatePreference { is_automatic: true },
            &updates,
            &Activity::default(),
        );

        assert_eq!(ids(chosen), [(UpdateOf::Agent, "codex")]);
    }

    #[test]
    fn a_busy_agent_waits_while_an_idle_one_applies_in_the_listed_order() {
        let updates = [
            pending(UpdateOf::Agent, "pi-acp", true),
            pending(UpdateOf::Agent, "codex-acp", true),
            pending(UpdateOf::Agent, "claude-acp", true),
            pending(UpdateOf::Connector, "github", true),
        ];

        let chosen = may_apply_now(
            UpdatePreference { is_automatic: true },
            &updates,
            &in_a_turn(&["codex-acp"]),
        );

        assert_eq!(
            ids(chosen),
            [(UpdateOf::Agent, "pi-acp"), (UpdateOf::Agent, "claude-acp")]
        );
    }

    #[test]
    fn with_the_preference_off_nothing_applies_by_itself() {
        let updates = [pending(UpdateOf::Agent, "codex", true)];

        let chosen = may_apply_now(UpdatePreference::default(), &updates, &Activity::default());

        assert!(chosen.is_empty());
        assert!(!UpdatePreference::default().is_automatic);
    }

    #[test]
    fn the_first_check_is_due_at_once_and_the_next_six_hours_after_it_started() {
        let schedule = CheckSchedule::default();

        let first = schedule.claim(1_000);
        let early = schedule.claim(1_000 + CHECK_EVERY_MS - 1).is_some();
        drop(first);
        let after_it_ended = schedule.claim(1_000 + CHECK_EVERY_MS - 1).is_some();
        let due = schedule.claim(1_000 + CHECK_EVERY_MS);

        assert!(!early && !after_it_ended);
        assert!(due.is_some());
    }

    #[test]
    fn a_check_still_running_when_the_next_is_due_is_never_joined_by_a_second() {
        let schedule = CheckSchedule::default();
        let slow = schedule.claim(0);

        let while_running = schedule.claim(2 * CHECK_EVERY_MS).is_some();
        drop(slow);
        let afterwards = schedule.claim(2 * CHECK_EVERY_MS).is_some();

        assert!(!while_running);
        assert!(afterwards);
    }

    #[test]
    fn a_clock_moved_back_past_a_whole_interval_does_not_stop_the_checks() {
        let schedule = CheckSchedule::default();
        drop(schedule.claim(10 * CHECK_EVERY_MS));

        let moved_back = schedule.claim(CHECK_EVERY_MS).is_some();

        assert!(moved_back);
    }

    fn store() -> (tempfile::TempDir, StateStore) {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        (directory, store)
    }

    async fn changes(store: &StateStore) -> Vec<(String, String)> {
        store
            .call(|db, _| {
                let mut statement = db.prepare(
                    "SELECT operation_id,digest FROM owner_setting_changes_v1 WHERE setting=?1 ORDER BY changed_at_ms,operation_id",
                )?;
                let rows = statement
                    .query_map([SETTING], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
                Ok(rows)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_preference_is_off_until_the_owner_turns_it_on_and_survives_a_reopen() {
        let (directory, store) = store();
        let preferences = UpdatePreferences::new(store.clone());

        let before = preferences.get().await.unwrap();
        let on = preferences.set(true).await.unwrap();
        let reopened = UpdatePreferences::new(
            StateStore::open(directory.path().join("state.sqlite3")).unwrap(),
        )
        .get()
        .await
        .unwrap();

        assert!(!before.is_automatic);
        assert!(on.is_automatic);
        assert!(reopened.is_automatic);
    }

    #[tokio::test]
    async fn each_change_is_recorded_once_and_setting_the_same_value_records_nothing() {
        let (_directory, store) = store();
        let preferences = UpdatePreferences::new(store.clone());

        preferences.set(false).await.unwrap();
        preferences.set(true).await.unwrap();
        preferences.set(true).await.unwrap();
        let off = preferences.set(false).await.unwrap();

        let digest = |value: &str| hex::encode(Sha256::digest(value.as_bytes()));
        assert!(!off.is_automatic);
        assert_eq!(
            changes(&store).await,
            [
                (
                    "automatic_updates-1".to_owned(),
                    digest(r#"{"is_automatic":true}"#)
                ),
                (
                    "automatic_updates-2".to_owned(),
                    digest(r#"{"is_automatic":false}"#)
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_stored_value_this_build_cannot_read_is_an_error_and_not_a_silent_default() {
        let (_directory, store) = store();
        store
            .call(|db, _| {
                db.execute(
                    "INSERT INTO owner_settings_v1(key,value,updated_at_ms) VALUES(?1,?2,1)",
                    params![SETTING, r#"{"is_automatic":true,"agents":"all"}"#],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let refused = UpdatePreferences::new(store).get().await;

        assert!(refused.is_err(), "{refused:?}");
    }
}
