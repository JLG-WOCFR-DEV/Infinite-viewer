//! Local benchmark harness for the staged file-type sidecar.

use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use atlas_file_type_core::{
    DetectionCancellation, DetectorDescriptor, FileTypeDetectionOutcome, FileTypeDetectionRequest,
    FileTypeDetectionRunner, FileTypeDetectionRunnerConfig, FileTypeSourceFingerprint,
};
use atlas_file_type_supervisor::{
    ExpectedArtifact, FileTypeSupervisor, SidecarFileTypeDetector, SidecarSpec, SupervisorConfig,
};
use atlas_native_file_id::{NativeFileIdProbe, probe_file};
use atlas_native_path_key::NativePathKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;
use uuid::Uuid;

const REPORT_SCHEMA: &str = "infinite-viewer/file-type-benchmark";
const REPORT_SCHEMA_VERSION: u32 = 1;
const MANIFEST_COMPONENT: &str = "infinite-viewer-file-type-sidecar";
const EXPECTED_MAGIKA_VERSION: &str = "1.1.0";
const EXPECTED_ONNX_RUNTIME_VERSION: &str = "1.24.2";
const EXPECTED_MODEL_NAME: &str = "standard_v3_3";
const EXPECTED_MODEL_SHA256: &str = "fe2d2eb49c5f88a9e0a6c048e15d6ffdf86235519c2afc535044de433169ec8c";
const MAX_SAMPLES: usize = 100_000;
const EXPECTED_ADAPTER_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
struct Cli {
    stage: PathBuf,
    source: PathBuf,
    samples: usize,
    output: PathBuf,
    machine: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StageManifest {
    schema_version: u32,
    component: String,
    target: String,
    source_git_sha: String,
    build_profile: String,
    magika: String,
    onnx_runtime: String,
    model: ModelManifest,
    files: Vec<ManifestFile>,
    rust_dependencies: Vec<RustDependency>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModelManifest {
    name: String,
    sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ManifestFile {
    name: String,
    role: String,
    bytes: u64,
    sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RustDependency {
    name: String,
    version: String,
    license: Option<String>,
    source: String,
}

#[derive(Debug)]
struct StageEvidence {
    spec: SidecarSpec,
    source_git_sha: String,
    magika: String,
    onnx_runtime: String,
    model_name: String,
    model_sha256: String,
    sidecar_sha256: String,
    manifest_sha256: String,
    sidecar_bytes: u64,
    runtime_bytes: u64,
    stage_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkReport {
    schema: &'static str,
    schema_version: u32,
    git_sha: String,
    git_dirty: bool,
    machine: String,
    os: &'static str,
    arch: &'static str,
    rust_version: String,
    lab_release_build: bool,
    workload: WorkloadEvidence,
    detector: DetectorEvidence,
    startup_us: u64,
    latency_us: LatencyEvidence,
    samples: usize,
    duration_ms: f64,
    throughput_per_second: f64,
    artifacts: ArtifactEvidence,
    supervisor: SupervisorEvidence,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkloadEvidence {
    method: &'static str,
    input_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DetectorEvidence {
    magika_version: String,
    onnx_runtime_version: String,
    model_name: String,
    model_sha256: String,
    adapter_version: &'static str,
    mode: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LatencyEvidence {
    p50: u64,
    p95: u64,
    p99: u64,
    max: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtifactEvidence {
    #[serde(rename = "sidecarBytes")]
    sidecar: u64,
    sidecar_sha256: String,
    #[serde(rename = "runtimeBytes")]
    runtime: u64,
    #[serde(rename = "stageBytes")]
    stage: u64,
    manifest_sha256: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SupervisorEvidence {
    starts: u64,
    kills: u64,
    reaps: u64,
}

#[derive(Debug, Error)]
enum LabError {
    #[error("file type lab arguments are invalid")]
    Arguments,
    #[error("file type lab staged manifest is invalid")]
    Manifest,
    #[error("file type lab source is invalid or changed")]
    Source,
    #[error("file type lab benchmark detection failed")]
    Detection,
    #[error("file type lab evidence is unavailable")]
    Evidence,
    #[error("file type lab output failed")]
    Output,
}

#[tokio::main]
async fn main() {
    if let Err(error) = run(env::args_os().skip(1)).await {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

async fn run(arguments: impl IntoIterator<Item = OsString>) -> Result<(), LabError> {
    let cli = parse_cli(arguments)?;
    if cfg!(debug_assertions) {
        return Err(LabError::Evidence);
    }
    ensure_clean_workspace()?;
    let source_git_sha = git_sha()?;
    let stage = load_stage(&cli.stage)?;
    if stage.source_git_sha != source_git_sha {
        return Err(LabError::Evidence);
    }
    let fingerprint = fingerprint_source(&cli.source)?;
    let source_path = NativePathKey::from_absolute_path(&cli.source).map_err(|_| LabError::Source)?;
    let descriptor = DetectorDescriptor::new(
        "magika",
        EXPECTED_ADAPTER_VERSION,
        &stage.model_name,
        "high-confidence",
    )
    .map_err(|_| LabError::Manifest)?;
    let supervisor_config = SupervisorConfig::new(
        Duration::from_secs(30),
        Duration::from_millis(250),
        Duration::from_mins(5),
        8 * 1024,
    )
    .map_err(|_| LabError::Manifest)?;
    let supervisor = FileTypeSupervisor::new(stage.spec, supervisor_config);
    let metrics = supervisor.metrics();
    let detector = SidecarFileTypeDetector::new(supervisor, descriptor);
    let runner_config =
        FileTypeDetectionRunnerConfig::new(Duration::from_secs(30), 1, 0).map_err(|_| LabError::Manifest)?;
    let runner = FileTypeDetectionRunner::new(runner_config);

    let startup_started = Instant::now();
    detect_once(&runner, &detector, &source_path, &fingerprint).await?;
    let startup_us = duration_us(startup_started.elapsed())?;

    let measured_started = Instant::now();
    let mut latencies = Vec::with_capacity(cli.samples);
    for _ in 0..cli.samples {
        let started = Instant::now();
        detect_once(&runner, &detector, &source_path, &fingerprint).await?;
        latencies.push(duration_us(started.elapsed())?);
    }
    let measured = measured_started.elapsed();
    let duration_ms = measured.as_secs_f64() * 1_000.0;
    if measured.is_zero() {
        return Err(LabError::Evidence);
    }
    let samples_u32 = u32::try_from(cli.samples).map_err(|_| LabError::Evidence)?;
    let throughput_per_second = f64::from(samples_u32) / measured.as_secs_f64();
    let latency_us = percentiles(&mut latencies)?;
    drop(detector);
    let shutdown_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while metrics.is_running() && tokio::time::Instant::now() < shutdown_deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    if metrics.is_running() || metrics.starts() != metrics.reaps() {
        return Err(LabError::Evidence);
    }
    ensure_clean_workspace()?;
    if git_sha()? != source_git_sha {
        return Err(LabError::Evidence);
    }
    let report = BenchmarkReport {
        schema: REPORT_SCHEMA,
        schema_version: REPORT_SCHEMA_VERSION,
        git_sha: source_git_sha,
        git_dirty: false,
        machine: cli.machine,
        os: env::consts::OS,
        arch: env::consts::ARCH,
        rust_version: rust_version()?,
        lab_release_build: true,
        workload: WorkloadEvidence {
            method: "singleSourceWarmRepeated",
            input_bytes: fingerprint.byte_size(),
        },
        detector: DetectorEvidence {
            magika_version: stage.magika,
            onnx_runtime_version: stage.onnx_runtime,
            model_name: stage.model_name,
            model_sha256: stage.model_sha256,
            adapter_version: EXPECTED_ADAPTER_VERSION,
            mode: "high-confidence",
        },
        startup_us,
        latency_us,
        samples: cli.samples,
        duration_ms,
        throughput_per_second,
        artifacts: ArtifactEvidence {
            sidecar: stage.sidecar_bytes,
            sidecar_sha256: stage.sidecar_sha256,
            runtime: stage.runtime_bytes,
            stage: stage.stage_bytes,
            manifest_sha256: stage.manifest_sha256,
        },
        supervisor: SupervisorEvidence {
            starts: metrics.starts(),
            kills: metrics.kills(),
            reaps: metrics.reaps(),
        },
    };
    write_report(&cli.output, &report)
}

async fn detect_once(
    runner: &FileTypeDetectionRunner,
    detector: &SidecarFileTypeDetector,
    source_path: &NativePathKey,
    fingerprint: &FileTypeSourceFingerprint,
) -> Result<(), LabError> {
    let request = FileTypeDetectionRequest::new(
        Uuid::new_v4(),
        Uuid::new_v4(),
        source_path.clone(),
        fingerprint.clone(),
        None::<String>,
    )
    .map_err(|_| LabError::Source)?;
    let outcome = runner
        .detect(detector, &request, &DetectionCancellation::default())
        .await;
    if matches!(outcome, FileTypeDetectionOutcome::Detected(_)) {
        Ok(())
    } else {
        Err(LabError::Detection)
    }
}

fn parse_cli(arguments: impl IntoIterator<Item = OsString>) -> Result<Cli, LabError> {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    if arguments.first().and_then(|value| value.to_str()) != Some("benchmark") {
        return Err(LabError::Arguments);
    }
    let mut stage = None;
    let mut source = None;
    let mut samples = None;
    let mut output = None;
    let mut machine = None;
    let mut index = 1;
    while index < arguments.len() {
        let flag = arguments[index].to_str().ok_or(LabError::Arguments)?;
        let value = arguments.get(index + 1).ok_or(LabError::Arguments)?;
        match flag {
            "--stage" if stage.is_none() => stage = Some(PathBuf::from(value)),
            "--source" if source.is_none() => source = Some(PathBuf::from(value)),
            "--samples" if samples.is_none() => {
                samples = Some(
                    value
                        .to_str()
                        .ok_or(LabError::Arguments)?
                        .parse::<usize>()
                        .map_err(|_| LabError::Arguments)?,
                );
            }
            "--output" if output.is_none() => output = Some(PathBuf::from(value)),
            "--machine" if machine.is_none() => {
                machine = Some(value.to_str().ok_or(LabError::Arguments)?.to_owned());
            }
            _ => return Err(LabError::Arguments),
        }
        index += 2;
    }
    let cli = Cli {
        stage: stage.ok_or(LabError::Arguments)?,
        source: source.ok_or(LabError::Arguments)?,
        samples: samples.ok_or(LabError::Arguments)?,
        output: output.ok_or(LabError::Arguments)?,
        machine: machine.ok_or(LabError::Arguments)?,
    };
    if !cli.stage.is_absolute()
        || !cli.source.is_absolute()
        || !cli.output.is_absolute()
        || cli.samples == 0
        || cli.samples > MAX_SAMPLES
        || !safe_identifier(&cli.machine)
        || cli.output.extension().and_then(|value| value.to_str()) != Some("json")
    {
        return Err(LabError::Arguments);
    }
    Ok(cli)
}

fn safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.is_ascii()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn load_stage(stage: &Path) -> Result<StageEvidence, LabError> {
    let manifest_bytes = fs::read(stage.join("manifest.json")).map_err(|_| LabError::Manifest)?;
    if manifest_bytes.len() > 1024 * 1024 {
        return Err(LabError::Manifest);
    }
    let manifest_sha256 = format!("{:x}", Sha256::digest(&manifest_bytes));
    let manifest: StageManifest = serde_json::from_slice(&manifest_bytes).map_err(|_| LabError::Manifest)?;
    validate_manifest_header(&manifest)?;
    let mut sidecar = None;
    let mut runtimes = Vec::new();
    let mut runtime_names = Vec::new();
    let mut sidecar_bytes = 0_u64;
    let mut sidecar_sha256 = None;
    let mut runtime_bytes = 0_u64;
    let mut stage_bytes = u64::try_from(manifest_bytes.len()).map_err(|_| LabError::Manifest)?;
    for entry in &manifest.files {
        let path = safe_stage_file(stage, &entry.name)?;
        let digest = decode_sha256(&entry.sha256)?;
        verify_staged_file(&path, entry.bytes, &digest)?;
        stage_bytes = stage_bytes.checked_add(entry.bytes).ok_or(LabError::Manifest)?;
        match entry.role.as_str() {
            "sidecar" if sidecar.is_none() && entry.name == expected_sidecar_name() => {
                sidecar_bytes = entry.bytes;
                sidecar_sha256 = Some(entry.sha256.clone());
                sidecar = Some(ExpectedArtifact::new(path, digest).map_err(|_| LabError::Manifest)?);
            }
            "runtime"
                if expected_runtime_names().contains(&entry.name.as_str())
                    && expected_runtime_sha256(&entry.name) == Some(entry.sha256.as_str()) =>
            {
                runtime_bytes = runtime_bytes.checked_add(entry.bytes).ok_or(LabError::Manifest)?;
                runtime_names.push(entry.name.as_str());
                runtimes.push(ExpectedArtifact::new(path, digest).map_err(|_| LabError::Manifest)?);
            }
            "notice" | "license" => {}
            _ => return Err(LabError::Manifest),
        }
    }
    runtime_names.sort_unstable();
    let mut expected_runtimes = expected_runtime_names().to_vec();
    expected_runtimes.sort_unstable();
    if runtime_names != expected_runtimes {
        return Err(LabError::Manifest);
    }
    let spec = SidecarSpec::new(
        sidecar.ok_or(LabError::Manifest)?,
        runtimes,
        std::iter::empty::<OsString>(),
    )
    .map_err(|_| LabError::Manifest)?;
    Ok(StageEvidence {
        spec,
        source_git_sha: manifest.source_git_sha,
        magika: manifest.magika,
        onnx_runtime: manifest.onnx_runtime,
        model_name: manifest.model.name,
        model_sha256: manifest.model.sha256,
        sidecar_sha256: sidecar_sha256.ok_or(LabError::Manifest)?,
        manifest_sha256,
        sidecar_bytes,
        runtime_bytes,
        stage_bytes,
    })
}

fn validate_manifest_header(manifest: &StageManifest) -> Result<(), LabError> {
    if manifest.schema_version != 1
        || manifest.component != MANIFEST_COMPONENT
        || manifest.build_profile != "release"
        || manifest.source_git_sha.len() != 40
        || !manifest
            .source_git_sha
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        || manifest.magika != EXPECTED_MAGIKA_VERSION
        || manifest.onnx_runtime != EXPECTED_ONNX_RUNTIME_VERSION
        || manifest.model.name != EXPECTED_MODEL_NAME
        || manifest.model.sha256 != EXPECTED_MODEL_SHA256
        || !safe_identifier(&manifest.target)
        || !safe_identifier(&manifest.magika)
        || !safe_identifier(&manifest.onnx_runtime)
        || !safe_identifier(&manifest.model.name)
        || decode_sha256(&manifest.model.sha256).is_err()
        || manifest.files.is_empty()
        || manifest.rust_dependencies.is_empty()
        || manifest.target != expected_target()
    {
        return Err(LabError::Manifest);
    }
    if manifest.rust_dependencies.iter().any(|dependency| {
        !safe_identifier(&dependency.name)
            || !safe_version(&dependency.version)
            || dependency.source.is_empty()
            || dependency
                .license
                .as_deref()
                .is_some_and(|license| license.len() > 256 || !license.is_ascii())
    }) {
        return Err(LabError::Manifest);
    }
    Ok(())
}

fn safe_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.is_ascii()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

const fn expected_sidecar_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "atlas-file-type-worker.exe"
    } else {
        "atlas-file-type-worker"
    }
}

const fn expected_runtime_names() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["onnxruntime.dll", "onnxruntime_providers_shared.dll"]
    } else if cfg!(target_os = "linux") {
        &["libonnxruntime.so"]
    } else {
        &["libonnxruntime.dylib"]
    }
}

fn expected_runtime_sha256(name: &str) -> Option<&'static str> {
    if cfg!(test) && expected_runtime_names().contains(&name) {
        return Some("d92c6a81b2ff50096bcda80885427d1f59a25b5f483f7055523504925d16ab23");
    }
    match name {
        #[cfg(target_os = "macos")]
        "libonnxruntime.dylib" => Some("87df6f94dd559ea958748adc80fd4c46d91c52bc025771f513291d155539590a"),
        #[cfg(target_os = "linux")]
        "libonnxruntime.so" => Some("ffc84d48e845cf0b562ba4ea5ca32aaafc0d4069019fef4f63095b307d0270ad"),
        #[cfg(target_os = "windows")]
        "onnxruntime.dll" => Some("114947d633e6844ce3c4b51ef6678f776628571d08a5763859c61642c8dcca9c"),
        #[cfg(target_os = "windows")]
        "onnxruntime_providers_shared.dll" => {
            Some("c10763a3764f5c292072533560c341565be64f38fd2807ed5035cd177d3bbb26")
        }
        _ => None,
    }
}

const fn expected_target() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "x86_64-pc-windows-msvc"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "x86_64-unknown-linux-gnu"
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64")
    )))]
    {
        "unsupported"
    }
}

fn safe_stage_file(stage: &Path, name: &str) -> Result<PathBuf, LabError> {
    let mut components = Path::new(name).components();
    let Some(Component::Normal(_)) = components.next() else {
        return Err(LabError::Manifest);
    };
    if components.next().is_some() || !name.is_ascii() || name.len() > 128 {
        return Err(LabError::Manifest);
    }
    Ok(stage.join(name))
}

fn decode_sha256(value: &str) -> Result<[u8; 32], LabError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    {
        return Err(LabError::Manifest);
    }
    let mut output = [0_u8; 32];
    for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
        let text = std::str::from_utf8(pair).map_err(|_| LabError::Manifest)?;
        output[index] = u8::from_str_radix(text, 16).map_err(|_| LabError::Manifest)?;
    }
    Ok(output)
}

