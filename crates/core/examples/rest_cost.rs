//! What one look at the computer costs: `cargo run --release -p effodio-core --example rest_cost`
use effodio_core::rest::Probe;
use std::time::Instant;

fn main() {
    let mut probe = Probe::default();
    probe.look(None);
    let mut micros: Vec<f64> = (0..3000)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(probe.look(Some(std::process::id())));
            start.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    micros.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |p: f64| micros[((micros.len() as f64 * p) as usize).min(micros.len() - 1)];
    println!(
        "looks {}  median {:.1} us  p95 {:.1} us  p99 {:.1} us  max {:.1} us",
        micros.len(),
        at(0.5),
        at(0.95),
        at(0.99),
        micros[micros.len() - 1]
    );
    println!("one look every 5 s: {:.5} % of one core", at(0.5) / 5e6 * 100.0);
}
