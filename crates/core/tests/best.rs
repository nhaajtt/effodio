//! Which picture of a group of near copies is chosen: made-up groups from free photographs (the original shrunk, blurred,
//! over-exposed or heavily compressed; the original must win), and groups judged by eye beforehand. A measurement, run on
//! purpose: `EFFODIO_PHOTOS=<folder of originals> EFFODIO_JUDGED=<folder with judged.json and its groups>`.

use effodio_core::best::{choose, choose_with, from_info, Measures};
use effodio_core::insight::look;
use effodio_core::readers::images;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{blur, resize, FilterType};
use image::{DynamicImage, ImageBuffer, Rgb, RgbImage};
use std::path::{Path, PathBuf};

fn save(picture: &RgbImage, path: &Path, quality: u8) {
    let mut out = std::fs::File::create(path).unwrap();
    JpegEncoder::new_with_quality(&mut out, quality).encode_image(&DynamicImage::ImageRgb8(picture.clone())).unwrap();
}

thread_local! {
    /// A file is measured once, however many groups it is in.
    static KEPT: std::cell::RefCell<std::collections::HashMap<PathBuf, (Option<Measures>, u64)>> = Default::default();
}

fn measured(path: &Path) -> (Option<Measures>, u64) {
    if let Some(known) = KEPT.with(|kept| kept.borrow().get(path).copied()) {
        return known;
    }
    let result = measure_file(path);
    KEPT.with(|kept| kept.borrow_mut().insert(path.to_path_buf(), result));
    result
}

fn measure_file(path: &Path) -> (Option<Measures>, u64) {
    let picture = images::load(path).unwrap();
    // What the program reads of a file: what the camera wrote, then the look of the picture.
    let mut info = images::exif(path);
    look(&picture, &mut info);
    let bytes = std::fs::metadata(path).unwrap().len();
    (from_info(&serde_json::Value::Object(info).to_string(), bytes), bytes)
}

fn pick(files: &[PathBuf]) -> (usize, Vec<&'static str>) {
    let all: Vec<_> = files.iter().map(|f| measured(f)).collect();
    let measures: Vec<_> = all.iter().map(|m| m.0).collect();
    let bytes: Vec<_> = all.iter().map(|m| m.1).collect();
    let choice = choose(&measures, &bytes);
    (choice.index, choice.why.iter().map(|w| w.code()).collect())
}

#[test]
#[ignore = "a measurement, run on purpose"]
fn the_original_wins_its_made_up_groups() {
    let Ok(folder) = std::env::var("EFFODIO_PHOTOS") else { return };
    let work = tempfile::tempdir().unwrap();
    let mut originals: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jpg"))
        .collect();
    originals.sort();
    let kinds = ["shrunk", "blurred", "over-exposed", "compressed"];
    let mut right = [0usize; 4];
    let mut total = [0usize; 4];
    let (mut mixed_right, mut mixed_total) = (0, 0);
    let mut wrong: Vec<String> = Vec::new();
    for (n, original) in originals.iter().enumerate() {
        let rgb: RgbImage = images::load(original)
            .map(|p| ImageBuffer::<Rgb<u8>, _>::from_raw(p.width as u32, p.height as u32, p.rgb).unwrap())
            .unwrap();
        let (w, h) = rgb.dimensions();
        let copy = |name: &str| work.path().join(format!("{n:03}-{name}.jpg"));
        let shrunk = resize(&rgb, w / 2, h / 2, FilterType::Triangle);
        save(&shrunk, &copy("shrunk"), 90);
        save(&blur(&rgb, 2.5), &copy("blurred"), 92);
        let mut over = rgb.clone();
        for p in over.pixels_mut() {
            for c in p.0.iter_mut() {
                *c = ((*c as f32) * 1.7 + 25.0).min(255.0) as u8;
            }
        }
        save(&over, &copy("over-exposed"), 92);
        save(&rgb, &copy("compressed"), 18);
        // The original is saved again like its copies, so that none of them has the advantage of another encoder.
        let original = &copy("original");
        save(&rgb, original, 92);
        let mut all = vec![original.clone()];
        for (k, kind) in kinds.iter().enumerate() {
            // The original takes a different place in the group each time, so that no place is favoured.
            let mut group = vec![original.clone(), copy(kind)];
            if (n + k) % 2 == 1 {
                group.reverse();
            }
            let (at, why) = pick(&group);
            total[k] += 1;
            if group[at] == *original {
                right[k] += 1;
            } else {
                wrong.push(format!("{n:03} {kind}: chose the copy ({why:?})"));
            }
            all.push(copy(kind));
        }
        all.rotate_left(n % 5);
        let (at, _) = pick(&all);
        mixed_total += 1;
        if all[at] == *original {
            mixed_right += 1;
        }
    }
    for k in 0..4 {
        eprintln!("RESULT {}: {} of {} right", kinds[k], right[k], total[k]);
    }
    eprintln!("RESULT five in a group: {mixed_right} of {mixed_total} right");
    eprintln!("RESULT groups made: {}", total.iter().sum::<usize>());
    for line in wrong.iter().take(40) {
        eprintln!("WRONG {line}");
    }
}

