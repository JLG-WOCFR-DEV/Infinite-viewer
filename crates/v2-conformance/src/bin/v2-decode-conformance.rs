//! Decode conformance harness (phase 2 plan, P2.0 item 3).
//!
//! ```text
//! v2-decode-conformance run [--manifest <path>] [--corpus <root>]   JSON report on stdout
//! v2-decode-conformance fixtures <directory>                          writes the fixtures and fixtures.json
//! v2-decode-conformance staged <root>...                              the worker's path against the one-step decode
//! v2-decode-conformance hashes <root>...                              one `<file name> <SHA-256 or refused>` line per file
//! ```
//!
//! `run` decodes every synthetic fixture with each decoder and measures it, then, when a corpus root is given
//! (`--corpus` or `INFINITE_VIEWER_V2_CORPUS`), checks each manifest file's SHA-256, decodes it and compares it
//! with its `reference` entry. The report names files by their manifest path only: no local path, no pixels.
//! `scripts/v2-decode-conformance.py` adds the git SHA and the machine identity and writes it under `artifacts/`.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use atlas_color_core::lab::{delta_e2000, lab_from_linear};
use atlas_color_core::matrix::{Rgb, mul_vec};
use atlas_color_core::primaries::{Primaries, conversion};
use atlas_color_core::transfer::{pq_eotf_nits, srgb_eotf, srgb_oetf};
use atlas_media_protocol::{MAX_PREVIEW_EDGE, MediaSource};
use atlas_media_worker::decode_preview;
use decoded_image::{DecodedImage, f16};
use media_decode::Limits;
use preview_cache::{PreviewCache, PreviewKey, Stored, preview_size};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use v2_conformance::staged::Staging;
use v2_conformance::{
    DELTA_E2000_MAX, Fixture, GENERATOR_VERSION, LUMINANCE_ERROR_MAX, WorkingImage, fixtures,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
/// Fixtures meeting every criterion, and fixtures measured, per decoder.
type Passes = BTreeMap<&'static str, (usize, usize)>;

/// Relative errors divide by at least this, so that noise near black does not swamp the mean.
const RELATIVE_ERROR_FLOOR: f64 = 0.05;
/// Corpus files that hold the same two renditions with the base swapped: an SDR base, then an HDR base.
const GAIN_MAP_PAIRS: [(&str, &str); 1] = [("R3-seine-sdr-gainmap", "R3-seine-hdr-gainmap")];
/// 1.0 in the working space.
const REFERENCE_WHITE_NITS: f64 = 203.0;
/// Corpus files of the same picture, for those `ImageIO` cannot be the reference of: it reads 12-bit AV1 as black, 10-bit
/// RGB TIFF as noise, and adapts the white of XYZ `OpenEXR`.
const SIBLINGS: [(&str, &str); 3] = [
    ("R3-fox-12bpc-420", "R3-fox-10bpc-420"),
    ("R6-tiff-rgb-contig-10", "R6-tiff-rgb-contig-16"),
    ("R6-exr-xyz-yc", "R6-exr-rec709-yc"),
];
/// The candidates of decision D13.
const CACHE_EDGES: [u32; 3] = [1_024, 2_048, 3_072];
/// Corpus photos the cache benchmark uses: files as a camera writes them.
const CACHE_PHOTOS: [(&str, &str); 3] = [
    (
        "pixel-01",
        "R2/ultra-hdr-samples/Ultra_HDR_Samples_Originals_01.jpg",
    ),
    (
        "pixel-03",
        "R2/ultra-hdr-samples/Ultra_HDR_Samples_Originals_03.jpg",
    ),
    (
        "pixel-05",
        "R2/ultra-hdr-samples/Ultra_HDR_Samples_Originals_05.jpg",
    ),
];
const CACHE_BENCH_SCHEMA: &str = "infinite-viewer/v2/cache-bench@1";
const REPORT_SCHEMA: &str = "infinite-viewer/v2/decode-conformance@1";
const BENCH_SCHEMA: &str = "infinite-viewer/v2/decode-bench@1";
const DECODERS: [(&str, &str); 4] = [
    (
        "reference",
        "Full-precision read of the fixture samples with the generator's own knowledge; must be exact.",
    ),
    (
        "v2-color",
        "P2.1 colour management: the full-precision samples converted from the file's own declarations (cICP, \
         ICC, sRGB chunk, OpenEXR chromaticities) by color-management, without the codecs.",
    ),
    (
        "v2-decode",
        "P2.2 v2 decoders (media-decode): the file's bytes to an f16 DecodedImage in the working space.",
    ),
    (
        "v1-8bit",
        "The frozen V1 media-worker preview the viewer shows (decode_preview, 4096 px edge): RGBA 8-bit sRGB, read \
         back as sRGB.",
    ),
];

/// An RGBA 8-bit image, row-major, without padding.
struct Rgba8 {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
}

/// Every file under `roots`, sorted.
fn files_under(roots: &[String]) -> Result<Vec<PathBuf>> {
    fn walk(directory: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.is_dir() {
                walk(&path, out)?;
            } else {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for root in roots {
        walk(Path::new(root), &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// Lot B2: decodes every file under `roots` as the worker does, staged and converted in place, and in one step,
/// and fails when a file differs. A file is named by its name only, and only when it differs.
fn staged(roots: &[String]) -> Result<()> {
    if roots.is_empty() {
        return Err("staged needs at least one root".into());
    }
    let (mut same, mut refused, mut different) = (0_usize, 0_usize, 0_usize);
    for path in files_under(roots)? {
        let extension = path.extension().and_then(|extension| extension.to_str());
        match v2_conformance::staged::compare(&fs::read(&path)?, extension) {
            Staging::Same => same += 1,
            Staging::RefusedByBoth => refused += 1,
            Staging::Differs(what) => {
                different += 1;
                let name = path.file_name().map(|name| name.to_string_lossy());
                println!("{}: {what}", name.unwrap_or_default());
            }
        }
    }
    println!("{same} the same, {refused} refused by both, {different} different");
    if different > 0 {
        return Err(format!("{different} files differ between the staged and the one-step decode").into());
    }
    Ok(())
}

/// Hashes the working-space image of every file under `roots`: its size, its f16 pixels and its gain map samples.
/// Run at two commits on the same roots, it tells which files a change of the decoding moved, bit for bit.
fn hashes(roots: &[String]) -> Result<()> {
    if roots.is_empty() {
        return Err("hashes needs at least one root".into());
    }
    let mut stdout = std::io::stdout().lock();
    for path in files_under(roots)? {
        let name = path.file_name().map_or_default(|name| name.to_string_lossy());
        let extension = path.extension().and_then(|extension| extension.to_str());
        match media_decode::decode_working_named(&fs::read(&path)?, extension, Limits::default()) {
            Ok(image) => {
                let mut digest = Sha256::new();
                digest.update(image.width().to_le_bytes());
                digest.update(image.height().to_le_bytes());
                let map = image.gain_map().map_or(&[][..], |map| map.samples());
                for samples in image.pixels().chunks(1 << 16).chain(map.chunks(1 << 16)) {
                    let bytes: Vec<u8> = samples
                        .iter()
                        .flat_map(|sample| sample.to_bits().to_le_bytes())
                        .collect();
                    digest.update(&bytes);
                }
                let hex = format!("{:x}", digest.finalize());
                writeln!(stdout, "{name} {hex}")?;
            }
            Err(_) => writeln!(stdout, "{name} refused")?,
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("v2-decode-conformance: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("fixtures") => {
            let directory = args.get(1).ok_or("fixtures needs an output directory")?;
            write_fixtures(Path::new(directory))
        }
        Some("run") => {
            let mut manifest =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/v2-corpus/manifest.json");
            let mut corpus = std::env::var_os("INFINITE_VIEWER_V2_CORPUS").map(PathBuf::from);
            let mut rest = args[1..].iter();
            while let Some(flag) = rest.next() {
                let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--manifest" => manifest = PathBuf::from(value),
                    "--corpus" => corpus = Some(PathBuf::from(value)),
                    other => return Err(format!("unknown argument {other}").into()),
                }
            }
            let report = report(&manifest, corpus.as_deref())?;
            let mut stdout = std::io::stdout().lock();
            serde_json::to_writer_pretty(&mut stdout, &report)?;
            writeln!(stdout)?;
            Ok(())
        }
        Some("compare-linear") => {
            let (Some(file), Some(reference), Some(scale)) = (args.get(1), args.get(2), args.get(3)) else {
                return Err("compare-linear needs <file> <reference.pfm> <scale|pq>".into());
            };
            let report = compare_linear(Path::new(file), Path::new(reference), scale)?;
            println!("{report}");
            Ok(())
        }
        Some("compare-nominal") => {
            let (Some(file), Some(reference)) = (args.get(1), args.get(2)) else {
                return Err("compare-nominal needs <file> <reference.pfm>".into());
            };
            let target = read_nominal(Path::new(reference)).ok_or("unreadable reference")?;
            println!("{}", compare_nominal(&decode_file(Path::new(file))?, &target));
            Ok(())
        }
        Some("bench") => {
            let (mut samples, mut width, mut height) = (7_usize, 6_000_u32, 4_000_u32);
            let mut rest = args[1..].iter();
            while let Some(flag) = rest.next() {
                let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--samples" => samples = value.parse()?,
                    "--width" => width = value.parse()?,
                    "--height" => height = value.parse()?,
                    other => return Err(format!("unknown argument {other}").into()),
                }
            }
            let report = bench(samples, width, height)?;
            let mut stdout = std::io::stdout().lock();
            serde_json::to_writer_pretty(&mut stdout, &report)?;
            writeln!(stdout)?;
            Ok(())
        }
        Some("bench-sources") => {
            let directory = args.get(1).ok_or("bench-sources needs an output directory")?;
            let (mut width, mut height) = (6_000_u32, 4_000_u32);
            let mut rest = args[2..].iter();
            while let Some(flag) = rest.next() {
                let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--width" => width = value.parse()?,
                    "--height" => height = value.parse()?,
                    other => return Err(format!("unknown argument {other}").into()),
                }
            }
            write_bench_sources(Path::new(directory), width, height)
        }
        Some("bench-files") => {
            let (Some(list), Some(samples)) = (args.get(1), args.get(2)) else {
                return Err("bench-files needs <list.json> <samples>".into());
            };
            let report = bench_files(Path::new(list), samples.parse()?)?;
            let mut stdout = std::io::stdout().lock();
            serde_json::to_writer_pretty(&mut stdout, &report)?;
            writeln!(stdout)?;
            Ok(())
        }
        Some("staged") => staged(&args[1..]),
        Some("hashes") => hashes(&args[1..]),
        Some("cache-bench") => {
            let mut samples = 7_usize;
            let mut corpus = std::env::var_os("INFINITE_VIEWER_V2_CORPUS").map(PathBuf::from);
            let mut rest = args[1..].iter();
            while let Some(flag) = rest.next() {
                let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--samples" => samples = value.parse()?,
                    "--corpus" => corpus = Some(PathBuf::from(value)),
                    other => return Err(format!("unknown argument {other}").into()),
                }
            }
            let report = cache_bench(samples, corpus.as_deref())?;
            let mut stdout = std::io::stdout().lock();
            serde_json::to_writer_pretty(&mut stdout, &report)?;
            writeln!(stdout)?;
            Ok(())
        }
        _ => Err(
            "usage: v2-decode-conformance run [--manifest <path>] [--corpus <root>] | fixtures <dir> | \
                  bench-sources <dir> [--width <px>] [--height <px>] | bench-files <list.json> <samples> | \
                  compare-linear <file> <reference.pfm> <scale|pq> | compare-nominal <file> <reference> | \
                  bench [--samples <n>] [--width <px>] [--height <px>] | cache-bench [--samples <n>] [--corpus <root>] | \
                  staged <root>... | hashes <root>..."
                .into(),
        ),
    }
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn write_fixtures(directory: &Path) -> Result<()> {
    fs::create_dir_all(directory)?;
    let mut index = Vec::new();
    for fixture in fixtures::all()? {
        fs::write(directory.join(fixture.file_name()), &fixture.bytes)?;
        let mut entry = serde_json::to_value(&fixture)?;
        entry["file"] = json!(fixture.file_name());
        entry["bytes"] = json!(fixture.bytes.len());
        entry["sha256"] = json!(sha256(&fixture.bytes));
        index.push(entry);
    }
    let document = json!({ "generatorVersion": GENERATOR_VERSION, "fixtures": index });
    fs::write(
        directory.join("fixtures.json"),
        serde_json::to_string_pretty(&document)? + "\n",
    )?;
    Ok(())
}

fn write_bench_sources(directory: &Path, width: u32, height: u32) -> Result<()> {
    fs::create_dir_all(directory)?;
    let mut index = Vec::new();
    for source in v2_conformance::bench::sources(width, height)? {
        let file = format!("{}.{}", source.id, source.extension);
        fs::write(directory.join(&file), &source.bytes)?;
        index.push(json!({ "id": source.id, "description": source.description, "file": file }));
    }
    fs::write(
        directory.join("sources.json"),
        serde_json::to_string_pretty(&index)? + "\n",
    )?;
    Ok(())
}

/// One benchmark case: `samples` decodes after one that warms up and is not counted.
fn time_decode(
    id: &str,
    description: &str,
    bytes: &[u8],
    extension: Option<&str>,
    samples: usize,
) -> Result<Value> {
    let first = media_decode::decode_working_named(bytes, extension, Limits::default())?;
    let (width, height) = (first.width(), first.height());
    let source = first.source();
    let (codec, bits) = (source.codec().to_owned(), source.bits_per_sample());
    drop(first);
    let case_start = Instant::now();
    let mut timings = Vec::with_capacity(samples);
    for _ in 0..samples {
        let decode_start = Instant::now();
        let image = media_decode::decode_working_named(bytes, extension, Limits::default())?;
        timings.push(milliseconds(decode_start));
        std::hint::black_box(image);
    }
    Ok(json!({
        "id": id,
        "description": description,
        "codec": codec,
        "bitsPerSample": bits,
        "width": width,
        "height": height,
        "megapixels": f64::from(width) * f64::from(height) / 1e6,
        "sourceBytes": bytes.len(),
        "samplesMs": timings,
        "durationS": case_start.elapsed().as_secs_f64(),
    }))
}

/// Times `decode_working` on each benchmark source.
fn bench(samples: usize, width: u32, height: u32) -> Result<Value> {
    let start = Instant::now();
    let mut cases = Vec::new();
    for source in v2_conformance::bench::sources(width, height)? {
        cases.push(time_decode(
            source.id,
            source.description,
            &source.bytes,
            None,
            samples,
        )?);
    }
    Ok(bench_report(&cases, start))
}

/// Times `decode_working` on the files of a list of `{ id, description, path }`. Paths stay out of the report.
fn bench_files(list: &Path, samples: usize) -> Result<Value> {
    let start = Instant::now();
    let list: Value = serde_json::from_str(&fs::read_to_string(list)?)?;
    let mut cases = Vec::new();
    for entry in list.as_array().ok_or("the list is not an array")? {
        let (id, description, path) = (
            entry["id"].as_str().ok_or("an entry has no id")?,
            entry["description"]
                .as_str()
                .ok_or("an entry has no description")?,
            Path::new(entry["path"].as_str().ok_or("an entry has no path")?),
        );
        let extension = path.extension().and_then(|e| e.to_str());
        eprintln!("{id}");
        cases.push(
            time_decode(id, description, &fs::read(path)?, extension, samples)
                .unwrap_or_else(|error| json!({ "id": id, "error": error.to_string() })),
        );
    }
    Ok(bench_report(&cases, start))
}

fn bench_report(cases: &[Value], start: Instant) -> Value {
    json!({
        "schema": BENCH_SCHEMA,
        "measures": "media_decode::decode_working, end to end (container decode, colour conversion, f16 output)",
        "threads": std::thread::available_parallelism().map_or(1, usize::from),
        "cases": cases,
        "durationS": start.elapsed().as_secs_f64(),
    })
}

/// Times the preview cache on photos and on the 24 MP benchmark sources, at each candidate edge of decision D13.
fn cache_bench(samples: usize, corpus: Option<&Path>) -> Result<Value> {
    let start = Instant::now();
    let mut sources: Vec<(String, String, Vec<u8>)> = Vec::new();
    if let Some(root) = corpus {
        for (id, file) in CACHE_PHOTOS {
            let bytes = fs::read(root.join(file))?;
            sources.push((id.to_owned(), "camera photo, Ultra HDR JPEG".to_owned(), bytes));
        }
    }
    for source in v2_conformance::bench::sources(6_000, 4_000)? {
        sources.push((source.id.to_owned(), source.description.to_owned(), source.bytes));
    }
    let mut cases = Vec::new();
    for (id, description, bytes) in &sources {
        let image = media_decode::decode_working(bytes, Limits::default())?;
        for max_edge in CACHE_EDGES {
            let directory = tempfile::tempdir()?;
            let cache = PreviewCache::open(directory.path(), u64::MAX)?;
            let case_start = Instant::now();
            let (mut put_ms, mut get_ms, mut entry_bytes) = (Vec::new(), Vec::new(), 0);
            for sample in 0..samples {
                let key = PreviewKey::of_file(&sample.to_le_bytes(), max_edge);
                let put = Instant::now();
                let stored = cache.put(&key, &image)?;
                put_ms.push(milliseconds(put));
                if let Stored::Written(size) = stored {
                    entry_bytes = size;
                }
                let get = Instant::now();
                let cached = cache.get(&key)?.ok_or("a fresh entry must hit")?;
                get_ms.push(milliseconds(get));
                std::hint::black_box(cached);
            }
            let (width, height) = preview_size(image.width(), image.height(), max_edge);
            cases.push(json!({
                "id": format!("{id}-{max_edge}"),
                "description": description,
                "maxEdge": max_edge,
                "sourceSize": [image.width(), image.height()],
                "previewSize": [width, height],
                "rawPreviewBytes": u64::from(width) * u64::from(height) * 8,
                "entryBytes": entry_bytes,
                "putSamplesMs": put_ms,
                "getSamplesMs": get_ms,
                "durationS": case_start.elapsed().as_secs_f64(),
            }));
        }
    }
    Ok(json!({
        "schema": CACHE_BENCH_SCHEMA,
        "measures": "PreviewCache::put (reduction, compression, durable write) and get (read, digest, decompression)",
        "pipelineVersion": preview_cache::PIPELINE_VERSION,
        "threads": std::thread::available_parallelism().map_or(1, usize::from),
        "cases": cases,
        "durationS": start.elapsed().as_secs_f64(),
    }))
}

fn milliseconds(start: Instant) -> f64 {
    (start.elapsed().as_secs_f64() * 100_000.0).round() / 100.0
}

/// Replaces the local directories a codec error may quote.
fn sanitise(message: &str, roots: &[&Path]) -> String {
    roots.iter().fold(message.to_owned(), |text, root| {
        text.replace(&root.display().to_string(), "<root>")
    })
}

fn v1_decode(path: &Path) -> std::result::Result<Rgba8, String> {
    let source = MediaSource::from_absolute_path(path, None, None, None).map_err(|e| e.to_string())?;
    // The viewer's path. The full-resolution path (`decode_image_with_cancel`) refuses every JPEG 2000 file: it
    // passes an edge of `u16::MAX`, above the JPEG 2000 codec's 4096 limit.
    let decoded = decode_preview(&source, MAX_PREVIEW_EDGE).map_err(|e| e.to_string())?;
    let descriptor = decoded.descriptor;
    let (width, stride) = (descriptor.width as usize, descriptor.stride_bytes as usize);
    let pixels = decoded
        .rgba
        .chunks(stride)
        .take(descriptor.height as usize)
        .flat_map(|row| {
            row[..width * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| [p[0], p[1], p[2], p[3]])
        })
        .collect::<Vec<_>>();
    if pixels.len() != width * descriptor.height as usize {
        return Err("decoded buffer is shorter than its descriptor".to_owned());
    }
    Ok(Rgba8 {
        width: descriptor.width,
        height: descriptor.height,
        pixels,
    })
}

fn srgb8_to_linear(pixel: [u8; 4]) -> Rgb {
    [pixel[0], pixel[1], pixel[2]].map(|v| srgb_eotf(f64::from(v) / f64::from(u8::MAX)))
}

fn rgba8_to_working(image: &Rgba8) -> WorkingImage {
    let to_working = conversion(Primaries::Srgb, Primaries::Rec2020);
    let pixels = image
        .pixels
        .iter()
        .map(|&p| mul_vec(&to_working, srgb8_to_linear(p)))
        .collect();
    WorkingImage {
        width: image.width,
        height: image.height,
        pixels,
    }
}

fn fixture_result(
    fixture: &Fixture,
    decoded: std::result::Result<WorkingImage, String>,
    start: Instant,
) -> Value {
    let decode_ms = milliseconds(start);
    match decoded.and_then(|image| v2_conformance::measure(fixture, &image).map_err(|e| e.to_string())) {
        Ok(measure) => json!({ "status": "ok", "decodeMs": decode_ms, "measure": measure }),
        Err(error) => json!({ "status": "error", "decodeMs": decode_ms, "error": error }),
    }
}

fn fixture_reports() -> Result<(Vec<Value>, Passes)> {
    let directory = tempfile::tempdir()?;
    let mut reports = Vec::new();
    let mut passes = Passes::new();
    for fixture in fixtures::all()? {
        let path = directory.path().join(fixture.file_name());
        fs::write(&path, &fixture.bytes)?;
        let start = Instant::now();
        let reference = fixture_result(
            &fixture,
            v2_conformance::reference::decode(&fixture).map_err(|e| e.to_string()),
            start,
        );
        let start = Instant::now();
        let v2_color = fixture_result(
            &fixture,
            v2_conformance::color_managed::decode(&fixture).map_err(|e| e.to_string()),
            start,
        );
        let start = Instant::now();
        let v2_decode = fixture_result(
            &fixture,
            media_decode::decode_working(&fixture.bytes, Limits::default())
                .map(|image| WorkingImage::from_decoded(&image))
                .map_err(|e| e.to_string()),
            start,
        );
        let start = Instant::now();
        let v1 = v1_decode(&path).map(|image| rgba8_to_working(&image));
        let v1 = fixture_result(&fixture, v1.map_err(|e| sanitise(&e, &[directory.path()])), start);
        let results =
            json!({ "reference": reference, "v2-color": v2_color, "v2-decode": v2_decode, "v1-8bit": v1 });
        for (decoder, _) in DECODERS {
            let measure = &results[decoder]["measure"];
            let meets_criteria = measure["passesDeltaE2000"] == json!(true)
                && measure["passesLuminance"] != json!(false)
                && measure["keepsGradientLevels"] == json!(true);
            let entry = passes.entry(decoder).or_default();
            entry.0 += usize::from(meets_criteria);
            entry.1 += 1;
        }
        let mut entry = serde_json::to_value(&fixture)?;
        entry["bytes"] = json!(fixture.bytes.len());
        entry["sha256"] = json!(sha256(&fixture.bytes));
        entry["results"] = results;
        reports.push(entry);
    }
    Ok((reports, passes))
}

fn manifest_files(manifest: &Value) -> Vec<&Value> {
    manifest["files"]
        .as_array()
        .map_or_default(|files| files.iter().collect())
}

/// Entries that are images: text notices and JSON expectations are skipped.
fn is_image(entry: &Value) -> bool {
    let file = entry["file"].as_str().unwrap_or_default();
    let extension = Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    !matches!(extension.as_str(), "" | "json" | "txt")
}

#[allow(clippy::cast_precision_loss, reason = "pixel counts are far below 2^52")]
fn compare(input: &Rgba8, reference: &Rgba8) -> Value {
    if (input.width, input.height) != (reference.width, reference.height) {
        return json!({
            "status": "size-mismatch",
            "inputSize": [input.width, input.height],
            "referenceSize": [reference.width, reference.height],
        });
    }
    let mut max_code = 0_u8;
    let (mut sum, mut max) = (0.0_f64, 0.0_f64);
    for (a, b) in input.pixels.iter().zip(&reference.pixels) {
        max_code = max_code.max((0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0));
        let lab = |p| lab_from_linear(Primaries::Srgb, srgb8_to_linear(p));
        let delta = delta_e2000(lab(*a), lab(*b));
        sum += delta;
        max = max.max(delta);
    }
    json!({
        "status": "ok",
        "pixels": input.pixels.len(),
        "maxCodeDifference": max_code,
        "meanDeltaE2000": sum / input.pixels.len().max(1) as f64,
        "maxDeltaE2000": max,
    })
}

/// The kind of colour signal, without an ICC digest or chromaticity values.
fn signal_kind(signal: &decoded_image::ColorSignal) -> String {
    match signal {
        decoded_image::ColorSignal::Cicp {
            primaries, transfer, ..
        } => format!("cicp {primaries}/{transfer}"),
        decoded_image::ColorSignal::Icc(summary) => {
            format!(
                "icc {}",
                if summary.matrix_shaper() {
                    "analytic"
                } else {
                    "lut"
                }
            )
        }
        decoded_image::ColorSignal::NamedSrgb => "named sRGB".to_owned(),
        decoded_image::ColorSignal::Chromaticities(_) => "chromaticities".to_owned(),
        decoded_image::ColorSignal::Assumed(reason) => format!("assumed {reason:?}"),
    }
}

/// ΔE2000 between two v2 decodes, in the working space.
#[allow(clippy::cast_precision_loss, reason = "pixel counts are far below 2^52")]
fn compare_working(input: &DecodedImage, reference: &DecodedImage) -> Value {
    if (input.width(), input.height()) != (reference.width(), reference.height()) {
        return json!({
            "status": "size-mismatch",
            "inputSize": [input.width(), input.height()],
            "referenceSize": [reference.width(), reference.height()],
        });
    }
    let (a, b) = (
        WorkingImage::from_decoded(input),
        WorkingImage::from_decoded(reference),
    );
    let (mut sum, mut max) = (0.0_f64, 0.0_f64);
    for (p, q) in a.pixels.iter().zip(&b.pixels) {
        let delta = delta_e2000(
            lab_from_linear(Primaries::Rec2020, *p),
            lab_from_linear(Primaries::Rec2020, *q),
        );
        sum += delta;
        max = max.max(delta);
    }
    json!({
        "status": "ok",
        "pixels": a.pixels.len(),
        "meanDeltaE2000": sum / a.pixels.len().max(1) as f64,
        "maxDeltaE2000": max,
    })
}

/// A gain map's parameters and, on macOS, how its CPU application for the greatest headroom compares with `ImageIO`'s
/// HDR decode of the same file.
fn gain_map_report(image: &DecodedImage, bytes: &[u8]) -> Value {
    let Some(map) = image.gain_map() else {
        return Value::Null;
    };
    let metadata = map.metadata();
    let mut report = json!({
        "size": [map.width(), map.height()],
        "channels": map.channels(),
        "metadataChannels": metadata.channels().len(),
        "baseHeadroomLog2": metadata.base_hdr_headroom(),
        "alternateHeadroomLog2": metadata.alternate_hdr_headroom(),
        "applicationPrimaries": format!("{:?}", map.application_primaries()),
    });
    // `ImageIO` renders up to the greater headroom, which is the base's own for an HDR base.
    #[cfg(target_os = "macos")]
    if let (Some(ours), Ok(reference)) = (
        image.with_gain_map_applied(
            metadata
                .alternate_hdr_headroom()
                .max(metadata.base_hdr_headroom()),
        ),
        atlas_platform_image_codec::decode_apple_float_hdr(bytes, Limits::default().max_pixels),
    ) {
        let reference: Vec<f16> = reference.rgba_f16.iter().copied().map(f16::from_bits).collect();
        report["imageIo"] = compare_pixels(&ours, &reference);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = bytes;
    report
}

fn rec2020_luminance(rgb: Rgb) -> f64 {
    0.262_7f64.mul_add(rgb[0], 0.678_0f64.mul_add(rgb[1], 0.059_3 * rgb[2]))
}

/// How the v2 decode compares with `ImageIO`'s decode of the same file, on macOS. This is the corpus's reference for the
/// PQ and HLG files, which have none of their own. A gain map is left out on both sides.
#[cfg(target_os = "macos")]
fn image_io_report(image: &DecodedImage, bytes: &[u8]) -> Value {
    let reference = match atlas_platform_image_codec::decode_apple_float(bytes, Limits::default().max_pixels)
    {
        Ok(reference) => reference,
        Err(error) => return json!({ "status": "unreadable", "error": error.to_string() }),
    };
    let pixels: Vec<f16> = reference.rgba_f16.iter().copied().map(f16::from_bits).collect();
    oriented(
        &pixels,
        reference.width,
        reference.height,
        reference.orientation_exif,
    )
    .map_or_else(
        || json!({ "status": "orientation-unknown" }),
        |oriented| compare_pixels(image.pixels(), &oriented),
    )
}

#[cfg(not(target_os = "macos"))]
fn image_io_report(_image: &DecodedImage, _bytes: &[u8]) -> Value {
    Value::Null
}

/// RGBA samples with an EXIF orientation applied, since `ImageIO` hands them over as stored.
#[cfg(target_os = "macos")]
fn oriented(pixels: &[f16], width: u32, height: u32, orientation: u8) -> Option<Vec<f16>> {
    let (w, h) = (width as usize, height as usize);
    if !(1..=8).contains(&orientation) {
        return None;
    }
    let (out_w, out_h) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..out_h {
        for x in 0..out_w {
            let (sx, sy) = match orientation {
                1 => (x, y),
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let at = (sy * w + sx) * 4;
            out.extend_from_slice(&pixels[at..at + 4]);
        }
    }
    Some(out)
}

/// A conformance reference in the file's own encoding, which no decoder of the product reads: PFM and PGX.
struct NominalSamples {
    width: usize,
    height: usize,
    channels: usize,
    /// Row-major from the top, with 1.0 the nominal maximum.
    samples: Vec<f64>,
    /// The scale of the manifest's tolerances: 1 for floats, the greatest code for integers.
    full_scale: f64,
}

/// The header's whitespace-separated tokens and the offset of the data after them.
fn header_tokens(bytes: &[u8], count: usize) -> Option<(Vec<&str>, usize)> {
    let (mut tokens, mut at) = (Vec::with_capacity(count), 0);
    while tokens.len() < count {
        let start = at + bytes.get(at..)?.iter().position(|b| !b.is_ascii_whitespace())?;
        let end = start + bytes.get(start..)?.iter().position(u8::is_ascii_whitespace)?;
        tokens.push(std::str::from_utf8(&bytes[start..end]).ok()?);
        at = end;
    }
    Some((tokens, at + 1))
}

fn read_pfm(bytes: &[u8]) -> Option<NominalSamples> {
    let (tokens, data) = header_tokens(bytes, 4)?;
    let channels = match tokens[0] {
        "PF" => 3,
        "Pf" => 1,
        _ => return None,
    };
    let (width, height): (usize, usize) = (tokens[1].parse().ok()?, tokens[2].parse().ok()?);
    let little_endian = tokens[3].parse::<f64>().ok()? < 0.0;
    let mut samples = vec![0.0; width * height * channels];
    let values = bytes.get(data..)?.as_chunks::<4>().0;
    if values.len() < samples.len() {
        return None;
    }
    // Rows run from the bottom.
    let rows = samples.chunks_exact_mut(width * channels).rev();
    let mut values = values.iter().map(|&chunk| {
        f64::from(if little_endian {
            f32::from_le_bytes(chunk)
        } else {
            f32::from_be_bytes(chunk)
        })
    });
    for row in rows {
        for sample in row {
            *sample = values.next()?;
        }
    }
    Some(NominalSamples {
        width,
        height,
        channels,
        samples,
        full_scale: 1.0,
    })
}

/// Unsigned PGX only, as the conformance references are: `PG ML +12 800 600`, then 16-bit samples.
fn read_pgx(bytes: &[u8]) -> Option<NominalSamples> {
    let (tokens, data) = header_tokens(bytes, 5)?;
    let little_endian = match (tokens[0], tokens[1]) {
        ("PG", "LM") => true,
        ("PG", "ML") => false,
        _ => return None,
    };
    let depth: u32 = tokens[2].strip_prefix('+').unwrap_or(tokens[2]).parse().ok()?;
    let (width, height): (usize, usize) = (tokens[3].parse().ok()?, tokens[4].parse().ok()?);
    let full_scale = f64::from((1_u32 << depth) - 1);
    let codes = bytes.get(data..)?.as_chunks::<2>().0.iter().map(|chunk| {
        let chunk = [chunk[0], chunk[1]];
        f64::from(if little_endian {
            u16::from_le_bytes(chunk)
        } else {
            u16::from_be_bytes(chunk)
        }) / full_scale
    });
    let samples: Vec<f64> = codes.collect();
    (samples.len() >= width * height).then_some(NominalSamples {
        width,
        height,
        channels: 1,
        samples,
        full_scale,
    })
}

fn read_nominal(path: &Path) -> Option<NominalSamples> {
    let bytes = fs::read(path).ok()?;
    match path.extension()?.to_str()? {
        "pfm" => read_pfm(&bytes),
        "pgx" => read_pgx(&bytes),
        _ => None,
    }
}

/// A decode sent back to sRGB-encoded Rec.709 samples, against a reference in that encoding: the terms of the
/// conformance suites' tolerances, in the reference's own scale.
#[allow(clippy::cast_precision_loss, reason = "sample counts are far below 2^52")]
fn compare_nominal(image: &DecodedImage, reference: &NominalSamples) -> Value {
    if (image.width() as usize, image.height() as usize) != (reference.width, reference.height) {
        return json!({ "status": "size-mismatch" });
    }
    let from_working = conversion(Primaries::Rec2020, Primaries::Srgb);
    let working = WorkingImage::from_decoded(image);
    let (mut peak, mut squares) = (0.0_f64, 0.0_f64);
    for (pixel, target) in working
        .pixels
        .iter()
        .zip(reference.samples.chunks_exact(reference.channels))
    {
        let rec709 = mul_vec(&from_working, *pixel);
        for (linear, target) in rec709.iter().zip(target) {
            let error = (srgb_oetf(*linear) - target).abs() * reference.full_scale;
            peak = peak.max(error);
            squares = error.mul_add(error, squares);
        }
    }
    let count = (reference.width * reference.height * reference.channels) as f64;
    json!({
        "status": "ok",
        "peakError": peak,
        "mse": squares / count,
        "rmsError": (squares / count).sqrt(),
    })
}

fn decode_file(file: &Path) -> Result<DecodedImage> {
    let bytes = fs::read(file)?;
    let extension = file.extension().and_then(|e| e.to_str());
    Ok(media_decode::decode_working_named(
        &bytes,
        extension,
        Limits::default(),
    )?)
}

/// A v2 decode against a PFM written by another decoder: linear Rec.2020 samples multiplied by `scale`, or `pq` for
/// PQ codes, since `djxl` keeps greyscale in its own encoding whatever output is asked for.
fn compare_linear(file: &Path, reference: &Path, scale: &str) -> Result<Value> {
    let image = decode_file(file)?;
    let target = read_pfm(&fs::read(reference)?).ok_or("unreadable PFM")?;
    let scale = (scale != "pq").then(|| scale.parse::<f64>()).transpose()?;
    let linear =
        |sample: f64| scale.map_or_else(|| pq_eotf_nits(sample) / REFERENCE_WHITE_NITS, |s| sample * s);
    let mut pixels = Vec::with_capacity(target.width * target.height * 4);
    for pixel in target.samples.chunks_exact(target.channels) {
        #[allow(clippy::cast_possible_truncation, reason = "f16 is the working format")]
        let value = |c: usize| f16::from_f64(linear(pixel[c.min(target.channels - 1)]));
        pixels.extend([value(0), value(1), value(2), f16::ONE]);
    }
    Ok(compare_pixels(image.pixels(), &pixels))
}

/// Working-space RGBA against another: relative error per channel, with a floor near black, and ΔE2000.
#[allow(clippy::cast_precision_loss, reason = "sample counts are far below 2^52")]
fn compare_pixels(pixels: &[f16], reference: &[f16]) -> Value {
    if pixels.len() != reference.len() {
        return json!({ "status": "size-mismatch" });
    }
    let (mut relative, mut delta, mut samples) = (0.0_f64, 0.0_f64, 0.0_f64);
    let (mut luminance, mut peak, mut reference_peak) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut non_finite = 0_u64;
    for (a, b) in pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0.iter())
    {
        let rgb = |pixel: &[f16]| -> Rgb { [0, 1, 2].map(|c| f64::from(pixel[c].to_f32())) };
        let (p, q) = (rgb(a), rgb(b));
        if p.iter().chain(&q).any(|value| !value.is_finite()) {
            non_finite += 1;
            continue;
        }
        for c in 0..3 {
            relative += (p[c] - q[c]).abs() / q[c].abs().max(RELATIVE_ERROR_FLOOR);
            peak = peak.max(p[c]);
            reference_peak = reference_peak.max(q[c]);
        }
        let (y, reference_y) = (rec2020_luminance(p), rec2020_luminance(q));
        luminance += (y - reference_y).abs() / reference_y.abs().max(RELATIVE_ERROR_FLOOR);
        delta += delta_e2000(
            lab_from_linear(Primaries::Rec2020, p),
            lab_from_linear(Primaries::Rec2020, q),
        );
        samples += 1.0;
    }
    json!({
        "status": "ok",
        "meanRelativeError": relative / (3.0 * samples),
        "meanLuminanceError": luminance / samples,
        "nonFinitePixels": non_finite,
        "meanDeltaE2000": delta / samples,
        "peak": peak,
        "referencePeak": reference_peak,
    })
}

/// Each image of a pair applied to its alternate, against the other's base: both files hold the same two renditions
/// with the base swapped.
fn gain_map_pairs(kept: &BTreeMap<String, DecodedImage>) -> Value {
    let toward = |from: &str, to: &str| -> Value {
        match (kept.get(from), kept.get(to)) {
            (Some(input), Some(target)) => input
                .gain_map()
                .and_then(|map| input.with_gain_map_applied(map.metadata().alternate_hdr_headroom()))
                .map_or(json!({ "status": "no-gain-map" }), |gained| {
                    compare_pixels(&gained, target.pixels())
                }),
            _ => json!({ "status": "not-decoded" }),
        }
    };
    GAIN_MAP_PAIRS
        .iter()
        .map(|(sdr_base, hdr_base)| {
            json!({
                "sdrBase": sdr_base,
                "hdrBase": hdr_base,
                "sdrBaseToHdr": toward(sdr_base, hdr_base),
                "hdrBaseToSdr": toward(hdr_base, sdr_base),
            })
        })
        .collect()
}

fn corpus_report(manifest: &Value, root: &Path) -> Value {
    let files = manifest_files(manifest);
    let referenced: BTreeSet<&str> = files.iter().filter_map(|f| f["reference"].as_str()).collect();
    let mut kept: BTreeMap<String, Rgba8> = BTreeMap::new();
    let mut kept_v2: BTreeMap<String, DecodedImage> = BTreeMap::new();
    let mut entries = Vec::new();
    for entry in files.iter().copied().filter(|e| is_image(e)) {
        let id = entry["id"].as_str().unwrap_or_default();
        let file = entry["file"].as_str().unwrap_or_default();
        let mut row = json!({
            "id": id,
            "file": file,
            "format": entry["format"],
            "manifestSize": [entry["width"], entry["height"]],
        });
        let path = root.join(file);
        match fs::read(&path) {
            Err(_) => row["status"] = json!("missing"),
            Ok(bytes) if json!(sha256(&bytes)) != entry["sha256"] => row["status"] = json!("hash-mismatch"),
            Ok(bytes) => {
                let start = Instant::now();
                let extension = Path::new(file).extension().and_then(|e| e.to_str());
                let v2 = media_decode::decode_working_named(&bytes, extension, Limits::default());
                let v2_ms = milliseconds(start);
                row["v2"] = match v2 {
                    Ok(image) => {
                        let source = image.source();
                        let summary = json!({
                            "status": "ok",
                            "decodeMs": v2_ms,
                            "decodedSize": [image.width(), image.height()],
                            "codec": source.codec(),
                            "bitsPerSample": source.bits_per_sample(),
                            "floatSamples": source.float_samples(),
                            "signal": format!("{:?}", signal_kind(source.signal())),
                            "headroom": image.working().hdr_headroom,
                            "gainMap": gain_map_report(&image, &bytes),
                            "imageIo": image_io_report(&image, &bytes),
                        });
                        let in_pair = GAIN_MAP_PAIRS.iter().any(|(a, b)| *a == id || *b == id)
                            || SIBLINGS.iter().any(|(a, b)| *a == id || *b == id);
                        if in_pair || referenced.contains(id) || entry["reference"].is_string() {
                            kept_v2.insert(id.to_owned(), image);
                        }
                        summary
                    }
                    Err(error) => json!({ "status": "error", "decodeMs": v2_ms, "error": error.to_string() }),
                };
                let start = Instant::now();
                let decoded = v1_decode(&path);
                row["decodeMs"] = json!(milliseconds(start));
                match decoded {
                    Ok(image) => {
                        row["status"] = json!("ok");
                        row["decodedSize"] = json!([image.width, image.height]);
                        if referenced.contains(id) || entry["reference"].is_string() {
                            kept.insert(id.to_owned(), image);
                        }
                    }
                    Err(error) => {
                        row["status"] = json!("error");
                        row["error"] = json!(sanitise(&error, &[root]));
                    }
                }
            }
        }
        entries.push(row);
    }
    for row in &mut entries {
        let id = row["id"].as_str().unwrap_or_default().to_owned();
        let Some(entry) = files.iter().find(|f| f["id"] == json!(id)) else {
            continue;
        };
        match &entry["reference"] {
            Value::String(reference) => {
                let comparison = match (kept.get(&id), kept.get(reference.as_str())) {
                    (Some(input), Some(target)) => compare(input, target),
                    _ => json!({ "status": "not-decoded" }),
                };
                let v2_comparison = match (kept_v2.get(&id), kept_v2.get(reference.as_str())) {
                    (Some(input), Some(target)) => compare_working(input, target),
                    _ => json!({ "status": "not-decoded" }),
                };
                let target_file = files.iter().find(|f| f["id"] == json!(reference));
                let nominal = target_file
                    .and_then(|f| f["file"].as_str())
                    .and_then(|file| read_nominal(&root.join(file)));
                let nominal_comparison = match (kept_v2.get(&id), nominal) {
                    (Some(input), Some(target)) => compare_nominal(input, &target),
                    _ => Value::Null,
                };
                row["reference"] = json!({
                    "id": reference,
                    "comparison": comparison,
                    "v2Comparison": v2_comparison,
                    "nominalComparison": nominal_comparison,
                    "tolerance": entry["tolerance"],
                });
            }
            Value::Array(_) => {
                row["reference"] = json!({ "status": "skipped", "why": "multi-component reference (PGX)" });
            }
            _ => {}
        }
    }
    for row in &mut entries {
        let id = row["id"].as_str().unwrap_or_default().to_owned();
        if let Some((_, sibling)) = SIBLINGS.iter().find(|(file, _)| *file == id)
            && let (Some(input), Some(target)) = (kept_v2.get(&id), kept_v2.get(*sibling))
        {
            row["sibling"] = json!({ "id": sibling, "comparison": compare_working(input, target) });
        }
    }
    let count = |status: &str| entries.iter().filter(|r| r["status"] == json!(status)).count();
    json!({
        "status": "measured",
        "manifestSchema": manifest["schema"],
        "gainMapPairs": gain_map_pairs(&kept_v2),
        "summary": {
            "images": entries.len(),
            "decoded": count("ok"),
            "errors": count("error"),
            "missing": count("missing"),
            "hashMismatches": count("hash-mismatch"),
            "v2Decoded": entries.iter().filter(|r| r["v2"]["status"] == json!("ok")).count(),
            "v2Errors": entries.iter().filter(|r| r["v2"]["status"] == json!("error")).count(),
        },
        "entries": entries,
    })
}

fn report(manifest_path: &Path, corpus: Option<&Path>) -> Result<Value> {
    let (fixture_reports, passes) = fixture_reports()?;
    let corpus = match corpus {
        None => {
            json!({ "status": "skipped", "why": "no corpus root (INFINITE_VIEWER_V2_CORPUS or --corpus)" })
        }
        Some(root) => {
            let manifest: Value = serde_json::from_str(&fs::read_to_string(manifest_path)?)?;
            corpus_report(&manifest, root)
        }
    };
    let decoders: Vec<Value> = DECODERS
        .iter()
        .map(|(id, description)| {
            let (passing, total) = passes.get(id).copied().unwrap_or_default();
            json!({ "id": id, "description": description, "fixturesPassing": passing, "fixtures": total })
        })
        .collect();
    Ok(json!({
        "schema": REPORT_SCHEMA,
        "generatorVersion": GENERATOR_VERSION,
        "thresholds": { "deltaE2000Max": DELTA_E2000_MAX, "luminanceErrorMax": LUMINANCE_ERROR_MAX },
        "decoders": decoders,
        "fixtures": fixture_reports,
        "corpus": corpus,
    }))
}
