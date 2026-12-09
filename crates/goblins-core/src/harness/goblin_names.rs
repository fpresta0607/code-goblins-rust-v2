use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::OnceLock};

const RECENT_GOBLIN_MS: i64 = 24 * 60 * 60 * 1000;
const IN_PLAY: &str = "WITH in_play(chat_id) AS (SELECT chat_id FROM quest_chats_in_play_v1
    UNION ALL SELECT id FROM harness_chats WHERE json_extract(stored,'$.updated_at_ms')>?1
    UNION ALL SELECT chat_id FROM harness_turns
        WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled')
    UNION ALL SELECT turn.chat_id FROM harness_turns turn
        WHERE json_extract(turn.stored,'$.record.state')='failed'
          AND turn.ordinal=(SELECT MAX(later.ordinal) FROM harness_turns later WHERE later.chat_id=turn.chat_id)
    UNION ALL SELECT chat_id FROM harness_takeovers
        WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled')
    UNION ALL SELECT chat_id FROM harness_message_queue_v1
        WHERE json_extract(stored,'$.record.state')='pending')";
const HELD_NAMES: &str = "SELECT DISTINCT json_extract(chat.stored,'$.name') FROM harness_chats chat
    WHERE chat.id IN (SELECT chat_id FROM in_play) AND json_extract(chat.stored,'$.name') IS NOT NULL";
const ROSTER: &str =
    "SELECT chat.id,json_extract(chat.stored,'$.name'),chat.id IN (SELECT chat_id FROM in_play)
    FROM harness_chats chat ORDER BY json_extract(chat.stored,'$.created_at_ms'),chat.id";
pub fn goblin_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        serde_json::from_str(include_str!("../../catalog/goblin-names.json"))
            .expect("the embedded goblin names parse")
    })
}

pub fn choose_goblin_name<'a>(names: &'a [String], id: &str, held: &BTreeSet<String>) -> &'a str {
    let digest = Sha256::digest(id.as_bytes());
    let position = u64::from_be_bytes(std::array::from_fn(|index| digest[index]));
    let first = (position % names.len() as u64) as usize;
    (0..names.len())
        .map(|offset| names[(first + offset) % names.len()].as_str())
        .find(|name| !held.contains(*name))
        .unwrap_or(names[first].as_str())
}

struct RosterEntry {
    chat_id: String,
    name: Option<String>,
    is_in_play: bool,
}

fn has_table(db: &Connection, table: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |row| row.get(0),
    )
}

fn held_names(db: &Connection, now_ms: i64) -> rusqlite::Result<BTreeSet<String>> {
    let mut statement = db.prepare(&format!("{IN_PLAY} {HELD_NAMES}"))?;
    statement
        .query_map([now_ms - RECENT_GOBLIN_MS], |row| row.get(0))?
        .collect()
}

fn roster(db: &Connection, now_ms: i64) -> rusqlite::Result<Vec<RosterEntry>> {
    let mut statement = db.prepare(&format!("{IN_PLAY} {ROSTER}"))?;
    statement
        .query_map([now_ms - RECENT_GOBLIN_MS], |row| {
            Ok(RosterEntry {
                chat_id: row.get(0)?,
                name: row.get(1)?,
                is_in_play: row.get(2)?,
            })
        })?
        .collect()
}

fn ceo_chats(db: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    let mut chats = BTreeSet::new();
    for table in ["portfolio_ceo_v1", "portfolio_ceo_history_v1"] {
        if has_table(db, table)? {
            let mut statement = db.prepare(&format!("SELECT chat_id FROM {table}"))?;
            for chat in statement.query_map([], |row| row.get::<_, String>(0))? {
                chats.insert(chat?);
            }
        }
    }
    Ok(chats)
}

pub(super) fn name_for_new_goblin(
    db: &Connection,
    id: &str,
    now_ms: i64,
) -> rusqlite::Result<String> {
    let held = held_names(db, now_ms)?;
    Ok(choose_goblin_name(goblin_names(), id, &held).to_owned())
}

