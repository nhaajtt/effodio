//! Which picture of a group of near copies is the best one to keep, and why in plain words. Only measures taken on the
//! processor are used: size in pixels, whether the extra pixels hold any detail, sharpness at the same scale, share of
//! clipped light, compression marks, bytes per pixel, and what the file still knows (date taken, camera, place). Nothing
//! here deletes or moves anything; the answer is a suggestion the person can change.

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
    /// How much of the picture's own detail is lost when it goes down by each of [`STEPS`] and back up (`detail`).
    pub detail: Option<[f64; STEPS.len()]>,
    /// What the file knows: the date it was taken, the camera, the place.
    pub knows: Knows,
}

/// What a picture's file still says about itself. Copies made by messengers and editors often lose all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Knows {
    pub taken: bool,
    pub camera: bool,
    pub place: bool,
}

impl Knows {
    fn count(self) -> u8 {
        self.taken as u8 + self.camera as u8 + self.place as u8
    }

    fn kinds(self) -> [(Known, bool); 3] {
        [(Known::Taken, self.taken), (Known::Camera, self.camera), (Known::Place, self.place)]
    }
}

/// One thing a file can know about its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    Taken,
    Camera,
    Place,
}

impl Known {
    pub fn code(self) -> &'static str {
        match self {
            Known::Taken => "taken",
            Known::Camera => "camera",
            Known::Place => "place",
        }
    }
}

/// The reasons the winner stands out, in the order they are told. Each is something that was measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Larger,
    Sharper,
    /// Less of the picture burnt out or crushed.
    Lighter,
    FewerMarks,
    /// The others have more pixels that hold no more detail than this one.
    Enlarged,
    /// This one still has the date, camera or place that another one lost.
    Keeps(Known),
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
            Why::Enlarged => "enlarged",
            Why::Keeps(Known::Taken) => "keeps-taken",
            Why::Keeps(Known::Camera) => "keeps-camera",
            Why::Keeps(Known::Place) => "keeps-place",
            Why::LargestFile => "largest-file",
            Why::NoDifference => "no-difference",
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Choice {
    pub index: usize,
    pub why: Vec<Why>,
    /// What the chosen picture has lost that another one of the group still has, and which one has most of it: deleting
    /// that other one would lose it for good.
    pub loses: Vec<Known>,
    pub holder: Option<usize>,
}

/// The clipped share, the block marks and the tonal spread (variance of brightness at 256 pixels) of a picture, for its
/// `info` (taken once, when it is read).
pub fn measure(picture: &Picture) -> (f64, f64, f64) {
    (clipped(picture), block_marks(picture), spread(picture))
}

/// The grid of scale factors at which the detail of a picture is looked at.
pub const STEPS: [f64; 7] = [1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];

