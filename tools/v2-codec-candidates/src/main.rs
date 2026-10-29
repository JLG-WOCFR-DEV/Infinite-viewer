//! Measurements for decisions D10 (AVIF decoder) and D11 (`jxl-oxide` upgrade).
//!
//! ```text
//! v2-codec-candidates inputs <dir> [--megapixels 24,100]   encodes the inputs with sips, ffmpeg and cjxl
//! v2-codec-candidates run <dir> [--corpus <root>] [--samples <n>] [--jxl-label <version>] [--only <candidate>]
//! v2-codec-candidates decode <candidate> <avif|jxl> <file> [--fixture <id>] [--reference <file>]
//! v2-codec-candidates agree <candidate> <reference-candidate> <avif|jxl> <file>
//! ```
//!
//! `run` decodes every input with every applicable candidate, each decode in a child process (`decode`) under a
//! timeout, so a crash or a hang counts as a refusal and the peak memory is the child's own. Synthetic charts are
//! measured against exit criterion 3; corpus files with a reference are compared with it in the working space.
//! `agree` compares two candidates' decodes of one file, for corpus files without a reference.

mod candidates;
mod inputs;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use atlas_color_core::lab::{delta_e2000, lab_from_linear};
use atlas_color_core::primaries::Primaries;
use candidates::{CANDIDATES, Container};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use v2_conformance::{WorkingImage, fixtures, measure};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const SCHEMA: &str = "infinite-viewer/v2/codec-candidates@1";
/// A valid file that takes longer than this to decode counts as refused.
const TIMEOUT: Duration = Duration::from_secs(180);

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("v2-codec-candidates: {error}");
            ExitCode::FAILURE
        }
    }
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("inputs") => {
            let dir = args.get(1).ok_or("inputs needs a directory")?;
            let megapixels: Vec<u32> = flag(args, "--megapixels")
                .unwrap_or("24")
                .split(',')
                .map(str::parse)
                .collect::<std::result::Result<_, _>>()?;
            inputs::generate(Path::new(dir), &megapixels)
        }
        Some("decode") => {
            let (candidate, container, file) = match &args[1..] {
                [candidate, container, file, ..] => (candidate.as_str(), container.as_str(), file.as_str()),
                _ => return Err("decode needs a candidate, a container and a file".into()),
            };
            let container = container_named(container)?;
            let report = decode_once(
                candidate,
                container,
                Path::new(file),
                flag(args, "--fixture"),
                flag(args, "--reference"),
            )?;
            println!("{report}");
            Ok(())
        }
        Some("run") => {
            let dir = PathBuf::from(args.get(1).ok_or("run needs the inputs directory")?);
            let samples: usize = flag(args, "--samples").unwrap_or("3").parse()?;
            let corpus = flag(args, "--corpus").map(PathBuf::from);
            let report = run_all(
                &dir,
                corpus.as_deref(),
                samples,
                flag(args, "--jxl-label"),
                flag(args, "--only"),
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        Some("agree") => {
            let [_, candidate, reference, container, file, ..] = args else {
                return Err("agree needs two candidates, a container and a file".into());
            };
            let container = container_named(container)?;
            let bytes = std::fs::read(file)?;
            let decode = |name: &str| {
                candidates::decode(name, container, &bytes).map(|d| working(d.width, d.height, &d.rgb))
            };
            let report = match (decode(candidate), decode(reference)) {
                (Ok(a), Ok(b)) => {
                    let opaque = vec![1.0; a.pixels.len()];
                    let mut report = compare(&a, &b, &opaque);
                    let max_abs = a
                        .pixels
                        .iter()
                        .zip(&b.pixels)
                        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| (a - b).abs()))
                        .fold(0.0_f64, f64::max);
                    report["maxAbsDifference"] = json!(max_abs);
                    report
                }
                (Err(error), _) | (_, Err(error)) => json!({ "status": "error", "error": error }),
            };
            println!("{report}");
            Ok(())
        }
        _ => Err(
            "usage: v2-codec-candidates inputs <dir> | run <dir> [--corpus <root>] | decode … | agree …"
                .into(),
        ),
    }
}

/// Peak resident memory of this process, in bytes (macOS reports `ru_maxrss` in bytes, Linux in KiB).
fn peak_rss() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    #[allow(unsafe_code, reason = "getrusage only writes the rusage it is given")]
    // SAFETY: `usage` is a valid out-pointer for one rusage.
    let status = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
    if status != 0 {
        return None;
    }
    #[allow(unsafe_code, reason = "getrusage succeeded, so it initialised the struct")]
    // SAFETY: as above.
    let usage = unsafe { usage.assume_init() };
    let rss = u64::try_from(usage.ru_maxrss).ok()?;
    Some(if cfg!(target_os = "macos") {
        rss
    } else {
        rss * 1024
    })
}

