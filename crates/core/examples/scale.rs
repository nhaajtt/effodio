//! How search behaves as the index grows: synthetic unit vectors (no private data, no model), loaded and searched.
//!
//!   cargo run --release -p effodio-core --example scale -- <folder for the temporary index> 10000 100000 500000
//!   (EFFODIO_SCALE_LOCKED=1 in front writes and reads the index encrypted)
//!
//! For each size it prints how long the index takes to load, how much memory the process has gained, the p50 and p95
//! of a search (by meaning alone; with a word found in few segments; with a word found in all of them), and whether a query made from a stored vector with
//! noise finds that segment first. Segments are three to a file.

use effodio_core::query;
use effodio_core::search::{Searcher, Settings};
use effodio_core::store::{to_half, Store, DIMENSION};
use std::time::Instant;

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn unit(&mut self) -> Vec<f32> {
        let mut vector: Vec<f32> = (0..DIMENSION)
            .map(|_| {
                let (u, v) = (self.next().max(1e-12), self.next());
                ((-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()) as f32
            })
            .collect();
        let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        vector.iter_mut().for_each(|x| *x /= length);
        vector
    }
}

#[cfg(windows)]
fn memory_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters =
        PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb);
    }
    counters.WorkingSetSize as f64 / 1048576.0
}

#[cfg(not(windows))]
fn memory_mb() -> f64 {
    0.0
}

fn build(file: &std::path::Path, segments: usize, random: &mut Random) -> Vec<Vec<f32>> {
    let store = Store::open(file).unwrap();
    let files = segments.div_ceil(3);
    let mut kept = Vec::new();
    store.db.execute_batch("BEGIN").unwrap();
    {
        let mut add_file = store
            .db
            .prepare("INSERT INTO files(id, path, root, kind, size, mtime, state) VALUES(?, ?, 'C:\\lib', 'doc', 100, 1000000, 'done')")
            .unwrap();
        let mut add_segment = store
            .db
            .prepare("INSERT INTO segments(id, file, kind, modality, loc, excerpt, vec) VALUES(?, ?, 'chunk', 'text', ?, ?, ?)")
            .unwrap();
        let mut add_words =
            store.db.prepare("INSERT INTO fts(rowid, name, body, original) VALUES(?, ?, ?, ?)").unwrap();
        for file in 0..files {
            add_file.execute((file as i64 + 1, format!("C:\\lib\\f{file}.txt"))).unwrap();
        }
        for segment in 0..segments {
            let vector = random.unit();
            let id = segment as i64 + 1;
            let file = (segment / 3) as i64 + 1;
            let words = format!("item{} group{} note", segment, segment % 997);
            add_segment.execute((id, file, (segment % 3 + 1) as f64, &words, to_half(&vector))).unwrap();
            add_words.execute((id, format!("f{}", segment / 3), &words, &words)).unwrap();
            if segment % (segments / 200).max(1) == 0 && kept.len() < 200 {
                kept.push((segment, vector));
            }
        }
    }
    store.db.execute_batch("COMMIT; PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    // The planted ones come back with their position in the first slot's place: (segment, vector) flattened.
    kept.into_iter().flat_map(|(segment, vector)| [vec![segment as f32], vector]).collect()
}

fn percentile(sorted: &[f64], share: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let folder = std::path::PathBuf::from(&arguments[0]);
    std::fs::create_dir_all(&folder).unwrap();
    // With EFFODIO_SCALE_LOCKED set, the index is written and read under a key, as the app does.
    if std::env::var_os("EFFODIO_SCALE_LOCKED").is_some() {
        effodio_core::vault::install(effodio_core::vault::Key::random().unwrap());
    }
    println!("segments,files,index_mb,load_s,memory_gain_mb,p50_ms_meaning,p95_ms_meaning,p50_ms_rare_word,p95_ms_rare_word,p50_ms_common_word,p95_ms_common_word,p50_ms_only_common,p95_ms_only_common,found_first");
    for size in arguments[1..].iter().map(|n| n.parse::<usize>().unwrap()) {
        let file = folder.join(format!("scale-{size}.db"));
        std::fs::remove_file(&file).ok();
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        let planted = build(&file, size, &mut random);
        let index_mb = std::fs::metadata(&file).unwrap().len() as f64 / 1048576.0;
        let before = memory_mb();
        let started = Instant::now();
        let mut searcher = Searcher::new(Store::open(&file).unwrap(), true).unwrap();
        searcher.reload().unwrap();
        let load = started.elapsed().as_secs_f64();
        let gain = memory_mb() - before;
        let settings = Settings { floor: 0.0, ..Settings::default() };
        let (mut meaning, mut rare, mut words, mut only, mut first, mut tried) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0, 0);
        for pair in planted.chunks(2) {
            let segment = pair[0][0] as usize;
            let mut vector = pair[1].clone();
            for value in vector.iter_mut() {
                *value += (random.next() as f32 - 0.5) * 0.02;
            }
            let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
            vector.iter_mut().for_each(|x| *x /= length);
            let started = Instant::now();
            let hits = searcher.search(&query::parse("", 0.0), Some(&vector), None, None, &settings).unwrap();
            meaning.push(started.elapsed().as_secs_f64() * 1000.0);
            tried += 1;
            first += hits.first().is_some_and(|hit| hit.file == (segment / 3) as i64 + 1) as usize;
            let with_rare = query::parse(&format!("item{segment}"), 0.0);
            let started = Instant::now();
            searcher.search(&with_rare, Some(&vector), None, None, &settings).unwrap();
            rare.push(started.elapsed().as_secs_f64() * 1000.0);
            let with_words = query::parse(&format!("group{} note", segment % 997), 0.0);
            let started = Instant::now();
            searcher.search(&with_words, Some(&vector), None, None, &settings).unwrap();
            words.push(started.elapsed().as_secs_f64() * 1000.0);
            // Only a word that is in every segment.
            let only_common = query::parse("note", 0.0);
            let started = Instant::now();
            searcher.search(&only_common, Some(&vector), None, None, &settings).unwrap();
            only.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        meaning.sort_by(|a, b| a.partial_cmp(b).unwrap());
        rare.sort_by(|a, b| a.partial_cmp(b).unwrap());
        words.sort_by(|a, b| a.partial_cmp(b).unwrap());
        only.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "{size},{},{index_mb:.0},{load:.1},{gain:.0},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{first}/{tried}",
            size.div_ceil(3),
            percentile(&meaning, 0.5),
            percentile(&meaning, 0.95),
            percentile(&rare, 0.5),
            percentile(&rare, 0.95),
            percentile(&words, 0.5),
            percentile(&words, 0.95),
            percentile(&only, 0.5),
            percentile(&only, 0.95)
        );
        drop(searcher);
        for suffix in ["", "-wal", "-shm"] {
            std::fs::remove_file(format!("{}{suffix}", file.display())).ok();
        }
    }
}