fn verify_staged_file(path: &Path, expected_bytes: u64, expected_sha256: &[u8; 32]) -> Result<(), LabError> {
    let path_metadata = fs::symlink_metadata(path).map_err(|_| LabError::Manifest)?;
    if !path_metadata.file_type().is_file() || path_metadata.file_type().is_symlink() {
        return Err(LabError::Manifest);
    }
    let mut file = File::open(path).map_err(|_| LabError::Manifest)?;
    let metadata = file.metadata().map_err(|_| LabError::Manifest)?;
    if !metadata.file_type().is_file() || metadata.len() != expected_bytes {
        return Err(LabError::Manifest);
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 8 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|_| LabError::Manifest)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let observed: [u8; 32] = hasher.finalize().into();
    if &observed == expected_sha256 {
        Ok(())
    } else {
        Err(LabError::Manifest)
    }
}

fn fingerprint_source(path: &Path) -> Result<FileTypeSourceFingerprint, LabError> {
    let file = File::open(path).map_err(|_| LabError::Source)?;
    let metadata = file.metadata().map_err(|_| LabError::Source)?;
    if !metadata.file_type().is_file() {
        return Err(LabError::Source);
    }
    let file_id = match probe_file(&file).map_err(|_| LabError::Source)? {
        NativeFileIdProbe::Supported(value) => value,
        NativeFileIdProbe::Unsupported(_) => return Err(LabError::Source),
    };
    let (seconds, nanoseconds) = native_timestamp(metadata.modified().map_err(|_| LabError::Source)?)?;
    FileTypeSourceFingerprint::new(file_id, metadata.len(), seconds, nanoseconds)
        .map_err(|_| LabError::Source)
}

