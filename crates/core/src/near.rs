//! Pairs of vectors that are nearly the same, without comparing everything with everything.
//!
//! Up to `EXACT` vectors every pair is compared. Above that, each vector gets many short signatures (the signs of its
//! dot products with fixed random directions: close vectors share most signs) and only vectors that share a whole
//! signature in at least one of the bands are compared, with the real cosine. Nothing is dropped for being too many:
//! the number of bands is chosen from the threshold so that a pair exactly at the threshold is missed with a
//! probability of about one in ten thousand, and a closer pair with far less. Below `LOOSE` the signatures stop
//! helping and every pair is compared.

use crate::store::DIMENSION;
use half::slice::HalfFloatSliceExt;
use rayon::prelude::*;

/// Up to this many vectors, every pair is compared.
pub const EXACT: usize = 3_000;
/// Below this cosine, every pair is compared.
const LOOSE: f32 = 0.6;
/// The chance that a band's signature is the same for a pair at the threshold.
const SHARE: f64 = 0.3;
/// The chance a pair at the threshold shares no band.
const MISS: f64 = 1e-4;

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; 8];
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for lane in 0..8 {
            sums[lane] += x[lane] * y[lane];
        }
    }
    sums.iter().sum()
}

fn row(halves: &[half::f16], at: usize, out: &mut [f32]) {
    halves[at * DIMENSION..(at + 1) * DIMENSION].convert_to_f32_slice(out);
}

/// The same numbers every time: the directions must not change between runs.
fn directions(count: usize) -> Vec<f32> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..count * DIMENSION)
        .map(|_| {
            let (u, v) = (next().max(1e-12), next());
            ((-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()) as f32
        })
        .collect()
}

/// Bits per band and number of bands for a threshold.
pub fn bands_for(threshold: f32) -> (usize, usize) {
    let agree = 1.0 - (threshold.clamp(-1.0, 1.0) as f64).acos() / std::f64::consts::PI;
    let bits = ((SHARE.ln() / agree.ln()).round() as usize).clamp(4, 24);
    let share = agree.powi(bits as i32);
    let bands = ((MISS.ln() / (1.0 - share).ln()).ceil() as usize).clamp(8, 160);
    (bits, bands)
}

