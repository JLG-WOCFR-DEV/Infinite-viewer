//! `similarity-lab`: see `scripts/similarity-lab.py`, which adds the provenance and writes the report.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use image::{Rgb, RgbImage, imageops};
use serde_json::{Value, json};
use similarity_lab::corpus::{self, Photo, Role};
use similarity_lab::evaluate::{Data, Variant, quality};
use similarity_lab::features::{Features, histogram, perceptual_hash};
use similarity_lab::picture::{EDGE, thumbnail, variants};
use similarity_lab::{LabError, Result};

const USAGE: &str = "usage: similarity-lab quality|timing|sheets --root <folder> --manifest <tsv> --groups <tsv> \
                     [--threads <n>] [--samples <n>] [--out <folder>]";
/// Generated variants start from a larger thumbnail, so that a crop keeps its detail.
const VARIANT_EDGE: u32 = 1024;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let outcome = run(&arguments).and_then(|value| {
        writeln!(std::io::stdout().lock(), "{value}")?;
        Ok(())
    });
    if let Err(error) = outcome {
        let _ = writeln!(std::io::stderr().lock(), "similarity-lab: {error}");
        std::process::exit(1);
    }
}

fn option<'a>(arguments: &'a [String], name: &str) -> Option<&'a str> {
    let index = arguments.iter().position(|argument| argument == name)?;
    arguments.get(index + 1).map(String::as_str)
}

fn number(arguments: &[String], name: &str, default: usize) -> Result<usize> {
    option(arguments, name).map_or(Ok(default), |value| {
        value
            .parse()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| LabError::Usage(format!("{name} takes a positive integer")))
    })
}

fn run(arguments: &[String]) -> Result<Value> {
    let path = |name| {
        option(arguments, name)
            .map(PathBuf::from)
            .ok_or_else(|| LabError::Usage(USAGE.to_owned()))
    };
    let root = path("--root")?;
    let read = |name| Ok::<_, LabError>(std::fs::read_to_string(path(name)?)?);
    let photos = corpus::read(&read("--manifest")?, &read("--groups")?)?;
    match arguments.first().map(String::as_str) {
        Some("quality") => measure_quality(&root, &photos, number(arguments, "--threads", 4)?),
        Some("timing") => measure_timing(&root, &photos, number(arguments, "--samples", 200)?),
        Some("sheets") => contact_sheets(&root, &photos, &path("--out")?),
        _ => Err(LabError::Usage(USAGE.to_owned())),
    }
}

fn load(root: &Path, photo: &Photo, edge: u32) -> Result<RgbImage> {
    let path = root.join(&photo.file);
    let extension = path.extension().and_then(|extension| extension.to_str());
    thumbnail(&std::fs::read(&path)?, extension, edge)
}

#[cfg(target_os = "macos")]
fn print(picture: &RgbImage) -> Result<Option<Vec<f32>>> {
    similarity_lab::feature_print::feature_print(picture).map(Some)
}

#[cfg(not(target_os = "macos"))]
fn print(_picture: &RgbImage) -> Result<Option<Vec<f32>>> {
    Ok(None)
}

fn describe(picture: &RgbImage) -> Result<Features> {
    Ok(Features {
        hash: perceptual_hash(picture),
        histogram: histogram(picture),
        print: print(picture)?,
    })
}