fn native_timestamp(time: SystemTime) -> Result<(i64, u32), LabError> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => Ok((
            i64::try_from(duration.as_secs()).map_err(|_| LabError::Source)?,
            duration.subsec_nanos(),
        )),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs()).map_err(|_| LabError::Source)?;
            if duration.subsec_nanos() == 0 {
                Ok((seconds.checked_neg().ok_or(LabError::Source)?, 0))
            } else {
                Ok((
                    seconds
                        .checked_neg()
                        .and_then(|value| value.checked_sub(1))
                        .ok_or(LabError::Source)?,
                    1_000_000_000 - duration.subsec_nanos(),
                ))
            }
        }
    }
}

fn duration_us(duration: Duration) -> Result<u64, LabError> {
    u64::try_from(duration.as_micros()).map_err(|_| LabError::Evidence)
}

fn percentiles(samples: &mut [u64]) -> Result<LatencyEvidence, LabError> {
    if samples.is_empty() {
        return Err(LabError::Evidence);
    }
    samples.sort_unstable();
    Ok(LatencyEvidence {
        p50: nearest_rank(samples, 50),
        p95: nearest_rank(samples, 95),
        p99: nearest_rank(samples, 99),
        max: *samples.last().ok_or(LabError::Evidence)?,
    })
}