#[derive(serde::Deserialize)]
struct Judged {
    group: String,
    files: Vec<String>,
    best: usize,
}

#[test]
#[ignore = "a measurement, run on purpose"]
fn the_choice_against_groups_judged_by_eye() {
    let Ok(folder) = std::env::var("EFFODIO_JUDGED") else { return };
    let folder = PathBuf::from(folder);
    let judged: Vec<Judged> = serde_json::from_slice(&std::fs::read(folder.join("judged.json")).unwrap()).unwrap();
    let mut right = 0;
    for group in &judged {
        let files: Vec<PathBuf> = group.files.iter().map(|f| folder.join(f)).collect();
        let (at, why) = pick(&files);
        if at == group.best {
            right += 1;
        }
        eprintln!("GROUP {} eye {} chosen {} {:?}", group.group, group.best, at, why);
    }
    eprintln!("RESULT judged by eye: {right} of {} right", judged.len());
}

// ---- Enlarged copies, and what a file still knows

/// Puts the EXIF of a camera into a JPEG: when it was taken, with what, and where (a made-up place).
fn with_exif(jpeg: &[u8], taken: &str, make: &str, model: &str, latitude: f64, longitude: f64) -> Vec<u8> {
    type Entry = (u16, u16, u32, Vec<u8>);
    fn ascii(text: &str) -> Vec<u8> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        bytes
    }
    fn long(value: u32) -> Vec<u8> {
        value.to_be_bytes().to_vec()
    }
    fn degrees(value: f64) -> Vec<u8> {
        let (d, m) = (value.abs().floor(), (value.abs().fract() * 60.0).floor());
        let s = ((value.abs() * 60.0 - d * 60.0 - m) * 60.0 * 100.0).round();
        [(d as u32, 1u32), (m as u32, 1), (s as u32, 100)]
            .iter()
            .flat_map(|(a, b)| [a.to_be_bytes(), b.to_be_bytes()].concat())
            .collect()
    }
    // One directory of the TIFF block, and the data its entries point to, as it lies at `start`.
    fn directory(entries: &[Entry], start: usize) -> Vec<u8> {
        let table = 2 + 12 * entries.len() + 4;
        let (mut out, mut data) = (Vec::new(), Vec::new());
        out.extend((entries.len() as u16).to_be_bytes());
        for (tag, kind, count, value) in entries {
            out.extend(tag.to_be_bytes());
            out.extend(kind.to_be_bytes());
            out.extend(count.to_be_bytes());
            if value.len() <= 4 {
                let mut inline = value.clone();
                inline.resize(4, 0);
                out.extend(inline);
            } else {
                out.extend(((start + table + data.len()) as u32).to_be_bytes());
                data.extend(value);
                if data.len() % 2 == 1 {
                    data.push(0);
                }
            }
        }
        out.extend([0, 0, 0, 0]);
        out.extend(data);
        out
    }
    let zero = |text: &str| -> (u32, Vec<u8>) {
        let bytes = ascii(text);
        (bytes.len() as u32, bytes)
    };
    let first = |exif: u32, gps: u32| -> Vec<Entry> {
        let (make_n, make_v) = zero(make);
        let (model_n, model_v) = zero(model);
        vec![
            (0x010F, 2, make_n, make_v),
            (0x0110, 2, model_n, model_v),
            (0x8769, 4, 1, long(exif)),
            (0x8825, 4, 1, long(gps)),
        ]
    };
    let (taken_n, taken_v) = zero(taken);
    let exif_entries: Vec<Entry> = vec![(0x9003, 2, taken_n, taken_v)];
    let gps_entries: Vec<Entry> = vec![
        (0x0001, 2, 2, ascii(if latitude < 0.0 { "S" } else { "N" })),
        (0x0002, 5, 3, degrees(latitude)),
        (0x0003, 2, 2, ascii(if longitude < 0.0 { "W" } else { "E" })),
        (0x0004, 5, 3, degrees(longitude)),
    ];
    let first_len = directory(&first(0, 0), 8).len();
    let exif_at = 8 + first_len;
    let gps_at = exif_at + directory(&exif_entries, exif_at).len();
    let mut tiff = b"MM\0\x2A\0\0\0\x08".to_vec();
    tiff.extend(directory(&first(exif_at as u32, gps_at as u32), 8));
    tiff.extend(directory(&exif_entries, exif_at));
    tiff.extend(directory(&gps_entries, gps_at));
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(((app1.len() + 2) as u16).to_be_bytes());
    out.extend(app1);
    out.extend(&jpeg[2..]);
    out
}

