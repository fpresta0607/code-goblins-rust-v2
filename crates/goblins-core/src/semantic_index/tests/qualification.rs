use super::*;
use std::{fs, path::Path};

const CORPUS: &str = include_str!("../../../tests/fixtures/semantic-corpus.json");
const BASELINE: &str = "tests/fixtures/semantic-baseline.json";
const LATENCY_MARGIN_PERCENT: u64 = 25;

#[derive(Deserialize)]
struct Label<'a> {
    path: &'a str,
    body: &'a str,
    query: &'a str,
}

#[derive(Debug, Deserialize, Serialize)]
struct Measurement {
    model: String,
    model_digest: String,
    corpus_sha256: String,
    recall_at_10: f64,
    p90_us: u64,
}

fn recalled<'a>(expected: &str, ranked: impl Iterator<Item = &'a str>) -> bool {
    ranked.take(10).any(|path| path == expected)
}

fn p90(samples: &mut [u64]) -> u64 {
    samples.sort_unstable();
    samples[(9 * samples.len()).div_ceil(10) - 1]
}

fn record_or_check(path: &Path, measured: &Measurement) -> Result<()> {
    let previous: Option<Measurement> = serde_json::from_slice(&fs::read(path)?)?;
    let Some(record) = previous else {
        let json = serde_json::to_string_pretty(measured)?;
        fs::write(path, format!("{json}\n"))?;
        println!(
            "First measured run recorded in {}. Commit this baseline with the corpus.\n{json}",
            path.display()
        );
        return Ok(());
    };
    ensure!(
        record.model == measured.model
            && record.model_digest == measured.model_digest
            && record.corpus_sha256 == measured.corpus_sha256,
        "the recorded model or corpus differs from this run"
    );
    ensure!(
        measured.recall_at_10 + f64::EPSILON >= record.recall_at_10,
        "recall@10 fell below {}",
        record.recall_at_10
    );
    ensure!(
        measured.p90_us <= record.p90_us + record.p90_us * LATENCY_MARGIN_PERCENT / 100,
        "p90 exceeded {} us plus {LATENCY_MARGIN_PERCENT}%",
        record.p90_us
    );
    Ok(())
}

#[test]
fn each_query_has_one_distinct_committed_document() {
    let labels: Vec<Label> = serde_json::from_str(CORPUS).unwrap();
    let mut paths = BTreeSet::new();
    let mut queries = BTreeSet::new();

    for label in &labels {
        assert!(paths.insert(label.path));
        assert!(queries.insert(label.query));
        assert!(!label.query.is_empty() && !label.body.is_empty());
        assert_eq!(
            context::line_chunks(label.path, "blob", label.body).len(),
            1
        );
    }
    assert!(labels.len() > NEAREST);
    let baseline: Option<Measurement> =
        serde_json::from_slice(&fs::read(BASELINE).unwrap()).unwrap();
    if let Some(record) = baseline {
        assert_eq!(record.corpus_sha256, hash(CORPUS.as_bytes()));
        assert!(record.p90_us > 0);
        assert!(record.recall_at_10 > 0.0 && record.recall_at_10 <= 1.0);
    }
}

#[test]
fn recall_includes_the_tenth_hit_and_excludes_the_eleventh() {
    let ranked = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"];

    assert!(recalled("j", ranked.into_iter()));
    assert!(!recalled("k", ranked.into_iter()));
    assert!(!recalled("a", std::iter::empty()));
}

#[test]
fn p90_uses_the_nearest_rank_in_unsorted_samples() {
    assert_eq!(p90(&mut [11, 4, 3, 2, 1, 5, 6, 7, 8, 10, 9]), 10);
    assert_eq!(p90(&mut [10, 9, 8, 7, 6, 5, 4, 3, 2, 1]), 9);
}

#[test]
fn first_measurement_is_preserved_and_regressions_fail() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    fs::write(&path, "null").unwrap();
    let mut measurement = Measurement {
        model: "fixture".into(),
        model_digest: hash(b"model"),
        corpus_sha256: hash(b"corpus"),
        recall_at_10: 0.9,
        p90_us: 1000,
    };

    record_or_check(&path, &measurement).unwrap();
    let first = fs::read(&path).unwrap();
    measurement.p90_us = 1250;
    record_or_check(&path, &measurement).unwrap();
    measurement.p90_us = 1251;
    assert!(record_or_check(&path, &measurement).is_err());
    measurement.p90_us = 900;
    measurement.recall_at_10 = 0.89;
    assert!(record_or_check(&path, &measurement).is_err());
    measurement.recall_at_10 = 1.0;
    measurement.model_digest = hash(b"another model");
    assert!(record_or_check(&path, &measurement).is_err());
    assert_eq!(fs::read(&path).unwrap(), first);
}

#[tokio::test]
#[ignore = "requires GOBLINS_TEST_EMBEDDING=1 and Ollama and Redis 8"]
async fn live_semantic_recall_at_ten_and_p90_latency() {
    let labels: Vec<Label> = serde_json::from_str(CORPUS).unwrap();
    let files: Vec<_> = labels
        .iter()
        .map(|label| (label.path, label.body))
        .collect();
    let root = tempfile::tempdir().unwrap();
    let projects = live_projects(root.path(), &[("alpha", &files)]).await;
    let redis = projects.redis.as_ref().unwrap();
    let head = live_head(&projects, "alpha").await;
    let embedder = Embedder::configured().unwrap().unwrap();
    let mut latencies = Vec::new();
    let mut matched = 0;

    for label in &labels {
        let start = Instant::now();
        let semantic = hits(&projects.store, redis, "alpha", &head, label.query)
            .await
            .unwrap()
            .unwrap();
        let ranked = projects
            .repository_hits("alpha", &head, &semantic.code)
            .await
            .unwrap();
        latencies.push(u64::try_from(start.elapsed().as_micros()).unwrap());
        assert_eq!(ranked.len(), NEAREST);
        if recalled(label.path, ranked.iter().map(|hit| hit.path.as_str())) {
            matched += 1;
        } else {
            println!("Missed {} for {}", label.path, label.query);
        }
    }

    let measurement = Measurement {
        model: embedder.model,
        model_digest: embedder.digest,
        corpus_sha256: hash(CORPUS.as_bytes()),
        recall_at_10: f64::from(matched) / labels.len() as f64,
        p90_us: p90(&mut latencies),
    };
    println!(
        "{} queries, {measurement:?}, p90 margin {LATENCY_MARGIN_PERCENT}%",
        labels.len()
    );
    assert!(matched > 0);
    record_or_check(Path::new(BASELINE), &measurement).unwrap();
}