fn nearest_rank(samples: &[u64], percentile: usize) -> u64 {
    let rank = samples.len().saturating_mul(percentile).div_ceil(100);
    samples[rank.saturating_sub(1).min(samples.len() - 1)]
}

fn git_sha() -> Result<String, LabError> {
    let workspace = workspace_root()?;
    safe_command_output(
        Command::new("git").args([
            "-C",
            workspace.to_str().ok_or(LabError::Evidence)?,
            "rev-parse",
            "HEAD",
        ]),
        40,
    )
    .and_then(|value| {
        if value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(value)
        } else {
            Err(LabError::Evidence)
        }
    })
}

fn workspace_root() -> Result<&'static Path, LabError> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or(LabError::Evidence)
}

fn ensure_clean_workspace() -> Result<(), LabError> {
    let output = Command::new("git")
        .args([
            "-C",
            workspace_root()?.to_str().ok_or(LabError::Evidence)?,
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
        ])
        .output()
        .map_err(|_| LabError::Evidence)?;
    if output.status.success() && output.stderr.is_empty() && output.stdout.is_empty() {
        Ok(())
    } else {
        Err(LabError::Evidence)
    }
}

fn rust_version() -> Result<String, LabError> {
    safe_command_output(Command::new("rustc").arg("--version"), 128)
}

