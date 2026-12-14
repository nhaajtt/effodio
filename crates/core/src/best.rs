//! Which picture of a group of near copies is the best one to keep, and why in plain words. Only measures taken on the
//! processor are used: size in pixels, sharpness at the same scale, share of clipped light, compression marks and bytes per
//! pixel. Nothing here deletes or moves anything; the answer is a suggestion the person can change.

use crate::readers::Picture;

/// What is known about one picture of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measures {
    pub pixels: f64,
    pub bytes: f64,
    /// Spread of the edges at the same scale (`insight::sharpness`), set against the picture's own tonal spread, so that
    /// a brighter or more contrasty copy does not count as a sharper one.
    pub sharp: f64,
    /// Share of pixels that are burnt out or crushed to black.
    pub clip: f64,
    /// How much stronger the picture changes across the 8-pixel block grid than inside it (JPEG marks), 0 when none.
    pub blocks: f64,
}

/// The reasons the winner stands out, in the order they are told. Each is something that was measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Larger,
    Sharper,
    /// Less of the picture burnt out or crushed.
    Lighter,
    FewerMarks,
    LargestFile,
    NoDifference,
}

impl Why {
    pub fn code(self) -> &'static str {
        match self {
            Why::Larger => "larger",
            Why::Sharper => "sharper",
            Why::Lighter => "lighter",
            Why::FewerMarks => "fewer-marks",
            Why::LargestFile => "largest-file",
            Why::NoDifference => "no-difference",
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Choice {
    pub index: usize,
    pub why: Vec<Why>,
}

/// The clipped share, the block marks and the tonal spread (variance of brightness at 256 pixels) of a picture, for its
/// `info` (taken once, when it is read).
pub fn measure(picture: &Picture) -> (f64, f64, f64) {
    (clipped(picture), block_marks(picture), spread(picture))
}

fn spread(picture: &Picture) -> f64 {
    let small = picture.fit(256);
    let count = (small.rgb.len() / 3).max(1) as f64;
    let (mut sum, mut squares) = (0f64, 0f64);
    for p in small.rgb.as_chunks::<3>().0 {
        let luma = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
        sum += luma;
        squares += luma * luma;
    }
    (squares / count - (sum / count).powi(2)).max(0.0)
}

fn clipped(picture: &Picture) -> f64 {
    let small = picture.fit(512);
    let total = (small.rgb.len() / 3).max(1);
    let bad = small
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|p| {
            let (high, low) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            high >= 252 || high <= 3 && low <= 3
        })
        .count();
    bad as f64 / total as f64
}

fn block_marks(picture: &Picture) -> f64 {
    let (width, height) = (picture.width, picture.height);
    if width < 32 || height < 32 {
        return 0.0;
    }
    let luma = |x: usize, y: usize| {
        let p = (y * width + x) * 3;
        0.299 * picture.rgb[p] as f32 + 0.587 * picture.rgb[p + 1] as f32 + 0.114 * picture.rgb[p + 2] as f32
    };
    let (mut edge, mut inner, mut edges, mut inners) = (0f64, 0f64, 0f64, 0f64);
    for y in (0..height).step_by(3) {
        for x in 1..width {
            let step = (luma(x, y) - luma(x - 1, y)).abs() as f64;
            if x % 8 == 0 {
                edge += step;
                edges += 1.0;
            } else {
                inner += step;
                inners += 1.0;
            }
        }
    }
    if edges == 0.0 || inners == 0.0 {
        return 0.0;
    }
    let (edge, inner) = (edge / edges, inner / inners);
    ((edge + 0.5) / (inner + 0.5) - 1.0).max(0.0)
}

/// The measures a file's `info` holds, with its size in bytes; none when the picture was not measured.
pub fn from_info(info: &str, bytes: u64) -> Option<Measures> {
    let value: serde_json::Value = serde_json::from_str(info).ok()?;
    let width = value["width"].as_f64()?;
    let height = value["height"].as_f64()?;
    Some(Measures {
        pixels: width * height,
        bytes: bytes as f64,
        // Without a tonal spread kept (older rows) the plain edge measure stands in.
        sharp: value["sharp"].as_f64()? / (value["spread"].as_f64().unwrap_or(0.0) + 50.0),
        clip: value["clip"].as_f64()?,
        blocks: value["blocks"].as_f64()?,
    })
}

const SMALLER: f64 = 0.9;
const SOFTER: f64 = 0.8;
const CLIPPED_MORE: f64 = 0.02;
const MARKS_MORE: f64 = 0.05;
const THINNER: f64 = 0.6;

/// The best picture of a group, and why. `group` has at least one member; without measures a member counts as plain.
pub fn choose(group: &[Option<Measures>], bytes: &[u64]) -> Choice {
    let plain = |i: usize| Measures { pixels: 0.0, bytes: bytes[i] as f64, sharp: 0.0, clip: 0.0, blocks: 0.0 };
    let all: Vec<Measures> = (0..group.len()).map(|i| group[i].unwrap_or_else(|| plain(i))).collect();
    let measured = group.iter().all(Option::is_some);
    let best = |f: &dyn Fn(&Measures) -> f64| all.iter().map(f).fold(f64::MIN, f64::max);
    let most_pixels = best(&|m| m.pixels);
    let least_clip = -best(&|m| -m.clip);
    // Burnt-out light adds edge strength of its own, so a copy with more of it is never the one others are held to.
    let most_sharp =
        all.iter().filter(|m| m.clip <= least_clip + CLIPPED_MORE).map(|m| m.sharp).fold(f64::MIN, f64::max);
    let least_blocks = -best(&|m| -m.blocks);
    // Bytes per pixel only say something between pictures of about the same size.
    let same_size = |m: &Measures| m.pixels >= SMALLER * most_pixels;
    let most_dense = all.iter().filter(|m| same_size(m)).map(|m| m.bytes / m.pixels.max(1.0)).fold(f64::MIN, f64::max);
    // What is wrong with a member, set against the best of the group.
    let faults = |m: &Measures| {
        let smaller = measured && m.pixels < SMALLER * most_pixels;
        let softer = measured && most_sharp > 0.0 && m.sharp < SOFTER * most_sharp;
        let clipped = measured && m.clip > least_clip + CLIPPED_MORE;
        let marks = measured
            && (m.blocks > least_blocks + MARKS_MORE
                || same_size(m) && m.bytes / m.pixels.max(1.0) < THINNER * most_dense);
        [smaller, softer, clipped, marks]
    };
    let weights = [4, 3, 2, 2];
    let cost = |m: &Measures| faults(m).iter().zip(weights).map(|(f, w)| if *f { w } else { 0 }).sum::<i32>();
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|&a, &b| {
        cost(&all[a])
            .cmp(&cost(&all[b]))
            .then(all[b].pixels.total_cmp(&all[a].pixels))
            .then(all[b].bytes.total_cmp(&all[a].bytes))
            .then(a.cmp(&b))
    });
    let winner = order[0];
    let mut why = Vec::new();
    for (kind, reason) in [Why::Larger, Why::Sharper, Why::Lighter, Why::FewerMarks].into_iter().enumerate() {
        if faults(&all[winner])[kind] {
            continue;
        }
        if all.iter().enumerate().any(|(i, m)| i != winner && faults(m)[kind]) {
            why.push(reason);
        }
    }
    if why.is_empty() {
        let bigger = all.iter().enumerate().any(|(i, m)| i != winner && m.bytes < all[winner].bytes);
        why.push(if bigger { Why::LargestFile } else { Why::NoDifference });
    }
    Choice { index: winner, why }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pixels: f64, bytes: f64, sharp: f64, clip: f64, blocks: f64) -> Option<Measures> {
        Some(Measures { pixels, bytes, sharp, clip, blocks })
    }

    #[test]
    fn the_larger_sharper_cleaner_picture_wins_and_says_why() {
        let group = [
            m(1e6, 2e5, 300.0, 0.0, 0.0),
            m(4e6, 2e6, 320.0, 0.0, 0.0),
            m(4e6, 2e6, 90.0, 0.0, 0.0),
            m(4e6, 2e6, 320.0, 0.2, 0.0),
        ];
        let choice = choose(&group, &[2e5 as u64, 2e6 as u64, 2e6 as u64, 2e6 as u64]);
        assert_eq!(choice.index, 1);
        assert_eq!(choice.why, vec![Why::Larger, Why::Sharper, Why::Lighter]);
    }

    #[test]
    fn near_equal_pictures_are_not_given_made_up_reasons() {
        let group = [m(4e6, 2.0e6, 300.0, 0.01, 0.0), m(4e6, 1.9e6, 295.0, 0.01, 0.0)];
        let choice = choose(&group, &[2_000_000, 1_900_000]);
        assert_eq!((choice.index, choice.why), (0, vec![Why::LargestFile]));
        let same = choose(&[m(4e6, 2e6, 300.0, 0.0, 0.0), m(4e6, 2e6, 300.0, 0.0, 0.0)], &[2_000_000, 2_000_000]);
        assert_eq!((same.index, same.why), (0, vec![Why::NoDifference]));
    }

    #[test]
    fn a_group_that_was_not_measured_falls_back_to_the_largest_file() {
        let choice = choose(&[None, None], &[10, 30]);
        assert_eq!((choice.index, choice.why), (1, vec![Why::LargestFile]));
    }

    #[test]
    fn block_marks_show_on_a_blocky_picture_and_not_on_a_smooth_one() {
        let (width, height) = (64usize, 64usize);
        let make = |blocky: bool| {
            let mut rgb = vec![0u8; width * height * 3];
            for y in 0..height {
                for x in 0..width {
                    let v = if blocky { ((x / 8 + y / 8) % 2 * 30) as u8 + 100 } else { (x * 2 + 40) as u8 };
                    let at = (y * width + x) * 3;
                    rgb[at..at + 3].fill(v);
                }
            }
            Picture { width, height, rgb }
        };
        assert!(block_marks(&make(true)) > 0.5);
        assert!(block_marks(&make(false)) < 0.2);
    }
}
