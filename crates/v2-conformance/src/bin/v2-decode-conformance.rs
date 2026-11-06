//! Decode conformance harness (phase 2 plan, P2.0 item 3).
//!
//! ```text
//! v2-decode-conformance run [--manifest <path>] [--corpus <root>]   JSON report on stdout
//! v2-decode-conformance fixtures <directory>                          writes the fixtures and fixtures.json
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
use atlas_color_core::transfer::srgb_eotf;
use atlas_media_protocol::{MAX_PREVIEW_EDGE, MediaSource};
use atlas_media_worker::decode_preview;
use decoded_image::{DecodedImage, f16};
use media_decode::Limits;
use preview_cache::{PreviewCache, PreviewKey, Stored, preview_size};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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
                  bench [--samples <n>] [--width <px>] [--height <px>] | cache-bench [--samples <n>] [--corpus <root>]"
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

/// Times `decode_working` on each benchmark source; the first decode of each source warms up and is not counted.
fn bench(samples: usize, width: u32, height: u32) -> Result<Value> {
    let start = Instant::now();
    let mut cases = Vec::new();
    for source in v2_conformance::bench::sources(width, height)? {
        media_decode::decode_working(&source.bytes, Limits::default())?;
        let case_start = Instant::now();
        let mut timings = Vec::with_capacity(samples);
        for _ in 0..samples {
            let decode_start = Instant::now();
            let image = media_decode::decode_working(&source.bytes, Limits::default())?;
            timings.push(milliseconds(decode_start));
            std::hint::black_box(image);
        }
        cases.push(json!({
            "id": source.id,
            "description": source.description,
            "width": source.width,
            "height": source.height,
            "megapixels": f64::from(source.width) * f64::from(source.height) / 1e6,
            "sourceBytes": source.bytes.len(),
            "samplesMs": timings,
            "durationS": case_start.elapsed().as_secs_f64(),
        }));
    }
    Ok(json!({
        "schema": BENCH_SCHEMA,
        "measures": "media_decode::decode_working, end to end (container decode, colour conversion, f16 output)",
        "threads": std::thread::available_parallelism().map_or(1, usize::from),
        "cases": cases,
        "durationS": start.elapsed().as_secs_f64(),
    }))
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
        .flat_map(|row| row[..width * 4].chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]))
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
        .map(|files| files.iter().collect())
        .unwrap_or_default()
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

/// Working-space RGBA against another: relative error per channel, with a floor near black, and ΔE2000.
#[allow(clippy::cast_precision_loss, reason = "sample counts are far below 2^52")]
fn compare_pixels(pixels: &[f16], reference: &[f16]) -> Value {
    if pixels.len() != reference.len() {
        return json!({ "status": "size-mismatch" });
    }
    let (mut relative, mut delta, mut samples) = (0.0_f64, 0.0_f64, 0.0_f64);
    let (mut peak, mut reference_peak) = (0.0_f64, 0.0_f64);
    for (a, b) in pixels.chunks_exact(4).zip(reference.chunks_exact(4)) {
        let rgb = |pixel: &[f16]| -> Rgb { [0, 1, 2].map(|c| f64::from(pixel[c].to_f32())) };
        let (p, q) = (rgb(a), rgb(b));
        for c in 0..3 {
            relative += (p[c] - q[c]).abs() / q[c].abs().max(RELATIVE_ERROR_FLOOR);
            peak = peak.max(p[c]);
            reference_peak = reference_peak.max(q[c]);
        }
        delta += delta_e2000(
            lab_from_linear(Primaries::Rec2020, p),
            lab_from_linear(Primaries::Rec2020, q),
        );
        samples += 1.0;
    }
    json!({
        "status": "ok",
        "meanRelativeError": relative / (3.0 * samples),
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
                        });
                        let in_pair = GAIN_MAP_PAIRS.iter().any(|(a, b)| *a == id || *b == id);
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
                row["reference"] = json!({
                    "id": reference,
                    "comparison": comparison,
                    "v2Comparison": v2_comparison,
                    "tolerance": entry["tolerance"],
                });
            }
            Value::Array(_) => {
                row["reference"] = json!({ "status": "skipped", "why": "multi-component reference (PGX)" });
            }
            _ => {}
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