/// Every pair of rows (positions in `rows`, which index vectors in `halves`) whose cosine is at least `threshold`,
/// or enough of them to join the same groups: inside a bucket a pair is left out when its two are already known to be
/// joined. `exact` forces the comparison of every pair.
pub fn near_pairs(halves: &[half::f16], rows: &[usize], threshold: f32, exact: bool) -> Vec<(usize, usize)> {
    let n = rows.len();
    if n < 2 {
        return Vec::new();
    }
    if exact || n <= EXACT || threshold < LOOSE {
        return (0..n)
            .into_par_iter()
            .flat_map_iter(|a| {
                let mut left = vec![0f32; DIMENSION];
                row(halves, rows[a], &mut left);
                let mut right = vec![0f32; DIMENSION];
                let mut found = Vec::new();
                for (b, &at) in rows.iter().enumerate().skip(a + 1) {
                    row(halves, at, &mut right);
                    if dot(&left, &right) >= threshold {
                        found.push((a, b));
                    }
                }
                found
            })
            .collect();
    }
    let (bits, bands) = bands_for(threshold);
    let planes = directions(bits * bands);
    // keys[r * bands + band]
    let keys: Vec<u32> = (0..n)
        .into_par_iter()
        .flat_map_iter(|index| {
            let mut vector = vec![0f32; DIMENSION];
            row(halves, rows[index], &mut vector);
            (0..bands)
                .map(|band| {
                    let mut key = 0u32;
                    for bit in 0..bits {
                        let at = (band * bits + bit) * DIMENSION;
                        key = key << 1 | (dot(&vector, &planes[at..at + DIMENSION]) >= 0.0) as u32;
                    }
                    key
                })
                .collect::<Vec<u32>>()
        })
        .collect();
    let mut out = Vec::new();
    for band in 0..bands {
        let mut order: Vec<(u32, u32)> = (0..n).map(|index| (keys[index * bands + band], index as u32)).collect();
        order.par_sort_unstable();
        let mut buckets: Vec<&[(u32, u32)]> = Vec::new();
        let mut start = 0;
        for end in 1..=order.len() {
            if end == order.len() || order[end].0 != order[start].0 {
                if end - start > 1 {
                    buckets.push(&order[start..end]);
                }
                start = end;
            }
        }
        let found: Vec<(usize, usize)> = buckets
            .par_iter()
            .flat_map_iter(|bucket| {
                let members: Vec<usize> = bucket.iter().map(|&(_, index)| index as usize).collect();
                let mut root: Vec<usize> = (0..members.len()).collect();
                fn find(root: &mut [usize], mut x: usize) -> usize {
                    while root[x] != x {
                        root[x] = root[root[x]];
                        x = root[x];
                    }
                    x
                }
                let mut left = vec![0f32; DIMENSION];
                let mut right = vec![0f32; DIMENSION];
                let mut found = Vec::new();
                for a in 0..members.len() {
                    row(halves, rows[members[a]], &mut left);
                    for b in 0..a {
                        let (ra, rb) = (find(&mut root, a), find(&mut root, b));
                        if ra == rb {
                            continue;
                        }
                        row(halves, rows[members[b]], &mut right);
                        if dot(&left, &right) >= threshold {
                            root[ra] = rb;
                            found.push((members[b].min(members[a]), members[b].max(members[a])));
                        }
                    }
                }
                found
            })
            .collect();
        out.extend(found);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(state: &mut u64) -> Vec<f32> {
        let mut vector: Vec<f32> = (0..DIMENSION)
            .map(|_| {
                *state ^= *state << 13;
                *state ^= *state >> 7;
                *state ^= *state << 17;
                ((*state >> 11) as f64 / (1u64 << 53) as f64 - 0.5) as f32
            })
            .collect();
        let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        vector.iter_mut().for_each(|x| *x /= length);
        vector
    }

    /// `count` unrelated vectors, then a copy of some of them nudged so the cosine with the original is about `cosine`.
    fn library(count: usize, copies: usize, cosine: f32) -> (Vec<half::f16>, usize) {
        let mut state = 88172645463325252u64;
        let mut all: Vec<Vec<f32>> = (0..count).map(|_| unit(&mut state)).collect();
        let step = count / copies;
        for copy in 0..copies {
            let original = all[copy * step + 1].clone();
            let other = unit(&mut state);
            let side = (1.0 - cosine * cosine).sqrt();
            let mut mixed: Vec<f32> = original.iter().zip(&other).map(|(a, b)| a * cosine + b * side).collect();
            let length = mixed.iter().map(|x| x * x).sum::<f32>().sqrt();
            mixed.iter_mut().for_each(|x| *x /= length);
            all.push(mixed);
        }
        let halves = all.iter().flatten().map(|&x| half::f16::from_f32(x)).collect();
        (halves, all.len())
    }

    fn sorted(mut pairs: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
        pairs.sort();
        pairs
    }

    #[test]
    fn bands_follow_the_threshold() {
        let (bits, bands) = bands_for(0.94);
        assert!((8..=12).contains(&bits) && (20..=40).contains(&bands), "{bits} {bands}");
        assert!(bands_for(0.99).0 > bits);
    }

    #[test]
    fn signatures_find_the_same_pairs_as_comparing_everything() {
        // A library past the point where every pair is compared, with copies at the threshold's edge and well above.
        for (cosine, threshold) in [(0.955, 0.94), (0.99, 0.97), (0.97, 0.94)] {
            let (halves, n) = library(EXACT + 500, 30, cosine);
            let rows: Vec<usize> = (0..n).collect();
            let all = sorted(near_pairs(&halves, &rows, threshold, true));
            assert!(all.len() >= 27, "{}", all.len());
            let fast = near_pairs(&halves, &rows, threshold, false);
            let fast: std::collections::HashSet<_> = fast.into_iter().collect();
            let missed = all.iter().filter(|pair| !fast.contains(pair)).count();
            assert_eq!(missed, 0, "cosine {cosine} threshold {threshold}: {missed} of {} missed", all.len());
            assert!(fast.iter().all(|pair| all.binary_search(pair).is_ok()), "a pair below the threshold came out");
        }
    }

    #[test]
    fn no_limit_on_how_many_pictures() {
        // Copies among pictures past the first 20,000 (the old cut-off) are found too: the last copies are the late ones.
        let (halves, n) = library(21_000, 20, 0.98);
        let rows: Vec<usize> = (0..n).collect();
        let pairs = near_pairs(&halves, &rows, 0.94, false);
        let late = pairs.iter().filter(|(a, b)| *a >= 20_000 || *b >= 20_000).count();
        assert!(late >= 18, "{late}");
        assert!(pairs.len() >= 19);
    }
}
