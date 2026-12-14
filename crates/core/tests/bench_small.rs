//! The small benchmark: the generated corpus (bench/make_corpus.py) indexed with the stand-in embedder that needs no
//! model, searched with its same-language queries. It does not measure the model; it catches a change to the engine
//! (reading, ranking, filters, fusion) that makes finding worse. Set EFFODIO_BENCH_CORPUS to the corpus folder; without
//! it the test does nothing, so a plain `cargo test` stays quick.

use effodio_core::crawler::{crawl, Root};
use effodio_core::indexer::{FakeEmbed, Indexer, Options};
use effodio_core::query;
use effodio_core::rules::Custom;
use effodio_core::search::{Searcher, Settings};
use effodio_core::store::Store;
use std::sync::atomic::AtomicBool;

#[test]
fn the_generated_corpus_is_found() {
    let Some(corpus) = std::env::var_os("EFFODIO_BENCH_CORPUS").map(std::path::PathBuf::from) else {
        eprintln!("EFFODIO_BENCH_CORPUS is not set: skipped");
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let mut store = Store::open(&work.path().join("index.db")).unwrap();
    let roots = vec![Root { path: corpus.join("files"), exclude: vec![] }];
    let found = crawl(&roots, &Custom::default(), &AtomicBool::new(false));
    store.reconcile(&[corpus.join("files")], &found.files).unwrap();
    {
        let (stop, pause) = (AtomicBool::new(false), AtomicBool::new(false));
        let mut embed = FakeEmbed;
        let options = Options { ocr: false, ..Default::default() };
        let mut indexer = Indexer { store: &mut store, embed: &mut embed, options, stop: &stop, pause: &pause };
        let summary = indexer.run(|_| {}).unwrap();
        assert_eq!(summary.failed, 0);
    }
    let mut searcher = Searcher::new(store, true).unwrap();
    let queries: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(corpus.join("queries.json")).unwrap()).unwrap();
    let settings = Settings { floor: 0.0, ..Settings::default() };
    // Per style: (queries, found first, found in the first ten, sum of 1 / rank).
    let mut by_style: std::collections::BTreeMap<String, (u32, u32, u32, f64)> = Default::default();
    for item in &queries {
        let (Some(expect), style) = (item["expect"].as_str(), item["style"].as_str().unwrap()) else { continue };
        if style == "cross" || item["kind"] == "picture" {
            continue;
        }
        let mut accepted = vec![expect.to_string()];
        accepted.extend(item["also"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()));
        let parsed = query::parse(item["q"].as_str().unwrap(), 2_000_000_000.0);
        let vector = FakeEmbed::vector(&parsed.text);
        let hits = searcher.search(&parsed, Some(&vector), None, None, &settings).unwrap();
        let rank = hits
            .iter()
            .position(|hit| {
                let path = hit.path.replace('\\', "/");
                accepted.iter().any(|ok| path.ends_with(&format!("/{ok}")))
            })
            .map(|at| at + 1);
        let entry = by_style.entry(style.to_string()).or_default();
        entry.0 += 1;
        entry.1 += (rank == Some(1)) as u32;
        entry.2 += rank.is_some_and(|r| r <= 10) as u32;
        entry.3 += rank.map_or(0.0, |r| 1.0 / r as f64);
    }
    for (style, (tried, first, ten, reciprocal)) in &by_style {
        eprintln!(
            "small benchmark, {style}: {tried} queries, recall@1 {:.4}, recall@10 {:.4}, MRR {:.4}",
            *first as f64 / *tried as f64,
            *ten as f64 / *tried as f64,
            reciprocal / *tried as f64
        );
    }
    // The stand-in embedder knows words, not meaning, so a sentence that shares only a name with its document is
    // found less often than the real model finds it (see bench/run.py). Words alone must always find the document.
    let (keywords, natural) = (&by_style["keywords"], &by_style["natural"]);
    assert!(keywords.0 >= 190 && keywords.1 == keywords.0, "words: {keywords:?}");
    assert!(natural.0 >= 190 && natural.1 as f64 / natural.0 as f64 >= 0.70, "sentences: {natural:?}");
}