pub(super) fn name_existing_goblins(db: &Connection, now_ms: i64) -> rusqlite::Result<()> {
    let ceos = ceo_chats(db)?;
    let roster = roster(db, now_ms)?;
    let mut held: BTreeSet<String> = roster
        .iter()
        .filter(|entry| entry.is_in_play)
        .filter_map(|entry| entry.name.clone())
        .collect();
    for entry in roster
        .iter()
        .filter(|entry| entry.name.is_none() && !ceos.contains(&entry.chat_id))
    {
        let name = choose_goblin_name(goblin_names(), &entry.chat_id, &held).to_owned();
        db.execute(
            "UPDATE harness_chats SET stored=json_set(stored,'$.name',?2) WHERE id=?1",
            params![entry.chat_id, name],
        )?;
        if entry.is_in_play {
            held.insert(name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(count: usize) -> impl Iterator<Item = String> {
        (0..count).map(|number| format!("goblin-{number}"))
    }

    fn position(names: &[String], name: &str) -> usize {
        names
            .iter()
            .position(|candidate| candidate == name)
            .unwrap()
    }

    #[test]
    fn the_catalog_is_distinct_single_words_with_a_capital_first_letter() {
        let names = goblin_names();
        let distinct: BTreeSet<_> = names.iter().map(|name| name.to_lowercase()).collect();

        assert!(names.len() >= 64);
        assert_eq!(distinct.len(), names.len());
        for name in names {
            assert!(
                name.chars().all(|letter| letter.is_ascii_alphabetic()),
                "{name}"
            );
            assert!(
                name.starts_with(|letter: char| letter.is_ascii_uppercase()),
                "{name}"
            );
        }
    }

    #[test]
    fn the_same_id_and_held_names_give_the_same_name_in_every_process() {
        let names = goblin_names();
        let held: BTreeSet<String> = names.iter().step_by(3).cloned().collect();

        for id in ids(2_000) {
            let name = choose_goblin_name(names, &id, &held);
            assert_eq!(choose_goblin_name(names, &id, &held), name);
            assert!(!held.contains(name));
        }
        for (id, expected) in [
            ("goblin-0", "Don"),
            ("goblin-1", "Knox"),
            ("chat-one", "Ethel"),
            ("pip-chat", "Clyde"),
        ] {
            assert_eq!(choose_goblin_name(names, id, &BTreeSet::new()), expected);
        }
    }

    #[test]
    fn first_choices_spread_across_the_whole_list() {
        let names = goblin_names();
        let first: BTreeSet<&str> = ids(names.len() * 10)
            .map(|id| choose_goblin_name(names, &id, &BTreeSet::new()))
            .collect();

        assert!(
            first.len() * 100 >= names.len() * 95,
            "{} of {}",
            first.len(),
            names.len()
        );
    }

    #[test]
    fn goblins_in_play_get_distinct_names_until_the_list_is_used_up() {
        let names = goblin_names();
        let mut held = BTreeSet::new();

        for id in ids(names.len()) {
            let name = choose_goblin_name(names, &id, &held).to_owned();
            assert!(
                !held.contains(&name),
                "{id} was given {name}, which is held"
            );
            held.insert(name);
        }

        assert_eq!(held.len(), names.len());
    }

    #[test]
    fn a_held_name_passes_the_goblin_to_the_next_name_in_the_list() {
        let names = goblin_names();
        for id in ids(500) {
            let first = choose_goblin_name(names, &id, &BTreeSet::new());
            let held = BTreeSet::from([first.to_owned()]);

            let next = choose_goblin_name(names, &id, &held);

            assert_eq!(
                position(names, next),
                (position(names, first) + 1) % names.len()
            );
        }
    }

    #[test]
    fn when_every_name_is_held_a_goblin_takes_the_first_name_its_id_points_to() {
        let names = goblin_names();
        let everyone: BTreeSet<String> = names.iter().cloned().collect();

        for id in ids(500) {
            assert_eq!(
                choose_goblin_name(names, &id, &everyone),
                choose_goblin_name(names, &id, &BTreeSet::new())
            );
        }
    }

    const EVERY_QUEST_SCANNED: &str = "SELECT DISTINCT json_extract(step.value,'$.chat_id')
        FROM autonomous_tasks_v1 task,json_each(task.stored,'$.record.steps') step
        WHERE json_extract(task.stored,'$.record.state')<>'cancelled'
          AND json_extract(task.stored,'$.record.cleanup')<>'removed'
          AND json_extract(step.value,'$.chat_id') IS NOT NULL";
    const UPSERT: &str = "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET stored=excluded.stored";
    const SET_STATE: &str =
        "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state',?2) WHERE id=?1";
    const SET_CLEANUP: &str =
        "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.cleanup',?2) WHERE id=?1";
    const SET_UPDATED: &str = "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.updated_at_ms',?2) WHERE id=?1";
    const DELETE: &str = "DELETE FROM autonomous_tasks_v1 WHERE id=?1 AND ?2 IS NOT NULL";

    fn chat_ids(db: &Connection, query: &str) -> BTreeSet<String> {
        db.prepare(query)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn quest(state: &str, cleanup: Option<&str>, chats: &[Option<&str>]) -> String {
        let steps: Vec<serde_json::Value> = chats
            .iter()
            .map(|chat| serde_json::json!({"kind": "implement", "chat_id": chat}))
            .collect();
        let mut record = serde_json::json!({
            "project_id": "alpha", "state": state, "updated_at_ms": 1, "steps": steps
        });
        if let Some(cleanup) = cleanup {
            record["cleanup"] = cleanup.into();
        }
        serde_json::json!({ "record": record }).to_string()
    }

    #[test]
    fn the_quest_chats_kept_in_play_are_the_ones_a_scan_of_every_quest_finds() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.sqlite3");
        drop(crate::state::StateStore::open(&path).unwrap());
        let db = Connection::open(&path).unwrap();
        let (one, two, three, four, five) = (
            Some("one"),
            Some("two"),
            Some("three"),
            Some("four"),
            Some("five"),
        );
        let writes: [(&str, &str, String, &[&str]); 12] = [
            (
                UPSERT,
                "a",
                quest("implementing", Some("retained"), &[one, None, two, one]),
                &["one", "two"],
            ),
            (
                UPSERT,
                "b",
                quest("ready", Some("retained"), &[two, three]),
                &["one", "three", "two"],
            ),
            (
                UPSERT,
                "c",
                quest("ready", None, &[four]),
                &["one", "three", "two"],
            ),
            (
                UPSERT,
                "a",
                quest("reviewing", Some("retained"), &[one, None, two, one, five]),
                &["five", "one", "three", "two"],
            ),
            (SET_STATE, "b", "cancelled".into(), &["five", "one", "two"]),
            (SET_CLEANUP, "a", "removed".into(), &[]),
            (SET_STATE, "b", "ready".into(), &["three", "two"]),
            (
                SET_CLEANUP,
                "c",
                "retained".into(),
                &["four", "three", "two"],
            ),
            (SET_UPDATED, "c", "9".into(), &["four", "three", "two"]),
            (DELETE, "b", String::new(), &["four"]),
            (
                UPSERT,
                "d",
                r#"{"record":{"project_id":"alpha","state":"ready","cleanup":"retained","updated_at_ms":1}}"#.into(),
                &["four"],
            ),
            (DELETE, "c", String::new(), &[]),
        ];

        for (write, quest_id, value, expected) in writes {
            db.execute(write, params![quest_id, value]).unwrap();

            let kept = chat_ids(&db, "SELECT chat_id FROM quest_chats_in_play_v1");
            assert_eq!(
                kept,
                chat_ids(&db, EVERY_QUEST_SCANNED),
                "{write} {quest_id}"
            );
            assert_eq!(
                kept,
                expected
                    .iter()
                    .map(|chat| chat.to_string())
                    .collect::<BTreeSet<String>>(),
                "{write} {quest_id}"
            );
        }
    }

    #[test]
    fn a_short_list_wraps_from_its_end_to_its_start() {
        let names: Vec<String> = ["Ada", "Bo", "Cal"].map(String::from).into();
        let id = ids(100)
            .find(|id| choose_goblin_name(&names, id, &BTreeSet::new()) == "Cal")
            .unwrap();
        let held = BTreeSet::from(["Cal".to_owned()]);

        assert_eq!(choose_goblin_name(&names, &id, &held), "Ada");
    }
}