fn unsharp(picture: &RgbImage) -> RgbImage {
    image::imageops::unsharpen(picture, 2.0, 2)
}

fn rgb_of(path: &Path) -> RgbImage {
    images::load(path)
        .map(|p| ImageBuffer::<Rgb<u8>, _>::from_raw(p.width as u32, p.height as u32, p.rgb).unwrap())
        .unwrap()
}

fn originals_in(folder: &str) -> Vec<PathBuf> {
    let mut originals: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jpg"))
        .collect();
    originals.sort();
    originals
}

#[test]
#[ignore = "a measurement, run on purpose"]
fn the_exif_the_test_writes_is_read_back() {
    let Ok(folder) = std::env::var("EFFODIO_PHOTOS") else { return };
    let work = tempfile::tempdir().unwrap();
    let original = originals_in(&folder).remove(0);
    let file = work.path().join("with.jpg");
    save(&rgb_of(&original), &file, 92);
    let bytes = with_exif(&std::fs::read(&file).unwrap(), "2019:07:04 10:20:30", "Made", "Up 7", 10.77, 106.7);
    std::fs::write(&file, bytes).unwrap();
    let info = images::exif(&file);
    assert_eq!(info["taken"], "2019-07-04 10:20:30");
    assert_eq!(info["camera"], "Made Up 7");
    assert!(
        (info["lat"].as_f64().unwrap() - 10.77).abs() < 0.01 && (info["lon"].as_f64().unwrap() - 106.7).abs() < 0.01
    );
    let loaded = images::load(&file).unwrap();
    assert!(loaded.width > 100, "the picture still opens");
}

const LIMITS: [f64; 7] = [0.0, 0.1, 0.15, 0.2, 0.25, 0.3, 0.35];

