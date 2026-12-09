use goblins_core::{
    mobile::MobileService,
    phone_devices::{
        PAIRING_CODE_LENGTH, PAIRING_CODE_SYMBOLS, PAIRING_SELECTOR_LENGTH, PairedPhone, Pairing,
        PhoneDevices, PhoneStatus,
    },
    state::{Clock, StateStore},
};
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};
use tempfile::TempDir;

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;

struct TestClock(AtomicI64);
impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Fixture {
    directory: TempDir,
    clock: Arc<TestClock>,
    phones: PhoneDevices,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let clock = Arc::new(TestClock(AtomicI64::new(1_000_000)));
        let store =
            StateStore::open_with_clock(directory.path().join("state.sqlite3"), clock.clone())
                .unwrap();
        Self {
            directory,
            clock,
            phones: PhoneDevices::new(store),
        }
    }

    fn advance(&self, by_ms: i64) {
        self.clock.0.fetch_add(by_ms, Ordering::SeqCst);
    }

    async fn status(&self, id: &str) -> PhoneStatus {
        self.phones
            .list()
            .await
            .unwrap()
            .into_iter()
            .find(|device| device.id == id)
            .unwrap()
            .status
    }

    fn stored(&self, id: &str, column: &str) -> rusqlite::types::Value {
        rusqlite::Connection::open(self.directory.path().join("state.sqlite3"))
            .unwrap()
            .query_row(
                &format!("SELECT {column} FROM mobile_devices_v1 WHERE id=?1"),
                [id],
                |row| row.get(0),
            )
            .unwrap()
    }

    async fn pair(&self, code: &str) -> Option<PairedPhone> {
        match self.phones.pair(code.to_owned()).await.unwrap() {
            Pairing::Paired(paired) => Some(paired),
            Pairing::Refused | Pairing::Slowed { .. } => None,
        }
    }
}

fn other_symbol(symbol: u8) -> char {
    char::from(
        *PAIRING_CODE_SYMBOLS
            .iter()
            .find(|candidate| **candidate != symbol)
            .unwrap(),
    )
}

fn junk(code: &str) -> String {
    format!("{}{}", other_symbol(code.as_bytes()[0]), &code[1..])
}

fn wrong_remainder(code: &str) -> String {
    let last = PAIRING_CODE_LENGTH - 1;
    format!("{}{}", &code[..last], other_symbol(code.as_bytes()[last]))
}

#[tokio::test]
async fn pairing_codes_are_sixty_bits_of_crockford_base32() {
    let f = Fixture::new();
    let mut codes = BTreeSet::new();
    let mut leading = BTreeSet::new();
    let mut every = BTreeSet::new();
    for _ in 0..600 {
        let code = f.phones.issue("Phone".into()).await.unwrap().code;
        leading.insert(code.as_bytes()[0]);
        every.extend(code.bytes());
        assert_eq!(code.len(), PAIRING_CODE_LENGTH, "{code}");
        assert!(
            code.bytes().all(|b| PAIRING_CODE_SYMBOLS.contains(&b)),
            "{code}"
        );
        codes.insert(code);
    }
    let issued = f.phones.issue("Phone".into()).await.unwrap();
    let typed = format!(
        "{}-{} {}",
        &issued.code[..4],
        &issued.code[4..8],
        &issued.code[8..]
    )
    .to_lowercase()
    .replace('0', "o")
    .replace('1', "l");
    let paired = f.pair(&typed).await;
    let stored: Vec<u8> = std::fs::read_dir(f.directory.path())
        .unwrap()
        .flat_map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect();

    assert_eq!(PAIRING_CODE_SYMBOLS.len(), 32);
    assert_eq!(PAIRING_CODE_LENGTH * 5, 60);
    assert_eq!(PAIRING_SELECTOR_LENGTH * 5, 20);
    assert_eq!(codes.len(), 600);
    assert_eq!(leading.len(), 32);
    assert_eq!(every.len(), 32);
    assert!(paired.is_some());
    assert!(
        !stored
            .windows(issued.code.len())
            .any(|window| window == issued.code.as_bytes())
    );
}

#[tokio::test]
async fn a_code_works_once_within_ten_minutes() {
    let f = Fixture::new();
    let issued = f.phones.issue("Phone".into()).await.unwrap();
    f.advance(10 * MINUTE_MS - 1);

    let (first, second) = tokio::join!(f.pair(&issued.code), f.pair(&issued.code));
    let replayed = f.pair(&issued.code).await;
    let late = f.phones.issue("Phone".into()).await.unwrap();
    f.advance(10 * MINUTE_MS);
    let expired = f.pair(&late.code).await;

    assert_ne!(first.is_some(), second.is_some());
    let paired = first.or(second).unwrap();
    assert_eq!(paired.device.status, PhoneStatus::Paired);
    assert_eq!(paired.device.id, issued.device.id);
    assert!(replayed.is_none());
    assert!(expired.is_none());
    assert_eq!(f.status(&late.device.id).await, PhoneStatus::Expired);
}