fn container_named(name: &str) -> Result<Container> {
    match name {
        "avif" => Ok(Container::Avif),
        "jxl" => Ok(Container::JpegXl),
        other => Err(format!("unknown container {other}").into()),
    }
}

fn working(width: u32, height: u32, rgb: &[f32]) -> WorkingImage {
    WorkingImage {
        width,
        height,
        pixels: rgb
            .chunks_exact(3)
            .map(|p| [p[0], p[1], p[2]].map(f64::from))
            .collect(),
    }
}

/// One decode in this process: timing, peak memory, and the fidelity measures asked for.
fn decode_once(
    candidate: &str,
    container: Container,
    file: &Path,
    fixture: Option<&str>,
    reference: Option<&str>,
) -> Result<Value> {
    let bytes = std::fs::read(file)?;
    let start = Instant::now();
    let decoded = candidates::decode(candidate, container, &bytes);
    let total_ms = start.elapsed().as_secs_f64() * 1000.0;
    let decoded = match decoded {
        Ok(decoded) => decoded,
        Err(error) => return Ok(json!({ "status": "error", "error": error, "peakRssBytes": peak_rss() })),
    };
    let mut report = json!({
        "status": "ok",
        "totalMs": total_ms,
        "codecMs": decoded.codec_ms,
        "peakRssBytes": peak_rss(),
        "size": [decoded.width, decoded.height],
        "sourceBits": decoded.source_bits,
        "signal": decoded.signal,
    });
    let image = working(decoded.width, decoded.height, &decoded.rgb);
    if let Some(id) = fixture {
        let fixture = fixtures::all()?
            .into_iter()
            .find(|f| f.id == id)
            .ok_or("unknown fixture")?;
        report["criterion3"] = serde_json::to_value(measure(&fixture, &image).map_err(|e| e.to_string())?)?;
        // Per-patch values only on request (V2_CANDIDATES_PATCHES=1): they make the report long.
        if std::env::var_os("V2_CANDIDATES_PATCHES").is_none()
            && let Some(patches) = report["criterion3"].get_mut("patches")
        {
            *patches = Value::Null;
        }
    }
    if let Some(reference) = reference {
        // A reference the v2 path cannot read (PFM, PGX) is the harness's limit, not the candidate's.
        report["reference"] = match media_reference(Path::new(reference)) {
            Ok((target, alpha)) => compare(&image, &target, &alpha),
            Err(error) => json!({ "status": "unreadable-reference", "error": error.to_string() }),
        };
    }
    Ok(report)
}

/// A corpus reference decoded by the v2 path of `media-decode`, with its alpha.
fn media_reference(path: &Path) -> Result<(WorkingImage, Vec<f32>)> {
    let bytes = std::fs::read(path)?;
    let extension = path.extension().and_then(|e| e.to_str());
    let decoded = media_decode::decode_working_named(&bytes, extension, media_decode::Limits::default())?;
    let alpha = decoded.pixels().chunks_exact(4).map(|p| p[3].to_f32()).collect();
    Ok((WorkingImage::from_decoded(&decoded), alpha))
}

#[allow(clippy::cast_precision_loss, reason = "pixel counts are far below 2^52")]
/// ΔE2000 over the pixels the reference shows opaque: a transparent pixel's colour is undefined.
fn compare(input: &WorkingImage, reference: &WorkingImage, alpha: &[f32]) -> Value {
    if (input.width, input.height) != (reference.width, reference.height) {
        return json!({ "status": "size-mismatch", "size": [input.width, input.height], "referenceSize": [reference.width, reference.height] });
    }
    let (mut sum, mut max, mut count) = (0.0_f64, 0.0_f64, 0_usize);
    for ((a, b), alpha) in input.pixels.iter().zip(&reference.pixels).zip(alpha) {
        if *alpha < 0.999 {
            continue;
        }
        let delta = delta_e2000(
            lab_from_linear(Primaries::Rec2020, *a),
            lab_from_linear(Primaries::Rec2020, *b),
        );
        sum += delta;
        max = max.max(delta);
        count += 1;
    }
    json!({ "status": "ok", "opaquePixels": count, "meanDeltaE2000": sum / count.max(1) as f64, "maxDeltaE2000": max })
}