/// Every kind of copy of one original, each against it: shrunk, blurred, over-exposed and compressed (the first four), then
/// enlarged by bicubic, Lanczos and sharpened filters at 1.5 and at 2 times, and the original with all ten at once.
/// For each limit of how little detail makes the extra pixels count for nothing: per group, whether the original won.
fn one_photo(n: usize, original_path: &Path, names: &[String]) -> Vec<(usize, [bool; LIMITS.len()], String)> {
    let work = tempfile::tempdir().unwrap();
    let rgb = rgb_of(original_path);
    let (w, h) = rgb.dimensions();
    let original = work.path().join("original.jpg");
    save(&rgb, &original, 92);
    let mut copies: Vec<PathBuf> = Vec::new();
    let mut make = |picture: &RgbImage, quality: u8| {
        let copy = work.path().join(format!("{}.jpg", copies.len()));
        save(picture, &copy, quality);
        copies.push(copy);
    };
    make(&resize(&rgb, w / 2, h / 2, FilterType::Triangle), 90);
    make(&blur(&rgb, 2.5), 92);
    let mut over = rgb.clone();
    for p in over.pixels_mut() {
        for c in p.0.iter_mut() {
            *c = ((*c as f32) * 1.7 + 25.0).min(255.0) as u8;
        }
    }
    make(&over, 92);
    make(&rgb, 18);
    for f in [1.5f32, 2.0] {
        for (filter, sharp) in
            [(FilterType::CatmullRom, false), (FilterType::Lanczos3, false), (FilterType::CatmullRom, true)]
        {
            let mut big = resize(&rgb, (w as f32 * f) as u32, (h as f32 * f) as u32, filter);
            if sharp {
                big = unsharp(&big);
            }
            make(&big, 92);
        }
    }
    let mut groups: Vec<(usize, Vec<PathBuf>)> = Vec::new();
    for (k, copy) in copies.iter().enumerate() {
        let mut group = vec![original.clone(), copy.clone()];
        if (n + k) % 2 == 1 {
            group.reverse();
        }
        groups.push((k, group));
    }
    let mut all = vec![original.clone()];
    all.extend(copies.iter().cloned());
    let turn = n % all.len();
    all.rotate_left(turn);
    groups.push((names.len() - 1, all));
    groups
        .into_iter()
        .map(|(kind, group)| {
            let measured: Vec<_> = group.iter().map(|f| measured(f)).collect();
            let measures: Vec<_> = measured.iter().map(|m| m.0).collect();
            let bytes: Vec<_> = measured.iter().map(|m| m.1).collect();
            let mut won = [false; LIMITS.len()];
            let mut said = String::new();
            for (at, limit) in LIMITS.iter().enumerate() {
                let choice = choose_with(&measures, &bytes, *limit);
                won[at] = group[choice.index] == original;
                if *limit == 0.2 && !won[at] {
                    said = format!(
                        "{n:03} {}: chose a copy ({:?})",
                        names[kind],
                        choice.why.iter().map(|w| w.code()).collect::<Vec<_>>()
                    );
                }
            }
            (kind, won, said)
        })
        .collect()
}

/// The original has to be chosen against every kind of copy, for each limit. `EFFODIO_HALF=first|second|all` picks which
/// of the photographs are used, so that a limit tuned on one half can be reported on the other.
#[test]
#[ignore = "a measurement, run on purpose"]
fn the_original_wins_against_every_kind_of_copy() {
    let Ok(folder) = std::env::var("EFFODIO_PHOTOS") else { return };
    let half = std::env::var("EFFODIO_HALF").unwrap_or_else(|_| "all".into());
    let originals = originals_in(&folder);
    let range = match half.as_str() {
        "first" => 0..originals.len() / 2,
        "second" => originals.len() / 2..originals.len(),
        _ => 0..originals.len(),
    };
    let mut names: Vec<String> = ["shrunk", "blurred", "over-exposed", "compressed"].map(String::from).to_vec();
    for f in [1.5f32, 2.0] {
        for name in ["bicubic", "lanczos", "sharpened"] {
            names.push(format!("{name} x{f}"));
        }
    }
    names.push("the original with all ten copies".into());
    // At most eight at a time, as the lane of these measurements allows.
    use rayon::prelude::*;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(8).build().unwrap();
    let results: Vec<_> =
        pool.install(|| range.clone().into_par_iter().map(|n| one_photo(n, &originals[n], &names)).collect());
    let kinds = names.len();
    let mut right = vec![[0usize; LIMITS.len()]; kinds];
    let mut total = vec![0usize; kinds];
    let mut wrong = Vec::new();
    for photo in results {
        for (kind, won, said) in photo {
            total[kind] += 1;
            for (at, w) in won.iter().enumerate() {
                right[kind][at] += *w as usize;
            }
            if !said.is_empty() {
                wrong.push(said);
            }
        }
    }
    for (at, limit) in LIMITS.iter().enumerate() {
        let sum = |from: usize, to: usize| -> String {
            format!("{} of {}", (from..to).map(|k| right[k][at]).sum::<usize>(), total[from..to].iter().sum::<usize>())
        };
        eprintln!(
            "RESULT limit {limit}: old four {} | enlarged {} | with all ten {} | per kind: {}",
            sum(0, 4),
            sum(4, kinds - 1),
            sum(kinds - 1, kinds),
            (0..kinds).map(|k| format!("{} {}/{}", names[k], right[k][at], total[k])).collect::<Vec<_>>().join("; ")
        );
    }
    wrong.sort();
    for line in wrong.iter().take(80) {
        eprintln!("WRONG (limit 0.2) {line}");
    }
}