#[tokio::test]
async fn five_wrong_codes_void_the_code_and_a_new_one_works() {
    let f = Fixture::new();
    let survives = f.phones.issue("Phone".into()).await.unwrap();
    for _ in 0..4 {
        assert!(f.pair(&wrong_remainder(&survives.code)).await.is_none());
    }
    let after_four = f.pair(&survives.code).await;
    let voided = f.phones.issue("Phone".into()).await.unwrap();
    for _ in 0..5 {
        assert!(f.pair(&wrong_remainder(&voided.code)).await.is_none());
    }
    let after_five = f.pair(&voided.code).await;
    let fresh = f.phones.issue("Phone".into()).await.unwrap();
    let new_one = f.pair(&fresh.code).await;

    assert!(after_four.is_some());
    assert!(after_five.is_none());
    assert_eq!(f.status(&voided.device.id).await, PhoneStatus::Expired);
    assert!(new_one.is_some());
}

#[tokio::test]
async fn junk_with_another_selector_never_touches_the_live_code() {
    let f = Fixture::new();
    let issued = f.phones.issue("Phone".into()).await.unwrap();

    let mut answers = Vec::new();
    for _ in 0..30 {
        answers.push(f.phones.pair(junk(&issued.code)).await.unwrap());
    }
    let failures = f.stored(&issued.device.id, "failures");
    let status_after_junk = f.status(&issued.device.id).await;
    let paired = f.pair(&issued.code).await;

    assert!(
        answers[..20]
            .iter()
            .all(|answer| matches!(answer, Pairing::Refused))
    );
    assert!(answers[20..].iter().all(|answer| matches!(
        answer,
        Pairing::Slowed { retry_after_ms } if *retry_after_ms == 10 * MINUTE_MS
    )));
    assert_eq!(failures, rusqlite::types::Value::Integer(0));
    assert_eq!(status_after_junk, PhoneStatus::Pending);
    assert!(paired.is_some());
}

#[tokio::test]
async fn twenty_blind_failures_in_ten_minutes_slow_pairing_and_void_nothing() {
    let f = Fixture::new();
    let first = f.phones.issue("Phone".into()).await.unwrap();
    for _ in 0..20 {
        f.advance(MINUTE_MS / 4);
        assert!(matches!(
            f.phones.pair(junk(&first.code)).await.unwrap(),
            Pairing::Refused
        ));
    }
    let slowed = f.phones.pair(junk(&first.code)).await.unwrap();
    f.advance(10 * MINUTE_MS - 5 * MINUTE_MS + MINUTE_MS / 4);
    let the_oldest_aged_out = f.phones.pair(junk(&first.code)).await.unwrap();
    let issued_after = f.phones.issue("Phone".into()).await.unwrap();
    let still_works = f.pair(&issued_after.code).await;

    assert!(matches!(
        slowed,
        Pairing::Slowed { retry_after_ms } if retry_after_ms == 10 * MINUTE_MS - 5 * MINUTE_MS + MINUTE_MS / 4
    ));
    assert!(matches!(the_oldest_aged_out, Pairing::Refused));
    assert!(still_works.is_some());
}

#[tokio::test]
async fn a_phone_needs_its_cookie_and_its_key_and_expires_idle_or_old() {
    let f = Fixture::new();
    let first = f.phones.issue("First".into()).await.unwrap();
    let first = f.pair(&first.code).await.unwrap();
    let second = f.phones.issue("Second".into()).await.unwrap();
    let second = f.pair(&second.code).await.unwrap();

    let both = f
        .phones
        .authenticate(&first.cookie, &first.key)
        .await
        .unwrap();
    let crossed = f
        .phones
        .authenticate(&first.cookie, &second.key)
        .await
        .unwrap();
    let swapped = f
        .phones
        .authenticate(&first.key, &first.cookie)
        .await
        .unwrap();
    f.advance(7 * DAY_MS - 1);
    let still_active = f
        .phones
        .authenticate(&first.cookie, &first.key)
        .await
        .unwrap();
    f.advance(1);
    let second_idle = f
        .phones
        .authenticate(&second.cookie, &second.key)
        .await
        .unwrap();
    let mut kept_in_use = Vec::new();
    for _ in 0..3 {
        f.advance(6 * DAY_MS);
        kept_in_use.push(
            f.phones
                .authenticate(&first.cookie, &first.key)
                .await
                .unwrap(),
        );
    }
    f.advance(5 * DAY_MS - MINUTE_MS);
    let near_the_end = f
        .phones
        .authenticate(&first.cookie, &first.key)
        .await
        .unwrap();
    f.advance(MINUTE_MS);
    let first_old = f
        .phones
        .authenticate(&first.cookie, &first.key)
        .await
        .unwrap();

    assert_eq!(both.unwrap().id, first.device.id);
    assert!(crossed.is_none());
    assert!(swapped.is_none());
    assert!(still_active.is_some());
    assert!(second_idle.is_none());
    assert_eq!(f.status(&second.device.id).await, PhoneStatus::Expired);
    assert!(kept_in_use.iter().all(Option::is_some));
    assert!(near_the_end.is_some());
    assert!(first_old.is_none());
}

