use super::*;

const QUERY: &str = "cache";

async fn corpus(root: &std::path::Path) -> std::sync::Arc<ProjectService> {
    let files: Vec<_> = (0..=NEAREST)
        .map(|count| {
            (
                format!("chapter-{count:02}.txt"),
                format!(
                    "{}\n{}",
                    "cache ".repeat(count),
                    "garden ".repeat(NEAREST + 1 - count)
                ),
            )
        })
        .collect();
    let documents: Vec<_> = files
        .iter()
        .map(|(path, body)| (path.as_str(), body.as_str()))
        .collect();
    indexed_projects(root, &[("alpha", &documents)]).await
}

#[tokio::test]
async fn sqlite_alone_returns_exact_provenance_for_every_hit() {
    let root = tempfile::tempdir().unwrap();
    let projects = corpus(root.path()).await;
    let head = live_head(&projects, "alpha").await;

    let result = projects
        .search_repository_index("alpha", QUERY)
        .await
        .unwrap();

    assert!(!result.stale);
    assert_provenance(&result.hits, &head);
}

fn assert_provenance(hits: &[RepositoryHit], head: &str) {
    assert_eq!(hits.len(), NEAREST);
    for (hit, count) in hits.iter().zip((1..=NEAREST).rev()) {
        assert_eq!(hit.project_id, "alpha");
        assert_eq!(hit.path, format!("chapter-{count:02}.txt"));
        assert_eq!(hit.commit, head);
        assert_eq!((hit.start_line, hit.end_line), (1, 2));
    }
}

fn term_counts(text: &str) -> [f32; 8] {
    let mut counts = [0.0; 8];
    for word in text.split_whitespace() {
        counts[usize::from(word != QUERY)] += 1.0;
    }
    counts
}

#[tokio::test]
#[ignore = "requires GOBLINS_TEST_REDIS8=1 and Redis 8"]
async fn live_redis_and_sqlite_return_identical_ranked_hits_with_provenance() {
    assert_eq!(std::env::var("GOBLINS_TEST_REDIS8").as_deref(), Ok("1"));
    let root = tempfile::tempdir().unwrap();
    let projects = corpus(root.path()).await;
    let redis = projects.redis.as_ref().unwrap();
    let head = live_head(&projects, "alpha").await;
    let model = hash(b"term counts");
    let index = Index::new(&hash(Uuid::new_v4().as_bytes()), &model, 8);
    index
        .ensure(redis, &projects.store, &model, 8)
        .await
        .unwrap();
    let scope = hash(head.as_bytes());
    let chunks = projects
        .store
        .call(|db, _| {
            let mut statement = db.prepare(
                "SELECT chunk_id,body FROM repository_chunks_v1 WHERE project_id='alpha'",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<Vec<(String, String)>>>()?)
        })
        .await
        .unwrap();
    for (id, body) in &chunks {
        index
            .put(redis, &scope, id, &term_counts(body))
            .await
            .unwrap();
    }

    let ids = index
        .nearest(redis, &scope, &term_counts(QUERY))
        .await
        .unwrap();
    let ranked = projects
        .repository_hits("alpha", &head, &ids)
        .await
        .unwrap();
    let sqlite = projects
        .search_repository_index("alpha", QUERY)
        .await
        .unwrap();
    drop_index(redis, &index).await;

    assert_eq!(chunks.len(), NEAREST + 1);
    assert_eq!(ids.len(), NEAREST);
    assert_provenance(&ranked, &head);
    assert_eq!(
        serde_json::to_value(ranked).unwrap(),
        serde_json::to_value(sqlite.hits).unwrap()
    );
}