/// Where the picture holds detail: windows of the full-size picture are shrunk by each of [`STEPS`] and enlarged again,
/// and what is lost is set against what is lost going down by 8. A picture that was enlarged has nothing to lose going
/// down by up to the factor it was enlarged by, however many pixels it has. `None` for a small or flat picture.
pub fn detail(picture: &Picture) -> Option<[f64; STEPS.len()]> {
    use image::imageops::{resize, FilterType};
    use image::{GrayImage, Luma};
    let (width, height) = (picture.width, picture.height);
    let side = 192usize.min(width).min(height);
    if side < 96 {
        return None;
    }
    let mut windows = Vec::new();
    for gy in 0..5 {
        for gx in 0..5 {
            let (x0, y0) = (gx * (width - side) / 4, gy * (height - side) / 4);
            let mut luma = Vec::with_capacity(side * side);
            for y in y0..y0 + side {
                for x in x0..x0 + side {
                    let p = (y * width + x) * 3;
                    let v = 0.299 * picture.rgb[p] as f32
                        + 0.587 * picture.rgb[p + 1] as f32
                        + 0.114 * picture.rgb[p + 2] as f32;
                    luma.push(v.round() as u8);
                }
            }
            let mean = luma.iter().map(|&v| v as f64).sum::<f64>() / luma.len() as f64;
            let variance = luma.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / luma.len() as f64;
            windows.push((variance, luma));
        }
    }
    windows.sort_by(|a, b| b.0.total_cmp(&a.0));
    windows.truncate(6);
    // Windows that are nearly flat say nothing.
    windows.retain(|(variance, _)| *variance > 25.0);
    if windows.is_empty() {
        return None;
    }
    let lost = |luma: &[u8], factor: f64| -> f64 {
        let window = GrayImage::from_raw(side as u32, side as u32, luma.to_vec()).expect("a window of the right size");
        let small = ((side as f64 / factor).round() as u32).max(1);
        let down = resize(&window, small, small, FilterType::Lanczos3);
        let up = resize(&down, side as u32, side as u32, FilterType::CatmullRom);
        let sum: f64 =
            window.pixels().zip(up.pixels()).map(|(Luma([a]), Luma([b]))| (*a as f64 - *b as f64).powi(2)).sum();
        (sum / (side * side) as f64).sqrt()
    };
    let mean_loss =
        |factor: f64| windows.iter().map(|(_, luma)| lost(luma, factor)).sum::<f64>() / windows.len() as f64;
    let reference = mean_loss(8.0);
    if reference < 0.5 {
        return None;
    }
    let mut out = [0.0; STEPS.len()];
    for (slot, factor) in out.iter_mut().zip(STEPS) {
        *slot = ((mean_loss(factor) / reference).powi(2) * 1000.0).round() / 1000.0;
    }
    Some(out)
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
        detail: value["detail"].as_array().and_then(|list| {
            let mut out = [0.0; STEPS.len()];
            if list.len() != out.len() {
                return None;
            }
            for (slot, item) in out.iter_mut().zip(list) {
                *slot = item.as_f64()?;
            }
            Some(out)
        }),
        knows: Knows {
            taken: value["taken"].as_str().is_some_and(|text| !text.trim().is_empty()),
            camera: value["camera"].as_str().is_some_and(|text| !text.trim().is_empty()),
            place: value["lat"].is_number() && value["lon"].is_number(),
        },
    })
}

const SMALLER: f64 = 0.9;
const SOFTER: f64 = 0.8;
const CLIPPED_MORE: f64 = 0.02;
const MARKS_MORE: f64 = 0.05;
const THINNER: f64 = 0.6;
/// Below this share of the detail a picture of its own size would have, the extra pixels over a smaller picture hold nothing.
const REAL_DETAIL: f64 = 0.3;

/// Whether the extra pixels of `big` over `small` hold detail: how much is lost when `big` goes down to the size of
/// `small` and back, against what a picture that really has those pixels loses. Taken as so when it was not measured.
fn extra_is_real(big: &Measures, small: &Measures, real_detail: f64) -> bool {
    let Some(detail) = big.detail else { return true };
    let factor = (big.pixels / small.pixels.max(1.0)).sqrt();
    if factor < STEPS[0] {
        return true;
    }
    // Between the steps, in the logarithm of the factor.
    let at = if factor >= STEPS[STEPS.len() - 1] {
        detail[STEPS.len() - 1]
    } else {
        let k = STEPS.iter().rposition(|step| *step <= factor).unwrap_or(0);
        let t = (factor.ln() - STEPS[k].ln()) / (STEPS[k + 1].ln() - STEPS[k].ln());
        detail[k] + t * (detail[k + 1] - detail[k])
    };
    let factor = factor.min(STEPS[STEPS.len() - 1]);
    // What a picture that really has the pixels loses: the share of the way from 1 to 8 on a logarithmic scale.
    let expected = factor.ln() / 8f64.ln();
    at >= real_detail * expected
}

/// The best picture of a group, and why. `group` has at least one member; without measures a member counts as plain.
pub fn choose(group: &[Option<Measures>], bytes: &[u64]) -> Choice {
    choose_with(group, bytes, REAL_DETAIL)
}