/// Runs `decode` in a child process, killed after [`TIMEOUT`].
fn child(arguments: &[String]) -> Value {
    let Ok(exe) = std::env::current_exe() else {
        return json!({ "status": "error", "error": "no executable path" });
    };
    let spawned = Command::new(exe)
        .args(arguments)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut process = match spawned {
        Ok(process) => process,
        Err(error) => return json!({ "status": "error", "error": error.to_string() }),
    };
    let start = Instant::now();
    loop {
        match process.try_wait() {
            Ok(Some(status)) => {
                let output = process.wait_with_output().map(|o| o.stdout).unwrap_or_default();
                return if status.success() {
                    serde_json::from_slice(&output)
                        .unwrap_or_else(|_| json!({ "status": "error", "error": "unreadable child report" }))
                } else {
                    json!({ "status": "crash", "exit": status.code(), "signal": status_signal(&status) })
                };
            }
            Ok(None) if start.elapsed() > TIMEOUT => {
                let _ = process.kill();
                let _ = process.wait();
                return json!({ "status": "timeout", "afterS": TIMEOUT.as_secs() });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => return json!({ "status": "error", "error": error.to_string() }),
        }
    }
}

#[cfg(unix)]
fn status_signal(status: &std::process::ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(status)
}

#[cfg(not(unix))]
const fn status_signal(_: &std::process::ExitStatus) -> Option<i32> {
    None
}

struct Input {
    id: String,
    path: PathBuf,
    container: Container,
    fixture: Option<String>,
    reference: Option<PathBuf>,
    origin: &'static str,
}

fn container_of(path: &Path) -> Option<Container> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("avif") => Some(Container::Avif),
        Some("jxl") => Some(Container::JpegXl),
        _ => None,
    }
}

fn collect_inputs(dir: &Path, corpus: Option<&Path>) -> Result<Vec<Input>> {
    let listing: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("inputs.json"))?)?;
    let mut inputs = Vec::new();
    for entry in listing["inputs"].as_array().into_iter().flatten() {
        let path = dir.join(entry["file"].as_str().unwrap_or_default());
        let Some(container) = container_of(&path) else {
            continue;
        };
        inputs.push(Input {
            id: entry["id"].as_str().unwrap_or_default().to_owned(),
            path,
            container,
            fixture: entry["fixture"].as_str().map(str::to_owned),
            reference: None,
            origin: "generated",
        });
    }
    if let Some(root) = corpus {
        let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/v2-corpus/manifest.json");
        let manifest: Value = serde_json::from_str(&std::fs::read_to_string(manifest_path)?)?;
        let files: Vec<&Value> = manifest["files"].as_array().into_iter().flatten().collect();
        for entry in &files {
            let path = root.join(entry["file"].as_str().unwrap_or_default());
            let Some(container) = container_of(&path) else {
                continue;
            };
            // Corpus files are untrusted: only a file whose digest matches the manifest is decoded.
            let Ok(bytes) = std::fs::read(&path) else { continue };
            if json!(format!("{:x}", Sha256::digest(&bytes))) != entry["sha256"] {
                eprintln!(
                    "v2-codec-candidates: {} does not match its manifest digest; skipped",
                    entry["id"]
                );
                continue;
            }
            let reference = entry["reference"].as_str().and_then(|id| {
                files
                    .iter()
                    .find(|f| f["id"] == json!(id))
                    .map(|f| root.join(f["file"].as_str().unwrap_or_default()))
            });
            inputs.push(Input {
                id: entry["id"].as_str().unwrap_or_default().to_owned(),
                path,
                container,
                fixture: None,
                reference,
                origin: "corpus",
            });
        }
    }
    Ok(inputs)
}

fn run_all(
    dir: &Path,
    corpus: Option<&Path>,
    samples: usize,
    jxl_label: Option<&str>,
    only: Option<&str>,
) -> Result<Value> {
    let mut rows = Vec::new();
    for input in collect_inputs(dir, corpus)? {
        for (candidate, container) in CANDIDATES.iter().copied().filter(|(_, c)| *c == input.container) {
            if (candidate == "imageio" && !cfg!(target_os = "macos")) || only.is_some_and(|o| o != candidate)
            {
                continue;
            }
            let label = match (candidate, jxl_label) {
                ("jxl-oxide", Some(version)) => format!("jxl-oxide-{version}"),
                _ => candidate.to_owned(),
            };
            let container_name = if container == Container::Avif {
                "avif"
            } else {
                "jxl"
            };
            let mut arguments = vec![
                "decode".to_owned(),
                candidate.to_owned(),
                container_name.to_owned(),
                input.path.display().to_string(),
            ];
            if let Some(fixture) = &input.fixture {
                arguments.extend(["--fixture".to_owned(), fixture.clone()]);
            }
            if let Some(reference) = &input.reference {
                arguments.extend(["--reference".to_owned(), reference.display().to_string()]);
            }
            let attempts: Vec<Value> = (0..samples.max(1)).map(|_| child(&arguments)).collect();
            rows.push(json!({
                "input": input.id,
                "origin": input.origin,
                "container": container_name,
                "candidate": label,
                "attempts": attempts,
            }));
        }
    }
    Ok(json!({ "schema": SCHEMA, "timeoutS": TIMEOUT.as_secs(), "rows": rows }))
}