#[tokio::test]
async fn a_revoked_phone_is_refused_and_an_owner_phone_is_not_a_project_device() {
    let f = Fixture::new();
    let issued = f.phones.issue("Phone".into()).await.unwrap();
    let paired = f.pair(&issued.code).await.unwrap();
    let legacy = MobileService::open(
        StateStore::open_with_clock(f.directory.path().join("state.sqlite3"), f.clock.clone())
            .unwrap(),
    )
    .await
    .unwrap();

    let as_project_device = legacy.authenticate(paired.cookie.clone()).await.unwrap();
    let legacy_list = legacy.list().await.unwrap();
    let revoked = f.phones.revoke(paired.device.id.clone()).await.unwrap();
    let after = f
        .phones
        .authenticate(&paired.cookie, &paired.key)
        .await
        .unwrap();
    let unknown = f.phones.revoke("unknown".into()).await.unwrap();

    assert!(as_project_device.is_none());
    assert!(legacy_list.is_empty());
    assert_eq!(revoked.unwrap().status, PhoneStatus::Revoked);
    assert!(after.is_none());
    assert!(unknown.is_none());
}

#[tokio::test]
async fn a_voided_or_used_code_keeps_neither_its_hash_nor_its_selector() {
    let f = Fixture::new();
    let voided = f.phones.issue("Phone".into()).await.unwrap();
    for _ in 0..5 {
        assert!(f.pair(&wrong_remainder(&voided.code)).await.is_none());
    }
    let used = f.phones.issue("Phone".into()).await.unwrap();
    assert!(f.pair(&used.code).await.is_some());
    let replaced = f.phones.issue("Phone".into()).await.unwrap();
    let live = f.phones.issue("Phone".into()).await.unwrap();

    let cleared: Vec<_> = [&voided, &used, &replaced]
        .iter()
        .map(|issued| {
            (
                f.stored(&issued.device.id, "pair_hash"),
                f.stored(&issued.device.id, "pair_selector"),
            )
        })
        .collect();
    let kept = (
        f.stored(&live.device.id, "pair_hash"),
        f.stored(&live.device.id, "pair_selector"),
    );

    for (hash, selector) in cleared {
        assert_eq!(hash, rusqlite::types::Value::Null);
        assert_eq!(selector, rusqlite::types::Value::Null);
    }
    assert!(matches!(kept.0, rusqlite::types::Value::Text(_)));
    assert!(matches!(kept.1, rusqlite::types::Value::Text(_)));
    assert_eq!(f.status(&voided.device.id).await, PhoneStatus::Expired);
    assert_eq!(f.status(&replaced.device.id).await, PhoneStatus::Expired);
    assert_eq!(f.status(&used.device.id).await, PhoneStatus::Paired);
    assert_eq!(f.status(&live.device.id).await, PhoneStatus::Pending);
}

#[tokio::test]
async fn a_state_written_before_the_selector_gains_it_when_opened() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.sqlite3");
    drop(StateStore::open(&path).unwrap());
    let db = rusqlite::Connection::open(&path).unwrap();
    let columns: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info('mobile_devices_v1')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    db.execute_batch("DROP INDEX mobile_devices_pair_selector_v1;")
        .unwrap();
    for column in ["pair_selector", "voided_at_ms"] {
        if columns.iter().any(|name| name == column) {
            db.execute_batch(&format!(
                "ALTER TABLE mobile_devices_v1 DROP COLUMN {column};"
            ))
            .unwrap();
        }
    }
    db.execute_batch("UPDATE mobile_schema SET version=2;")
        .unwrap();
    drop(db);

    let phones = PhoneDevices::new(StateStore::open(&path).unwrap());
    let issued = phones.issue("Phone".into()).await;
    let paired = match issued {
        Ok(issued) => Some(phones.pair(issued.code).await),
        Err(_) => None,
    };

    assert!(
        matches!(paired, Some(Ok(Pairing::Paired(_)))),
        "{paired:?}"
    );
}