/// [`choose`] with its own limit for how little detail makes the extra pixels of a picture count for nothing (a share of
/// what a picture that really has those pixels holds); the measurements try several.
pub fn choose_with(group: &[Option<Measures>], bytes: &[u64], real_detail: f64) -> Choice {
    let plain = |i: usize| Measures {
        pixels: 0.0,
        bytes: bytes[i] as f64,
        sharp: 0.0,
        clip: 0.0,
        blocks: 0.0,
        detail: None,
        knows: Knows::default(),
    };
    let all: Vec<Measures> = (0..group.len()).map(|i| group[i].unwrap_or_else(|| plain(i))).collect();
    let measured = group.iter().all(Option::is_some);
    // A member is only enlarged if a smaller one is there to show it: its extra pixels hold nothing over that one.
    let enlarged: Vec<bool> = (0..all.len())
        .map(|i| {
            measured
                && (0..all.len())
                    .any(|j| all[j].pixels < SMALLER * all[i].pixels && !extra_is_real(&all[i], &all[j], real_detail))
        })
        .collect();
    // What the others are held to is what the members that are not enlarged have.
    let honest: Vec<&Measures> = {
        let kept: Vec<&Measures> = all.iter().zip(&enlarged).filter(|(_, e)| !**e).map(|(m, _)| m).collect();
        if kept.is_empty() {
            all.iter().collect()
        } else {
            kept
        }
    };
    let best = |f: &dyn Fn(&Measures) -> f64| honest.iter().map(|m| f(m)).fold(f64::MIN, f64::max);
    let most_pixels = best(&|m| m.pixels);
    let least_clip = -best(&|m| -m.clip);
    // Burnt-out light adds edge strength of its own, so a copy with more of it is never the one others are held to.
    let most_sharp =
        honest.iter().filter(|m| m.clip <= least_clip + CLIPPED_MORE).map(|m| m.sharp).fold(f64::MIN, f64::max);
    let least_blocks = -best(&|m| -m.blocks);
    // Bytes per pixel only say something between pictures of about the same size.
    let same_size = |m: &Measures| m.pixels >= SMALLER * most_pixels;
    let most_dense =
        honest.iter().filter(|m| same_size(m)).map(|m| m.bytes / m.pixels.max(1.0)).fold(f64::MIN, f64::max);
    // What is wrong with a member, set against the best of the group.
    let faults = |i: usize| {
        let m = &all[i];
        let smaller = measured && m.pixels < SMALLER * most_pixels;
        let softer = measured && most_sharp > 0.0 && m.sharp < SOFTER * most_sharp;
        let clipped = measured && m.clip > least_clip + CLIPPED_MORE;
        let marks = measured
            && (m.blocks > least_blocks + MARKS_MORE
                || same_size(m) && m.bytes / m.pixels.max(1.0) < THINNER * most_dense);
        [smaller, softer, clipped, marks, enlarged[i]]
    };
    let weights = [4, 3, 2, 2, 4];
    let cost = |i: usize| faults(i).iter().zip(weights).map(|(f, w)| if *f { w } else { 0 }).sum::<i32>();
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by(|&a, &b| {
        cost(a)
            .cmp(&cost(b))
            // Of two of equal quality, the one that still knows when and where it was taken.
            .then(all[b].knows.count().cmp(&all[a].knows.count()))
            .then(all[b].pixels.total_cmp(&all[a].pixels))
            .then(all[b].bytes.total_cmp(&all[a].bytes))
            .then(a.cmp(&b))
    });
    let winner = order[0];
    let mut why = Vec::new();
    for (kind, reason) in
        [Why::Larger, Why::Sharper, Why::Lighter, Why::FewerMarks, Why::Enlarged].into_iter().enumerate()
    {
        if faults(winner)[kind] {
            continue;
        }
        if (0..all.len()).any(|i| i != winner && faults(i)[kind]) {
            why.push(reason);
        }
    }
    // What the winner knows that some other one has lost.
    for (kind, has) in all[winner].knows.kinds() {
        let lacks = |m: &Measures| !m.knows.kinds().into_iter().any(|(k, h)| k == kind && h);
        if has && all.iter().enumerate().any(|(i, m)| i != winner && lacks(m)) {
            why.push(Why::Keeps(kind));
        }
    }
    if why.is_empty() {
        let bigger = all.iter().enumerate().any(|(i, m)| i != winner && m.bytes < all[winner].bytes);
        why.push(if bigger { Why::LargestFile } else { Why::NoDifference });
    }
    // What the winner has lost that another one still has.
    let mut loses = Vec::new();
    let mut holder: Option<usize> = None;
    for (kind, has) in all[winner].knows.kinds() {
        if has {
            continue;
        }
        let holders: Vec<usize> = (0..all.len())
            .filter(|&i| i != winner && all[i].knows.kinds().into_iter().any(|(k, h)| k == kind && h))
            .collect();
        if !holders.is_empty() {
            loses.push(kind);
            for i in holders {
                if holder.is_none_or(|h| all[i].knows.count() > all[h].knows.count()) {
                    holder = Some(i);
                }
            }
        }
    }
    Choice { index: winner, why, loses, holder }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pixels: f64, bytes: f64, sharp: f64, clip: f64, blocks: f64) -> Option<Measures> {
        Some(Measures { pixels, bytes, sharp, clip, blocks, detail: None, knows: Knows::default() })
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

    const NATIVE: [f64; STEPS.len()] = [0.107, 0.195, 0.269, 0.333, 0.44, 0.528, 0.667];
    const ENLARGED_TWICE: [f64; STEPS.len()] = [0.0, 0.0, 0.01, 0.02, 0.1, 0.2, 0.4];

    fn with(mut m: Measures, detail: [f64; STEPS.len()], knows: Knows) -> Option<Measures> {
        m.detail = Some(detail);
        m.knows = knows;
        Some(m)
    }

    fn plain(pixels: f64) -> Measures {
        m(pixels, pixels / 10.0, 300.0, 0.0, 0.0).unwrap()
    }

    #[test]
    fn pixels_that_hold_no_more_detail_do_not_make_a_picture_larger() {
        let original = with(plain(4e6), NATIVE, Knows::default());
        let enlarged = with(plain(16e6), ENLARGED_TWICE, Knows::default());
        for group in [[original, enlarged], [enlarged, original]] {
            let at = if group[0] == original { 0 } else { 1 };
            let choice = choose(&group, &[400_000, 1_600_000]);
            assert_eq!(choice.index, at);
            assert_eq!(choice.why, vec![Why::Enlarged]);
        }
    }

    #[test]
    fn pixels_that_hold_detail_still_count() {
        let small = with(plain(1e6), NATIVE, Knows::default());
        let big = with(plain(4e6), NATIVE, Knows::default());
        let choice = choose(&[small, big], &[100_000, 400_000]);
        assert_eq!((choice.index, choice.why), (1, vec![Why::Larger]));
    }

    #[test]
    fn of_two_of_equal_quality_the_one_that_still_knows_the_date_and_place_wins() {
        let lost = with(plain(4e6), NATIVE, Knows::default());
        let kept = with(plain(4e6), NATIVE, Knows { taken: true, camera: true, place: true });
        let choice = choose(&[lost, kept], &[400_000, 400_000]);
        assert_eq!(choice.index, 1);
        assert_eq!(choice.why, vec![Why::Keeps(Known::Taken), Why::Keeps(Known::Camera), Why::Keeps(Known::Place)]);
        assert!(choice.loses.is_empty());
    }

    #[test]
    fn a_better_picture_that_lost_the_date_is_chosen_and_the_suggestion_names_who_has_it() {
        let better = with(plain(4e6), NATIVE, Knows::default());
        let knows = with(plain(1e6), NATIVE, Knows { taken: true, camera: false, place: true });
        let choice = choose(&[better, knows], &[400_000, 100_000]);
        assert_eq!(choice.index, 0);
        assert_eq!((choice.loses, choice.holder), (vec![Known::Taken, Known::Place], Some(1)));
    }

    #[test]
    fn nothing_is_said_about_what_a_picture_knows_when_nothing_is_lost() {
        let a = with(plain(4e6), NATIVE, Knows { taken: true, camera: false, place: false });
        let b = with(plain(1e6), NATIVE, Knows { taken: true, camera: false, place: false });
        let choice = choose(&[a, b], &[400_000, 100_000]);
        assert!(choice.loses.is_empty() && choice.holder.is_none());
    }

    #[test]
    fn the_detail_of_a_picture_is_low_when_it_was_only_enlarged() {
        // A picture of fine, random texture, then the same enlarged twice with the plain bicubic filter.
        let (side, mut seed) = (320usize, 12345u32);
        let mut texture = vec![0u8; side * side * 3];
        for v in texture.iter_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *v = (seed >> 24) as u8;
        }
        let native = Picture { width: side, height: side, rgb: texture.clone() };
        let big = image::imageops::resize(
            &image::RgbImage::from_raw(side as u32, side as u32, texture).unwrap(),
            2 * side as u32,
            2 * side as u32,
            image::imageops::FilterType::CatmullRom,
        );
        let enlarged = Picture { width: 2 * side, height: 2 * side, rgb: big.into_raw() };
        let (a, b) = (detail(&native).unwrap(), detail(&enlarged).unwrap());
        let at_two = STEPS.iter().position(|s| *s == 2.0).unwrap();
        assert!(a[at_two] > 0.2, "real texture loses a lot going down by 2: {a:?}");
        assert!(b[at_two] < 0.12, "an enlarged picture loses almost nothing going down by 2: {b:?}");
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