fn safe_command_output(command: &mut Command, maximum: usize) -> Result<String, LabError> {
    let output = command.output().map_err(|_| LabError::Evidence)?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(LabError::Evidence);
    }
    let value = std::str::from_utf8(&output.stdout)
        .map_err(|_| LabError::Evidence)?
        .trim()
        .to_owned();
    if value.is_empty()
        || value.len() > maximum
        || !value.is_ascii()
        || value.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err(LabError::Evidence);
    }
    Ok(value)
}

fn write_report(path: &Path, report: &BenchmarkReport) -> Result<(), LabError> {
    if path.exists() {
        return Err(LabError::Output);
    }
    let parent = path.parent().ok_or(LabError::Output)?;
    let mut temporary = NamedTempFile::new_in(parent).map_err(|_| LabError::Output)?;
    serde_json::to_writer_pretty(&mut temporary, report).map_err(|_| LabError::Output)?;
    temporary.write_all(b"\n").map_err(|_| LabError::Output)?;
    temporary.as_file().sync_all().map_err(|_| LabError::Output)?;
    temporary.persist_noclobber(path).map_err(|_| LabError::Output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn absolute(name: &str) -> OsString {
        env::temp_dir().join(name).into_os_string()
    }

    #[test]
    fn cli_requires_exact_absolute_safe_contract() {
        let cli = parse_cli([
            OsString::from("benchmark"),
            OsString::from("--stage"),
            absolute("stage"),
            OsString::from("--source"),
            absolute("source.bin"),
            OsString::from("--samples"),
            OsString::from("10000"),
            OsString::from("--output"),
            absolute("report.json"),
            OsString::from("--machine"),
            OsString::from("mac-m4-24gb"),
        ])
        .unwrap_or_else(|error| unreachable!("valid CLI must parse: {error}"));
        assert_eq!(cli.samples, 10_000);
        assert!(
            parse_cli([
                OsString::from("benchmark"),
                OsString::from("--stage"),
                absolute("stage"),
                OsString::from("--source"),
                absolute("source"),
                OsString::from("--samples"),
                OsString::from("1"),
                OsString::from("--output"),
                absolute("out.json"),
                OsString::from("--machine"),
                OsString::from("../../secret"),
            ])
            .is_err()
        );
    }

    #[test]
    fn nearest_rank_percentiles_are_exact() {
        let mut samples = vec![
            100, 1, 50, 3, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
        ];
        let values =
            percentiles(&mut samples).unwrap_or_else(|error| unreachable!("samples must aggregate: {error}"));
        assert_eq!(values.p50, 10);
        assert_eq!(values.p95, 50);
        assert_eq!(values.p99, 100);
        assert_eq!(values.max, 100);
    }

    #[test]
    fn strict_manifest_rejects_unknown_and_traversing_input() {
        let unknown = br#"{"schemaVersion":1,"component":"x","extra":true}"#;
        assert!(serde_json::from_slice::<StageManifest>(unknown).is_err());
        assert!(safe_stage_file(Path::new("/tmp/stage"), "../secret").is_err());
        assert!(safe_stage_file(Path::new("/tmp/stage"), "nested/file").is_err());
    }

    #[test]
    fn staged_manifest_parses_exact_artifact_evidence() {
        let directory = tempfile::TempDir::new()
            .unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        fs::write(directory.path().join(expected_sidecar_name()), b"sidecar")
            .unwrap_or_else(|error| unreachable!("sidecar fixture must write: {error}"));
        let mut files = vec![serde_json::json!({
            "name": expected_sidecar_name(),
            "role": "sidecar",
            "bytes": 7,
            "sha256": fixture_sha256(b"sidecar"),
        })];
        let runtime_names = expected_runtime_names();
        for name in runtime_names {
            fs::write(directory.path().join(name), b"runtime")
                .unwrap_or_else(|error| unreachable!("runtime fixture must write: {error}"));
            files.push(serde_json::json!({
                "name": name,
                "role": "runtime",
                "bytes": 7,
                "sha256": fixture_sha256(b"runtime"),
            }));
        }
        let manifest = serde_json::json!({
            "schemaVersion": 1,
            "component": MANIFEST_COMPONENT,
            "target": expected_target(),
            "sourceGitSha": "a".repeat(40),
            "buildProfile": "release",
            "magika": "1.1.0",
            "onnxRuntime": "1.24.2",
            "model": {
                "name": "standard_v3_3",
                "sha256": EXPECTED_MODEL_SHA256,
            },
            "files": files,
            "rustDependencies": [{
                "name": "magika",
                "version": "1.1.0",
                "license": "Apache-2.0",
                "source": "registry+https://example.invalid/index",
            }],
        });
        fs::write(
            directory.path().join("manifest.json"),
            serde_json::to_vec(&manifest)
                .unwrap_or_else(|error| unreachable!("manifest must serialize: {error}")),
        )
        .unwrap_or_else(|error| unreachable!("manifest fixture must write: {error}"));
        let evidence = load_stage(directory.path())
            .unwrap_or_else(|error| unreachable!("staged evidence must parse: {error}"));
        assert_eq!(evidence.sidecar_bytes, 7);
        assert_eq!(
            evidence.runtime_bytes,
            7 * u64::try_from(runtime_names.len()).unwrap_or_else(|_| unreachable!("runtime count fits u64"))
        );
        let debug = format!("{:?}", evidence.spec);
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains(directory.path().to_string_lossy().as_ref()));
    }

    fn fixture_sha256(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    #[test]
    fn report_json_contains_no_native_paths_or_source_bytes() {
        let report = BenchmarkReport {
            schema: REPORT_SCHEMA,
            schema_version: 1,
            git_sha: "a".repeat(40),
            git_dirty: false,
            machine: "safe-machine".to_owned(),
            os: "macos",
            arch: "aarch64",
            rust_version: "rustc 1.96.0".to_owned(),
            lab_release_build: true,
            workload: WorkloadEvidence {
                method: "singleSourceWarmRepeated",
                input_bytes: 42,
            },
            detector: DetectorEvidence {
                magika_version: "1.1.0".to_owned(),
                onnx_runtime_version: "1.24.2".to_owned(),
                model_name: "standard_v3_3".to_owned(),
                model_sha256: "b".repeat(64),
                adapter_version: "0.0.1",
                mode: "high-confidence",
            },
            startup_us: 1,
            latency_us: LatencyEvidence {
                p50: 2,
                p95: 3,
                p99: 4,
                max: 5,
            },
            samples: 10_000,
            duration_ms: 100.0,
            throughput_per_second: 100_000.0,
            artifacts: ArtifactEvidence {
                sidecar: 1,
                sidecar_sha256: "c".repeat(64),
                runtime: 2,
                stage: 3,
                manifest_sha256: "d".repeat(64),
            },
            supervisor: SupervisorEvidence {
                starts: 1,
                kills: 0,
                reaps: 0,
            },
        };
        let json = serde_json::to_string(&report)
            .unwrap_or_else(|error| unreachable!("report must serialize: {error}"));
        assert!(!json.contains("/private"));
        assert!(!json.contains("source"));
        assert!(!json.contains("stage/"));
        assert!(!json.contains("bytesBase64"));
    }

    #[test]
    fn atomic_output_is_no_clobber() {
        let directory = tempfile::TempDir::new()
            .unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        let output = directory.path().join("report.json");
        let report = BenchmarkReport {
            schema: REPORT_SCHEMA,
            schema_version: 1,
            git_sha: "a".repeat(40),
            git_dirty: false,
            machine: "machine".to_owned(),
            os: "test",
            arch: "test",
            rust_version: "rustc test".to_owned(),
            lab_release_build: true,
            workload: WorkloadEvidence {
                method: "singleSourceWarmRepeated",
                input_bytes: 1,
            },
            detector: DetectorEvidence {
                magika_version: "1.1.0".to_owned(),
                onnx_runtime_version: "1.24.2".to_owned(),
                model_name: "model".to_owned(),
                model_sha256: "b".repeat(64),
                adapter_version: "1",
                mode: "mode",
            },
            startup_us: 1,
            latency_us: LatencyEvidence {
                p50: 1,
                p95: 1,
                p99: 1,
                max: 1,
            },
            samples: 1,
            duration_ms: 1.0,
            throughput_per_second: 1.0,
            artifacts: ArtifactEvidence {
                sidecar: 1,
                sidecar_sha256: "c".repeat(64),
                runtime: 1,
                stage: 1,
                manifest_sha256: "d".repeat(64),
            },
            supervisor: SupervisorEvidence {
                starts: 1,
                kills: 0,
                reaps: 0,
            },
        };
        write_report(&output, &report)
            .unwrap_or_else(|error| unreachable!("first report must write: {error}"));
        assert!(write_report(&output, &report).is_err());
    }
}
