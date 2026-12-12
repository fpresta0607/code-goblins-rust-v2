use goblins_core::{
    mobile::{MobileService, PairRequest},
    state::{Clock, StateStore},
};
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

struct TestClock(AtomicI64);
impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}
fn request() -> PairRequest {
    PairRequest {
        label: "Phone".into(),
        project_ids: vec!["alpha".into(), "beta".into()],
    }
}
#[tokio::test]
async fn pair_codes_are_single_use_tokens_are_hashed_and_revocation_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let mobile = MobileService::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    let ticket = mobile.issue(request()).await.unwrap();
    assert_eq!(ticket.device.status, "pending");
    let (a, b) = tokio::join!(
        mobile.redeem(ticket.code.clone()),
        mobile.redeem(ticket.code.clone())
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a.is_some(), b.is_some());
    let (device, token) = a.or(b).unwrap();
    assert!(device.permits("alpha"));
    assert!(!device.permits("gamma"));
    assert!(
        mobile
            .authenticate(ticket.code.clone())
            .await
            .unwrap()
            .is_none()
    );
    let connection = rusqlite::Connection::open(&db).unwrap();
    let (pair_hash, token_hash): (Option<String>, String) = connection
        .query_row(
            "SELECT pair_hash,token_hash FROM mobile_devices_v1 WHERE id=?1",
            [&device.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(pair_hash.is_none());
    assert_ne!(token_hash, token);
    assert_eq!(token_hash.len(), 64);
    drop(connection);
    drop(mobile);
    let mobile = MobileService::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    assert!(mobile.authenticate(token.clone()).await.unwrap().is_some());
    mobile.revoke(device.id.clone()).await.unwrap();
    assert!(mobile.authenticate(token).await.unwrap().is_none());
    assert_eq!(mobile.list().await.unwrap()[0].status, "revoked");
}
#[tokio::test]
async fn expiry_and_revocation_of_pending_tickets_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(1_000)));
    let mobile = MobileService::open(
        StateStore::open_with_clock(dir.path().join("db"), clock.clone()).unwrap(),
    )
    .await
    .unwrap();
    let expired = mobile.issue(request()).await.unwrap();
    clock
        .0
        .store(expired.device.expires_at_ms, Ordering::SeqCst);
    assert!(mobile.redeem(expired.code).await.unwrap().is_none());
    let revoked = mobile.issue(request()).await.unwrap();
    mobile.revoke(revoked.device.id).await.unwrap();
    assert!(mobile.redeem(revoked.code).await.unwrap().is_none());
    let ticket = mobile.issue(request()).await.unwrap();
    let (device, token) = mobile.redeem(ticket.code).await.unwrap().unwrap();
    clock.0.store(device.expires_at_ms, Ordering::SeqCst);
    assert!(mobile.authenticate(token).await.unwrap().is_none());
    assert!(
        mobile
            .issue(PairRequest {
                label: "Phone".into(),
                project_ids: vec![]
            })
            .await
            .is_err()
    );
}

#[tokio::test]
async fn portfolio_ceo_access_requires_explicit_grant() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mobile = MobileService::open(StateStore::open(&path).unwrap())
        .await
        .unwrap();
    let ordinary = mobile.issue(request()).await.unwrap();
    let elevated = mobile.issue_portfolio_ceo(request()).await.unwrap();
    assert!(!ordinary.device.portfolio_ceo);
    assert!(elevated.device.portfolio_ceo);
    assert_eq!(elevated.device.project_ids, ordinary.device.project_ids);
    let mut chat_only = request();
    chat_only.project_ids.clear();
    let chat_only = mobile.issue_portfolio_ceo(chat_only).await.unwrap();
    let (chat_device, _) = mobile.redeem(chat_only.code).await.unwrap().unwrap();
    assert!(chat_device.portfolio_ceo);
    assert!(chat_device.project_ids.is_empty());
    let mut reserved = request();
    reserved
        .project_ids
        .push(goblins_core::projects::CEO_HOME_ID.into());
    assert!(mobile.issue_portfolio_ceo(reserved).await.is_err());
    let (_, ordinary_token) = mobile.redeem(ordinary.code).await.unwrap().unwrap();
    let (device, elevated_token) = mobile.redeem(elevated.code).await.unwrap().unwrap();
    drop(mobile);
    let mobile = MobileService::open(StateStore::open(&path).unwrap())
        .await
        .unwrap();
    assert!(
        !mobile
            .authenticate(ordinary_token)
            .await
            .unwrap()
            .unwrap()
            .portfolio_ceo
    );
    assert!(
        mobile
            .authenticate(elevated_token.clone())
            .await
            .unwrap()
            .unwrap()
            .portfolio_ceo
    );
    mobile.revoke(device.id).await.unwrap();
    assert!(mobile.authenticate(elevated_token).await.unwrap().is_none());
}
