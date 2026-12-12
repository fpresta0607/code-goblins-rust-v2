use super::*;
use goblins_core::decision_model::{GhFuture, GhReader};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Notify;

#[derive(Default)]
struct GatedGh {
    calls: AtomicUsize,
    entered: Notify,
    released: Notify,
}

impl GhReader for GatedGh {
    fn read<'a>(&'a self, _cwd: &'a Path, args: Vec<String>) -> GhFuture<'a> {
        Box::pin(async move {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                self.entered.notify_one();
                self.released.notified().await;
            }
            Ok(match args[3].as_str() {
                "user" => b"octo-owner\n".to_vec(),
                _ => br#"[{"repositoryName":"octo-owner/site","unitType":"Minutes","quantity":5,"netAmount":0.5}]"#.to_vec(),
            })
        })
    }
}

#[tokio::test]
async fn two_readers_of_the_same_month_share_one_read_of_github() {
    let gh = Arc::new(GatedGh::default());
    let fixture = Fixture::with(|config| config.gh = gh.clone()).await;
    let service = fixture.service.clone();
    let first = tokio::spawn({
        let service = service.clone();
        async move { service.actions_usage("1970-01", true).await }
    });
    gh.entered.notified().await;
    let second = tokio::spawn(async move { service.actions_usage("1970-01", true).await });

    gh.released.notify_one();
    let (first, second) = (
        first.await.unwrap().unwrap(),
        second.await.unwrap().unwrap(),
    );

    assert_eq!(gh.calls.load(Ordering::SeqCst), 2);
    assert_eq!(first, second);
    assert_eq!(
        first.usage.map(|usage| usage.repositories[0].minutes),
        Some(5.0)
    );
}
