use goblins_core::{
    mobile::MobileService,
    phone_devices::{PAIRING_CODE_LENGTH, PAIRING_CODE_SYMBOLS, PhoneDevices, PhoneStatus},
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
}

fn wrong(code: &str) -> String {
    let first = code.as_bytes()[0];
    let other = PAIRING_CODE_SYMBOLS
        .iter()
        .find(|symbol| **symbol != first)
        .unwrap();
    format!("{}{}", char::from(*other), &code[1..])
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
    let paired = f.phones.pair(typed).await.unwrap();
    let stored: Vec<u8> = std::fs::read_dir(f.directory.path())
        .unwrap()
        .flat_map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect();

    assert_eq!(PAIRING_CODE_SYMBOLS.len(), 32);
    assert_eq!(PAIRING_CODE_LENGTH * 5, 60);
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

    let (first, second) = tokio::join!(
        f.phones.pair(issued.code.clone()),
        f.phones.pair(issued.code.clone())
    );
    let replayed = f.phones.pair(issued.code.clone()).await.unwrap();
    let late = f.phones.issue("Phone".into()).await.unwrap();
    f.advance(10 * MINUTE_MS);
    let expired = f.phones.pair(late.code.clone()).await.unwrap();

    let (first, second) = (first.unwrap(), second.unwrap());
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
        assert!(
            f.phones
                .pair(wrong(&survives.code))
                .await
                .unwrap()
                .is_none()
        );
    }
    let after_four = f.phones.pair(survives.code.clone()).await.unwrap();
    let voided = f.phones.issue("Phone".into()).await.unwrap();
    for _ in 0..5 {
        assert!(f.phones.pair(wrong(&voided.code)).await.unwrap().is_none());
    }
    let after_five = f.phones.pair(voided.code.clone()).await.unwrap();
    let fresh = f.phones.issue("Phone".into()).await.unwrap();
    let new_one = f.phones.pair(fresh.code.clone()).await.unwrap();

    assert!(after_four.is_some());
    assert!(after_five.is_none());
    assert_eq!(f.status(&voided.device.id).await, PhoneStatus::Expired);
    assert!(new_one.is_some());
}

#[tokio::test]
async fn twenty_failed_pairings_in_ten_minutes_void_every_pending_code() {
    let f = Fixture::new();
    for _ in 0..4 {
        let code = f.phones.issue("Phone".into()).await.unwrap().code;
        for _ in 0..4 {
            assert!(f.phones.pair(wrong(&code)).await.unwrap().is_none());
        }
    }
    let last = f.phones.issue("Phone".into()).await.unwrap();
    for _ in 0..3 {
        assert!(f.phones.pair(wrong(&last.code)).await.unwrap().is_none());
    }
    let after_nineteen = f.status(&last.device.id).await;
    assert!(f.phones.pair(wrong(&last.code)).await.unwrap().is_none());
    let after_twenty = f.status(&last.device.id).await;
    let refused = f.phones.pair(last.code.clone()).await.unwrap();
    let issued_after = f.phones.issue("Phone".into()).await.unwrap();
    let works = f.phones.pair(issued_after.code.clone()).await.unwrap();
    f.advance(10 * MINUTE_MS);
    let calm = f.phones.issue("Phone".into()).await.unwrap();
    assert!(f.phones.pair(wrong(&calm.code)).await.unwrap().is_none());
    let after_the_window = f.status(&calm.device.id).await;

    assert_eq!(after_nineteen, PhoneStatus::Pending);
    assert_eq!(after_twenty, PhoneStatus::Expired);
    assert!(refused.is_none());
    assert!(works.is_some());
    assert_eq!(after_the_window, PhoneStatus::Pending);
}

#[tokio::test]
async fn a_phone_needs_its_cookie_and_its_key_and_expires_idle_or_old() {
    let f = Fixture::new();
    let first = f.phones.issue("First".into()).await.unwrap();
    let first = f.phones.pair(first.code).await.unwrap().unwrap();
    let second = f.phones.issue("Second".into()).await.unwrap();
    let second = f.phones.pair(second.code).await.unwrap().unwrap();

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
    let paired = f.phones.pair(issued.code).await.unwrap().unwrap();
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
