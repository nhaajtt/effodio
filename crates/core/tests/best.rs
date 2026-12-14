//! Which picture of a group of near copies is chosen: made-up groups from free photographs (the original shrunk, blurred,
//! over-exposed or heavily compressed; the original must win), and groups judged by eye beforehand. A measurement, run on
//! purpose: `EFFODIO_PHOTOS=<folder of originals> EFFODIO_JUDGED=<folder with judged.json and its groups>`.

use effodio_core::best::{choose, from_info, Measures};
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

fn measured(path: &Path) -> (Option<Measures>, u64) {
    let picture = images::load(path).unwrap();
    let mut info = serde_json::Map::new();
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