/// `work` on every item over `threads` threads, results in the order of the items.
fn parallel<T: Send>(
    count: usize,
    threads: usize,
    work: impl Fn(usize) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, Result<T>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= count {
                            return done;
                        }
                        done.push((index, work(index)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .filter_map(|worker| worker.join().ok())
            .flatten()
            .collect()
    });
    if done.len() != count {
        return Err(LabError::Usage("a worker thread stopped".to_owned()));
    }
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

fn measure_quality(root: &Path, photos: &[Photo], threads: usize) -> Result<Value> {
    let described = parallel(photos.len(), threads, |index| {
        let photo = &photos[index];
        if photo.role != Role::Isolated {
            return Ok((describe(&load(root, photo, EDGE)?)?, Vec::new()));
        }
        let made = variants(&load(root, photo, VARIANT_EDGE)?, index as u64)
            .into_iter()
            .map(|(kind, picture)| {
                Ok(Variant {
                    source: index,
                    kind,
                    features: describe(&picture)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((describe(&load(root, photo, EDGE)?)?, made))
    })?;
    let (features, made): (Vec<Features>, Vec<Vec<Variant>>) = described.into_iter().unzip();
    let variants: Vec<Variant> = made.into_iter().flatten().collect();
    let test = corpus::test_half(photos);
    Ok(quality(Data {
        photos,
        features: &features,
        variants: &variants,
        test: &test,
    }))
}

/// Milliseconds of each step, one photo at a time, over photos spread across the corpus.
fn measure_timing(root: &Path, photos: &[Photo], samples: usize) -> Result<Value> {
    let samples = samples.min(photos.len());
    let started = Instant::now();
    let first = load(root, &photos[0], EDGE)?;
    let cold = Instant::now();
    let length = print(&first)?.map_or(0, |values| values.len());
    let cold = milliseconds(cold);
    let (mut decode, mut classical, mut vision, mut total) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for index in (0..samples).map(|sample| sample * photos.len() / samples) {
        let start = Instant::now();
        let picture = load(root, &photos[index], EDGE)?;
        decode.push(milliseconds(start));
        let step = Instant::now();
        std::hint::black_box((perceptual_hash(&picture), histogram(&picture)));
        classical.push(milliseconds(step));
        let step = Instant::now();
        std::hint::black_box(print(&picture)?);
        vision.push(milliseconds(step));
        total.push(milliseconds(start) - classical.last().copied().unwrap_or(0.0));
    }
    Ok(json!({
        "durationS": started.elapsed().as_secs_f64(),
        "visionFirstCallMs": cold,
        "visionElements": length,
        "readAndDecodeMs": decode,
        "classicalMs": classical,
        "visionMs": vision,
        "decodeAndVisionMs": total,
    }))
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Contact sheets of the phone photos, by camera then time, for the annotation by eye. A white bar opens each run of
/// photos less than a minute apart. `index.tsv` says which photo is in which cell.
fn contact_sheets(root: &Path, photos: &[Photo], out: &Path) -> Result<Value> {
    const CELL: u32 = 250;
    const GAP: u32 = 6;
    const COLUMNS: usize = 8;
    const ROWS: usize = 6;
    std::fs::create_dir_all(out)?;
    let mut shown: Vec<&Photo> = photos
        .iter()
        .filter(|photo| matches!(photo.role, Role::Series | Role::Isolated))
        .collect();
    shown.sort_by_key(|photo| (photo.role, &photo.unit, photo.captured_at_ms));
    // Each run starts a row when it would not fit in what is left of the current one.
    let starts_run = |index: usize| {
        index == 0 || {
            let (before, photo) = (shown[index - 1], shown[index]);
            let gap = photo
                .captured_at_ms
                .zip(before.captured_at_ms)
                .map_or(i64::MAX, |(a, b)| a - b);
            before.role != photo.role || before.unit != photo.unit || !(0..=60_000).contains(&gap)
        }
    };
    let mut cells: Vec<(usize, usize, bool)> = Vec::new();
    let mut slot = 0;
    for index in 0..shown.len() {
        let first = starts_run(index);
        if first {
            let length = 1
                + (index + 1..shown.len())
                    .take_while(|next| !starts_run(*next))
                    .count();
            if slot % COLUMNS + length > COLUMNS {
                slot = slot.next_multiple_of(COLUMNS);
            }
        }
        cells.push((index, slot, first));
        slot += 1;
    }
    let pictures = parallel(shown.len(), 6, |index| load(root, shown[index], CELL))?;
    let page = COLUMNS * ROWS;
    let mut listing = String::from("sheet\trow\tcolumn\trun_start\tid\n");
    let side = |cells: usize| u32::try_from(cells).unwrap_or(0) * (CELL + GAP);
    let count = slot.div_ceil(page);
    for sheet in 0..count {
        let mut canvas = RgbImage::from_pixel(side(COLUMNS), side(ROWS), Rgb([24; 3]));
        for (index, slot, first) in cells.iter().filter(|(_, slot, _)| slot / page == sheet) {
            let (row, column) = (slot % page / COLUMNS, slot % COLUMNS);
            let (x, y) = (side(column), side(row));
            imageops::replace(
                &mut canvas,
                &pictures[*index],
                i64::from(x + GAP),
                i64::from(y + GAP),
            );
            if *first {
                let bar = RgbImage::from_pixel(GAP - 1, CELL + GAP, Rgb([255; 3]));
                imageops::replace(&mut canvas, &bar, i64::from(x), i64::from(y));
            }
            let _ = std::fmt::Write::write_fmt(
                &mut listing,
                format_args!("{sheet}\t{row}\t{column}\t{first}\t{}\n", shown[*index].id),
            );
        }
        canvas.save(out.join(format!("sheet-{sheet:02}.jpg")))?;
    }
    std::fs::write(out.join("index.tsv"), listing)?;
    Ok(json!({ "sheets": count, "photos": shown.len() }))
}
