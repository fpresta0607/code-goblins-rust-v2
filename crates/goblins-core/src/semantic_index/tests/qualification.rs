use super::*;

const CORPUS: &str = include_str!("../../../tests/fixtures/semantic-corpus.json");
const FIRST: &str = include_str!("../../../tests/fixtures/semantic-baseline.json");
const REPEAT: &str = include_str!("../../../tests/fixtures/semantic-baseline-repeat.json");
const PASSES: usize = 3;

#[derive(Deserialize)]
struct Label<'a> {
    path: &'a str,
    body: &'a str,
    query: &'a str,
}

#[derive(Clone, Debug, Deserialize)]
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

fn baseline() -> [Measurement; 2] {
    [FIRST, REPEAT].map(|sample| serde_json::from_str(sample).unwrap())
}

fn check_run([first, repeat]: &[Measurement; 2], passes: &[Measurement; PASSES]) -> Result<()> {
    for sample in [first, repeat].into_iter().chain(passes) {
        ensure!(
            sample.model == first.model
                && sample.model_digest == first.model_digest
                && sample.corpus_sha256 == first.corpus_sha256,
            "the model, digest or corpus differs from the first measurement"
        );
        ensure!(
            sample.recall_at_10 == 1.0,
            "recall@10 was {}, expected 1.0",
            sample.recall_at_10
        );
        ensure!(sample.p90_us > 0, "missing p90 measurement");
    }
    let mut timings = passes.each_ref().map(|pass| pass.p90_us);
    timings.sort_unstable();
    let median = timings[PASSES / 2];
    let ceiling = first.p90_us.max(repeat.p90_us);
    println!(
        "Recorded p90s [{}, {}] us, measured p90s {timings:?} us, median {median} us",
        first.p90_us, repeat.p90_us
    );
    ensure!(
        median <= ceiling,
        "median p90 {median} us exceeded the recorded upper bound {ceiling} us"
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
    for record in baseline() {
        assert_eq!(record.corpus_sha256, hash(CORPUS.as_bytes()));
        assert_eq!(record.recall_at_10, 1.0);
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
    let recorded = baseline();
    let [first, repeat] = &recorded;
    assert_eq!(first.p90_us, 35_441);
    assert_eq!(repeat.p90_us, 36_526);
    for (timings, should_pass) in [
        ([35_441; PASSES], true),
        ([36_526; PASSES], true),
        ([36_526, 60_000, 35_441], true),
        ([36_527, 35_441, 36_527], false),
        ([40_000; PASSES], false),
    ] {
        let passes = timings.map(|p90_us| Measurement {
            p90_us,
            ..first.clone()
        });
        assert_eq!(
            check_run(&recorded, &passes).is_ok(),
            should_pass,
            "{timings:?}"
        );
    }

    let passes = std::array::from_fn(|_| first.clone());
    for changed in [
        Measurement {
            recall_at_10: 1.0 - f64::EPSILON,
            ..first.clone()
        },
        Measurement {
            corpus_sha256: hash(b"other corpus"),
            ..first.clone()
        },
        Measurement {
            model: "other:22m".into(),
            ..first.clone()
        },
        Measurement {
            model_digest: hash(b"other pin"),
            ..first.clone()
        },
    ] {
        let mut candidate = passes.clone();
        candidate[0] = changed.clone();
        assert!(check_run(&recorded, &candidate).is_err());
        assert!(check_run(&[first.clone(), changed], &passes).is_err());
    }
    let flat = [first.clone(), first.clone()];
    assert!(check_run(&flat, &passes).is_ok());
    assert!(check_run(&flat, &std::array::from_fn(|_| repeat.clone())).is_err());
}

#[test]
fn embedding_requires_an_explicit_model_and_its_installed_digest() {
    let model = "alternate:small".to_owned();
    let pin = hash(b"alternate");
    assert!(Embedder::from_settings(None, None, None).unwrap().is_none());
    assert!(Embedder::from_settings(Some(model.clone()), None, None).is_err());
    let configured =
        Embedder::from_settings(Some(model.clone()), Some(pin.clone()), Some("49200".into()))
            .unwrap()
            .unwrap();
    assert_eq!(configured.base, "http://127.0.0.1:49200");
    assert!(configured.matches_pin(&serde_json::json!({"name":model,"digest":pin})));
    assert!(!configured.matches_pin(&serde_json::json!({"name":model,"digest":hash(b"wrong")})));
    assert!(!configured.matches_pin(&serde_json::json!({"name":"other:small","digest":pin})));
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
    let mut passes = Vec::with_capacity(PASSES);
    for pass in 1..=PASSES {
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
            model: embedder.model.clone(),
            model_digest: embedder.digest.clone(),
            corpus_sha256: hash(CORPUS.as_bytes()),
            recall_at_10: f64::from(matched) / labels.len() as f64,
            p90_us: p90(&mut latencies),
        };
        println!("Pass {pass}, {} queries, {measurement:?}", labels.len());
        passes.push(measurement);
    }
    check_run(&baseline(), &passes.try_into().unwrap()).unwrap();
}