/// What the file knows. The originals get a date, a camera and a place; copies from messengers and editors have lost
/// them. With pictures of equal quality the one that still knows wins; a better picture that lost them is still chosen,
/// and the suggestion names the file that still has them.
#[test]
#[ignore = "a measurement, run on purpose"]
fn the_file_that_still_knows_its_date_and_place() {
    let Ok(folder) = std::env::var("EFFODIO_PHOTOS") else { return };
    let work = tempfile::tempdir().unwrap();
    let originals = originals_in(&folder);
    let names = [
        "equal quality, one lost them",
        "messenger copy (smaller, compressed)",
        "better one lost them",
        "nobody has them",
    ];
    let mut right = [0usize; 4];
    let mut warned = [0usize; 4];
    let mut warned_right = [0usize; 4];
    let mut wrong = Vec::new();
    for (n, original) in originals.iter().enumerate() {
        let rgb = rgb_of(original);
        let (w, h) = rgb.dimensions();
        let plain = work.path().join(format!("{n:03}-plain.jpg"));
        save(&rgb, &plain, 92);
        let known = work.path().join(format!("{n:03}-known.jpg"));
        std::fs::write(
            &known,
            with_exif(&std::fs::read(&plain).unwrap(), "2019:07:04 10:20:30", "Made", "Up 7", 10.77, 106.7),
        )
        .unwrap();
        let messenger = work.path().join(format!("{n:03}-messenger.jpg"));
        save(&resize(&rgb, w * 3 / 4, h * 3 / 4, FilterType::Triangle), &messenger, 70);
        let small_known = work.path().join(format!("{n:03}-small-known.jpg"));
        let small_plain = work.path().join(format!("{n:03}-small.jpg"));
        save(&resize(&rgb, w / 2, h / 2, FilterType::Triangle), &small_plain, 88);
        std::fs::write(
            &small_known,
            with_exif(&std::fs::read(&small_plain).unwrap(), "2019:07:04 10:20:30", "Made", "Up 7", 10.77, 106.7),
        )
        .unwrap();
        // (the group, the one that must be chosen, the one that holds what the pick lost, if any)
        let cases: [(Vec<PathBuf>, usize, Option<usize>); 4] = [
            (vec![plain.clone(), known.clone()], 1, None),
            (vec![known.clone(), messenger.clone()], 0, None),
            (vec![plain.clone(), small_known.clone()], 0, Some(1)),
            (vec![plain.clone(), small_plain.clone()], 0, None),
        ];
        for (k, (mut group, mut want, mut holder)) in cases.into_iter().enumerate() {
            if (n + k) % 2 == 1 {
                group.reverse();
                want = 1 - want;
                holder = holder.map(|h| 1 - h);
            }
            let all: Vec<_> = group.iter().map(|f| measured(f)).collect();
            let measures: Vec<_> = all.iter().map(|m| m.0).collect();
            let bytes: Vec<_> = all.iter().map(|m| m.1).collect();
            let choice = choose(&measures, &bytes);
            if choice.index == want {
                right[k] += 1;
            } else {
                wrong.push(format!("{n:03} {}: chose {} ({:?})", names[k], choice.index, choice.why));
            }
            let said = !choice.loses.is_empty();
            warned[k] += said as usize;
            if said && choice.holder == holder {
                warned_right[k] += 1;
            }
        }
    }
    for k in 0..4 {
        eprintln!(
            "RESULT {}: {} of {} right; warning given {}, naming the right file {}",
            names[k],
            right[k],
            originals.len(),
            warned[k],
            warned_right[k]
        );
    }
    for line in wrong.iter().take(40) {
        eprintln!("WRONG {line}");
    }
}
