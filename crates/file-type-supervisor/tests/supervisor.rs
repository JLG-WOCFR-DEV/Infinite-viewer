use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use atlas_file_type_core::{
    DetectionCancellation, DetectorDescriptor, FileTypeDetectionOutcome, FileTypeDetectionRequest,
    FileTypeDetectionRunner, FileTypeDetectionRunnerConfig, FileTypeDetector, FileTypeSourceFingerprint,
};
use atlas_file_type_protocol::{DetectRequest, NativePathWire, SourceFingerprintWire, WorkerResponse};
use atlas_file_type_supervisor::{
    ExpectedArtifact, FileTypeSupervisor, SidecarFileTypeDetector, SidecarSpec, SupervisorCancellation,
    SupervisorConfig, SupervisorError, SupervisorMetrics,
};
use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts, NativeFileIdProbe, probe_path};
use atlas_native_path_key::NativePathKey;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use uuid::Uuid;

const fn executable() -> &'static str {
    env!("CARGO_BIN_EXE_atlas-file-type-supervisor-fixture")
}

fn spec(mode: &str, extra: impl IntoIterator<Item = OsString>) -> SidecarSpec {
    let arguments = std::iter::once(OsString::from(mode)).chain(extra);
    SidecarSpec::test_fixture(artifact(Path::new(executable())), arguments)
        .unwrap_or_else(|error| unreachable!("fixture spec must be valid: {error}"))
}

fn artifact(path: &Path) -> ExpectedArtifact {
    let bytes =
        std::fs::read(path).unwrap_or_else(|error| unreachable!("fixture artifact must read: {error}"));
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    ExpectedArtifact::new(path, digest)
        .unwrap_or_else(|error| unreachable!("fixture artifact must be valid: {error}"))
}

fn config(timeout: Duration, idle: Duration, stderr_limit: u64) -> SupervisorConfig {
    SupervisorConfig::new(timeout, Duration::from_millis(30), idle, stderr_limit)
        .unwrap_or_else(|error| unreachable!("test config must be valid: {error}"))
}

fn request() -> DetectRequest {
    #[cfg(unix)]
    let (path, parts) = (
        Path::new("/private/supervisor-fixture.bin"),
        NativeFileIdParts::Unix { device: 1, inode: 2 },
    );
    #[cfg(windows)]
    let (path, parts) = (
        Path::new(r"C:\private\supervisor-fixture.bin"),
        NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [2; 16],
        },
    );
    let file_id = NativeFileIdKey::from_parts(parts)
        .unwrap_or_else(|error| unreachable!("fixture identity must be valid: {error}"));
    DetectRequest::new(
        Uuid::new_v4(),
        Uuid::new_v4(),
        NativePathWire::from_absolute_path(path)
            .unwrap_or_else(|error| unreachable!("fixture path must be valid: {error}")),
        SourceFingerprintWire::new(file_id, 1, 2, 3)
            .unwrap_or_else(|error| unreachable!("fixture fingerprint must be valid: {error}")),
    )
    .unwrap_or_else(|error| unreachable!("fixture request must be valid: {error}"))
}

fn large_request() -> DetectRequest {
    #[cfg(unix)]
    let path = format!("/{}", "a".repeat(100_000));
    #[cfg(windows)]
    let path = format!(r"C:\{}", "a".repeat(50_000));
    #[cfg(unix)]
    let parts = NativeFileIdParts::Unix { device: 1, inode: 2 };
    #[cfg(windows)]
    let parts = NativeFileIdParts::Windows {
        volume_serial: 1,
        file_id: [2; 16],
    };
    let file_id = NativeFileIdKey::from_parts(parts)
        .unwrap_or_else(|error| unreachable!("fixture identity must be valid: {error}"));
    DetectRequest::new(
        Uuid::new_v4(),
        Uuid::new_v4(),
        NativePathWire::from_absolute_path(Path::new(&path))
            .unwrap_or_else(|error| unreachable!("large fixture path must be valid: {error}")),
        SourceFingerprintWire::new(file_id, 1, 2, 3)
            .unwrap_or_else(|error| unreachable!("fixture fingerprint must be valid: {error}")),
    )
    .unwrap_or_else(|error| unreachable!("large fixture request must be valid: {error}"))
}

fn core_request() -> FileTypeDetectionRequest {
    #[cfg(unix)]
    let (path, parts) = (
        Path::new("/private/supervisor-fixture.bin"),
        NativeFileIdParts::Unix { device: 1, inode: 2 },
    );
    #[cfg(windows)]
    let (path, parts) = (
        Path::new(r"C:\private\supervisor-fixture.bin"),
        NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [2; 16],
        },
    );
    let file_id = NativeFileIdKey::from_parts(parts)
        .unwrap_or_else(|error| unreachable!("fixture identity must be valid: {error}"));
    FileTypeDetectionRequest::new(
        Uuid::new_v4(),
        Uuid::new_v4(),
        NativePathKey::from_absolute_path(path)
            .unwrap_or_else(|error| unreachable!("fixture path must be valid: {error}")),
        FileTypeSourceFingerprint::new(file_id, 1, 2, 3)
            .unwrap_or_else(|error| unreachable!("fixture fingerprint must be valid: {error}")),
        Some("png"),
    )
    .unwrap_or_else(|error| unreachable!("fixture request must be valid: {error}"))
}

fn fixture_descriptor() -> DetectorDescriptor {
    DetectorDescriptor::new("fixture", "1", "model", "mode")
        .unwrap_or_else(|error| unreachable!("fixture descriptor must be valid: {error}"))
}

fn native_timestamp(time: SystemTime) -> (i64, u32) {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => (
            i64::try_from(duration.as_secs())
                .unwrap_or_else(|_| unreachable!("fixture seconds must fit i64")),
            duration.subsec_nanos(),
        ),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs())
                .unwrap_or_else(|_| unreachable!("fixture seconds must fit i64"));
            if duration.subsec_nanos() == 0 {
                (-seconds, 0)
            } else {
                (-seconds - 1, 1_000_000_000 - duration.subsec_nanos())
            }
        }
    }
}

fn native_core_request(path: &Path) -> FileTypeDetectionRequest {
    let metadata = std::fs::metadata(path)
        .unwrap_or_else(|error| unreachable!("native fixture metadata must read: {error}"));
    let NativeFileIdProbe::Supported(file_id) =
        probe_path(path).unwrap_or_else(|error| unreachable!("native fixture identity must read: {error}"))
    else {
        unreachable!("native smoke target must support file identities")
    };
    let (seconds, nanoseconds) = native_timestamp(
        metadata
            .modified()
            .unwrap_or_else(|error| unreachable!("native fixture mtime must read: {error}")),
    );
    FileTypeDetectionRequest::new(
        Uuid::new_v4(),
        Uuid::new_v4(),
        NativePathKey::from_absolute_path(path)
            .unwrap_or_else(|error| unreachable!("native fixture path must be valid: {error}")),
        FileTypeSourceFingerprint::new(file_id, metadata.len(), seconds, nanoseconds)
            .unwrap_or_else(|error| unreachable!("native fixture fingerprint must be valid: {error}")),
        Some("json"),
    )
    .unwrap_or_else(|error| unreachable!("native request must be valid: {error}"))
}

async fn wait_for(metrics: &SupervisorMetrics, predicate: impl Fn(&SupervisorMetrics) -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !predicate(metrics) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "supervisor metric deadline elapsed"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lazy_success_and_bounded_stderr_are_redacted() {
    let supervisor = FileTypeSupervisor::new(
        spec("stderr", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 1024),
    );
    let metrics = supervisor.metrics();
    assert!(!metrics.is_running());
    let response = supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("fixture must succeed: {error}"));
    assert!(matches!(response, WorkerResponse::Detected { .. }));
    wait_for(&metrics, |value| value.stderr_discarded_bytes() > 0).await;
    assert_eq!(metrics.starts(), 1);
    assert_eq!(metrics.stderr_retained_bytes(), 1024);
    assert!(metrics.stderr_discarded_bytes() > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn lazy_shutdown_is_idempotent_and_never_spawns() {
    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    supervisor
        .shutdown()
        .unwrap_or_else(|error| unreachable!("lazy shutdown must join: {error}"));
    supervisor
        .shutdown()
        .unwrap_or_else(|error| unreachable!("repeated shutdown must be idempotent: {error}"));
    assert_eq!(metrics.starts(), 0);
    assert_eq!(metrics.reaps(), 0);
    assert_eq!(metrics.shutdown_acks(), 0);
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Unavailable)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_shutdown_observes_ack_reaps_and_joins_before_return() {
    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("fixture must succeed: {error}"));
    supervisor
        .shutdown()
        .unwrap_or_else(|error| unreachable!("graceful shutdown must join: {error}"));
    assert!(!metrics.is_running());
    assert_eq!(metrics.starts(), 1);
    assert_eq!(metrics.shutdown_acks(), 1);
    assert_eq!(metrics.kills(), 0);
    assert_eq!(metrics.reaps(), 1);
    supervisor
        .shutdown()
        .unwrap_or_else(|error| unreachable!("terminal shutdown must remain idempotent: {error}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_shutdown_callers_share_one_join_and_acknowledgement() {
    const CALLERS: usize = 8;
    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("fixture must succeed: {error}"));
    let barrier = Arc::new(Barrier::new(CALLERS));
    let callers = (0..CALLERS)
        .map(|_| {
            let supervisor = supervisor.clone();
            let barrier = Arc::clone(&barrier);
            tokio::task::spawn_blocking(move || {
                barrier.wait();
                supervisor.shutdown()
            })
        })
        .collect::<Vec<_>>();
    for caller in callers {
        let result = tokio::time::timeout(Duration::from_secs(1), caller)
            .await
            .unwrap_or_else(|_| unreachable!("concurrent shutdown must not deadlock"))
            .unwrap_or_else(|error| unreachable!("shutdown task must join: {error}"));
        result.unwrap_or_else(|error| unreachable!("all shutdown callers must succeed: {error}"));
    }
    assert!(!metrics.is_running());
    assert_eq!(metrics.starts(), 1);
    assert_eq!(metrics.shutdown_acks(), 1);
    assert_eq!(metrics.reaps(), 1);
    assert_eq!(metrics.queued(), 0);
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Unavailable)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_interrupts_active_hang_kills_reaps_and_rejects_submissions() {
    let supervisor = FileTypeSupervisor::new(
        spec("hang", []),
        config(Duration::from_secs(2), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    let active_supervisor = supervisor.clone();
    let active = tokio::spawn(async move {
        active_supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await
    });
    wait_for(&metrics, SupervisorMetrics::is_running).await;
    let queued_supervisor = supervisor.clone();
    let queued = tokio::spawn(async move {
        queued_supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await
    });
    wait_for(&metrics, |value| value.queued() == 1).await;
    let started = tokio::time::Instant::now();
    supervisor
        .shutdown()
        .unwrap_or_else(|error| unreachable!("active shutdown must join: {error}"));
    assert!(started.elapsed() < Duration::from_millis(250));
    assert_eq!(
        active
            .await
            .unwrap_or_else(|error| unreachable!("active request task must join: {error}")),
        Err(SupervisorError::Unavailable)
    );
    assert_eq!(
        queued
            .await
            .unwrap_or_else(|error| unreachable!("queued request task must join: {error}")),
        Err(SupervisorError::Unavailable)
    );
    assert!(!metrics.is_running());
    assert_eq!(metrics.starts(), 1);
    assert_eq!(metrics.shutdown_acks(), 0);
    assert_eq!(metrics.kills(), 1);
    assert_eq!(metrics.reaps(), 1);
    assert_eq!(metrics.queued(), 0);
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Unavailable)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_linearizes_with_concurrent_submissions_without_queue_leak() {
    const SUBMITTERS: usize = 8;
    let supervisor = FileTypeSupervisor::new(
        spec("hang", []),
        config(Duration::from_secs(2), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    let active_supervisor = supervisor.clone();
    let active = tokio::spawn(async move {
        active_supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await
    });
    wait_for(&metrics, SupervisorMetrics::is_running).await;

    let barrier = Arc::new(tokio::sync::Barrier::new(SUBMITTERS + 1));
    let submissions = (0..SUBMITTERS)
        .map(|_| {
            let supervisor = supervisor.clone();
            let barrier = Arc::clone(&barrier);
            tokio::spawn(async move {
                barrier.wait().await;
                supervisor
                    .detect(request(), &SupervisorCancellation::default())
                    .await
            })
        })
        .collect::<Vec<_>>();
    let shutdown_supervisor = supervisor.clone();
    let shutdown_barrier = Arc::clone(&barrier);
    let shutdown = tokio::spawn(async move {
        shutdown_barrier.wait().await;
        tokio::task::spawn_blocking(move || shutdown_supervisor.shutdown())
            .await
            .unwrap_or_else(|error| unreachable!("shutdown task must join: {error}"))
    });

    shutdown
        .await
        .unwrap_or_else(|error| unreachable!("shutdown future must join: {error}"))
        .unwrap_or_else(|error| unreachable!("shutdown must complete: {error}"));
    assert_eq!(
        active
            .await
            .unwrap_or_else(|error| unreachable!("active request task must join: {error}")),
        Err(SupervisorError::Unavailable)
    );
    for submission in submissions {
        let result = submission
            .await
            .unwrap_or_else(|error| unreachable!("submission task must join: {error}"));
        assert!(matches!(
            result,
            Err(SupervisorError::Busy | SupervisorError::Unavailable)
        ));
    }
    assert!(!metrics.is_running());
    assert_eq!(metrics.starts(), 1);
    assert_eq!(metrics.reaps(), 1);
    assert_eq!(metrics.queued(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn pure_detector_adapter_validates_descriptor_and_maps_candidate() {
    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let detector = SidecarFileTypeDetector::new(supervisor, fixture_descriptor());
    let runner = FileTypeDetectionRunner::new(
        FileTypeDetectionRunnerConfig::new(Duration::from_secs(1), 1, 0)
            .unwrap_or_else(|error| unreachable!("runner config must be valid: {error}")),
    );
    let outcome = runner
        .detect(&detector, &core_request(), &DetectionCancellation::default())
        .await;
    assert!(matches!(
        outcome,
        FileTypeDetectionOutcome::Detected(detected)
            if detected.label == "png" && detected.extension_assessment == atlas_file_type_core::ExtensionAssessment::Match
    ));

    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let wrong_descriptor = DetectorDescriptor::new("fixture", "1", "other-model", "mode")
        .unwrap_or_else(|error| unreachable!("fixture descriptor must be valid: {error}"));
    let detector = SidecarFileTypeDetector::new(supervisor, wrong_descriptor);
    let outcome = runner
        .detect(&detector, &core_request(), &DetectionCancellation::default())
        .await;
    assert!(matches!(
        outcome,
        FileTypeDetectionOutcome::NotDetected(atlas_file_type_core::DetectionFailure::InvalidOutput)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn pure_detector_validates_protocol_identity_but_advertises_cache_identity() {
    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let protocol_descriptor = fixture_descriptor();
    let cache_descriptor = DetectorDescriptor::new(
        "magika",
        "0.0.1+binary.sha256.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "standard_v3_3+sha256.fe2d2eb49c5f88a9e0a6c048e15d6ffdf86235519c2afc535044de433169ec8c",
        "high-confidence",
    )
    .unwrap_or_else(|error| unreachable!("cache descriptor must be valid: {error}"));
    let detector =
        SidecarFileTypeDetector::with_descriptors(supervisor, protocol_descriptor, cache_descriptor.clone());
    assert_eq!(FileTypeDetector::descriptor(&detector), cache_descriptor);
    let runner = FileTypeDetectionRunner::new(
        FileTypeDetectionRunnerConfig::new(Duration::from_secs(1), 1, 0)
            .unwrap_or_else(|error| unreachable!("runner config must be valid: {error}")),
    );
    let outcome = runner
        .detect(&detector, &core_request(), &DetectionCancellation::default())
        .await;
    assert!(matches!(outcome, FileTypeDetectionOutcome::Detected(_)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires an explicitly provisioned local Magika/ONNX Runtime stage"]
async fn explicitly_staged_native_sidecar_detects_through_the_pure_adapter() {
    let stage = std::env::var_os("INFINITE_VIEWER_FILE_TYPE_SIDECAR_DIR").map_or_else(
        || unreachable!("set INFINITE_VIEWER_FILE_TYPE_SIDECAR_DIR explicitly"),
        std::path::PathBuf::from,
    );
    #[cfg(target_os = "macos")]
    let (binary_name, runtime_names) = ("atlas-file-type-worker", vec!["libonnxruntime.dylib"]);
    #[cfg(target_os = "windows")]
    let (binary_name, runtime_names) = (
        "atlas-file-type-worker.exe",
        vec!["onnxruntime.dll", "onnxruntime_providers_shared.dll"],
    );
    #[cfg(target_os = "linux")]
    let (binary_name, runtime_names) = ("atlas-file-type-worker", vec!["libonnxruntime.so"]);
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let (binary_name, runtime_names) = ("atlas-file-type-worker", Vec::<&str>::new());
    let runtimes = runtime_names.into_iter().map(|name| artifact(&stage.join(name)));
    let spec = SidecarSpec::new(artifact(&stage.join(binary_name)), runtimes, [] as [OsString; 0])
        .unwrap_or_else(|error| unreachable!("native sidecar spec must be valid: {error}"));
    let supervisor = FileTypeSupervisor::new(spec, config(Duration::from_secs(5), Duration::from_secs(1), 0));
    let descriptor = DetectorDescriptor::new("magika", "0.0.1", "standard_v3_3", "high-confidence")
        .unwrap_or_else(|error| unreachable!("native descriptor must be valid: {error}"));
    let detector = SidecarFileTypeDetector::new(supervisor, descriptor);
    let runner = FileTypeDetectionRunner::new(
        FileTypeDetectionRunnerConfig::new(Duration::from_secs(5), 1, 0)
            .unwrap_or_else(|error| unreachable!("native runner config must be valid: {error}")),
    );
    let directory = TempDir::new().unwrap_or_else(|error| unreachable!("native fixture directory: {error}"));
    let source = directory.path().join("sample.json");
    std::fs::write(&source, br#"{"gallery":"infinite-viewer","count":10}"#)
        .unwrap_or_else(|error| unreachable!("native fixture must write: {error}"));
    let outcome = runner
        .detect(
            &detector,
            &native_core_request(&source),
            &DetectionCancellation::default(),
        )
        .await;
    assert!(matches!(
        outcome,
        FileTypeDetectionOutcome::Detected(detected)
            if detected.label == "json" && detected.extension_assessment == atlas_file_type_core::ExtensionAssessment::Match
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_and_malformed_responses_fail_closed_and_reap() {
    for mode in ["oversized", "malformed"] {
        let supervisor = FileTypeSupervisor::new(
            spec(mode, []),
            config(Duration::from_secs(1), Duration::from_secs(1), 0),
        );
        let metrics = supervisor.metrics();
        assert_eq!(
            supervisor
                .detect(request(), &SupervisorCancellation::default())
                .await,
            Err(SupervisorError::Protocol)
        );
        assert_eq!(metrics.starts(), 1);
        assert_eq!(metrics.reaps(), 1);
        assert!(!metrics.is_running());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unsolicited_response_burst_cannot_deadlock_process_reaping() {
    let supervisor = FileTypeSupervisor::new(
        spec("burst", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    let first = supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("first correlated response must succeed: {error}"));
    assert!(matches!(first, WorkerResponse::Detected { .. }));
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Protocol)
    );
    wait_for(&metrics, |value| value.reaps() == 1).await;
    assert!(!metrics.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn cold_start_timeout_is_bounded_and_reaps_any_started_child() {
    let supervisor = FileTypeSupervisor::new(
        spec("hang", []),
        config(Duration::from_millis(60), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    let started = tokio::time::Instant::now();
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::TimedOut)
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(250),
        "cold timeout took {elapsed:?}"
    );
    // Integrity verification can consume the deadline before launch. Any child that did start
    // must still be reaped; shutdown_interrupts_active_hang covers forced kill after launch.
    assert_eq!(metrics.reaps(), metrics.starts());
    assert!(!metrics.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn blocked_command_pipe_is_timed_out_reaped_and_restarted() {
    let directory =
        TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
    let marker = directory.path().join("no-read-once.marker");
    let supervisor = FileTypeSupervisor::new(
        spec("no-read-once", [marker.into_os_string()]),
        config(Duration::from_millis(500), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    let started = tokio::time::Instant::now();
    assert_eq!(
        supervisor
            .detect(large_request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::TimedOut)
    );
    assert!(started.elapsed() < Duration::from_millis(800));
    assert_eq!(metrics.kills(), 1);
    assert_eq!(metrics.reaps(), 1);
    let response = supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("restarted reader must succeed: {error}"));
    assert!(matches!(response, WorkerResponse::Detected { .. }));
    assert_eq!(metrics.starts(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn timed_out_generation_is_discarded_and_next_call_restarts_lazily() {
    let directory =
        TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
    let marker = directory.path().join("late-once.marker");
    let supervisor = FileTypeSupervisor::new(
        spec("late-once", [marker.into_os_string()]),
        config(Duration::from_millis(500), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::TimedOut)
    );
    let generation = metrics.generation();
    let response = supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("restarted fixture must succeed: {error}"));
    assert!(matches!(response, WorkerResponse::Detected { .. }));
    assert_eq!(metrics.starts(), 2);
    assert_eq!(metrics.reaps(), 1);
    assert!(metrics.generation() > generation);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropped_invocation_cancels_kills_and_does_not_leak_queue_capacity() {
    let supervisor = FileTypeSupervisor::new(
        spec("hang", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    let task_supervisor = supervisor.clone();
    let task = tokio::spawn(async move {
        task_supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await
    });
    wait_for(&metrics, SupervisorMetrics::is_running).await;
    task.abort();
    let _ = task.await;
    wait_for(&metrics, |value| value.reaps() == 1).await;
    assert!(!metrics.is_running());
    assert_eq!(metrics.kills(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_timeout_and_last_supervisor_drop_stop_and_reap_children() {
    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_millis(50), 0),
    );
    let metrics = supervisor.metrics();
    supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("fixture must succeed: {error}"));
    wait_for(&metrics, |value| value.reaps() == 1).await;
    assert!(!metrics.is_running());
    assert_eq!(metrics.shutdown_acks(), 1);

    let supervisor = FileTypeSupervisor::new(
        spec("success", []),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    let metrics = supervisor.metrics();
    supervisor
        .detect(request(), &SupervisorCancellation::default())
        .await
        .unwrap_or_else(|error| unreachable!("fixture must succeed: {error}"));
    drop(supervisor);
    assert!(!metrics.is_running());
    assert_eq!(metrics.shutdown_acks(), 1);
    assert_eq!(metrics.reaps(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_execution_and_one_waiter_bound_the_queue() {
    let supervisor = FileTypeSupervisor::new(
        spec("hang", []),
        config(Duration::from_secs(2), Duration::from_secs(1), 0),
    );
    let first_cancel = SupervisorCancellation::default();
    let first_supervisor = supervisor.clone();
    let first_token = first_cancel.clone();
    let first = tokio::spawn(async move { first_supervisor.detect(request(), &first_token).await });
    wait_for(&supervisor.metrics(), SupervisorMetrics::is_running).await;

    let second_cancel = SupervisorCancellation::default();
    let second_supervisor = supervisor.clone();
    let second_token = second_cancel.clone();
    let second = tokio::spawn(async move { second_supervisor.detect(request(), &second_token).await });
    wait_for(&supervisor.metrics(), |value| value.queued() == 1).await;
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Busy)
    );
    assert!(first_cancel.cancel());
    assert_eq!(
        first
            .await
            .unwrap_or_else(|error| unreachable!("first task must join: {error}")),
        Err(SupervisorError::Cancelled)
    );
    wait_for(&supervisor.metrics(), |value| value.starts() == 2).await;
    assert!(second_cancel.cancel());
    assert_eq!(
        second
            .await
            .unwrap_or_else(|error| unreachable!("second task must join: {error}")),
        Err(SupervisorError::Cancelled)
    );
    assert_eq!(supervisor.metrics().starts(), supervisor.metrics().reaps());
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_or_altered_sidecar_is_rejected_before_spawn() {
    let directory =
        TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
    let missing = directory.path().join("missing-sidecar");
    let missing_artifact = ExpectedArtifact::new(&missing, [7; 32])
        .unwrap_or_else(|error| unreachable!("absolute artifact must be valid: {error}"));
    let supervisor = FileTypeSupervisor::new(
        SidecarSpec::test_fixture(missing_artifact, ["success"])
            .unwrap_or_else(|error| unreachable!("fixture spec must be valid: {error}")),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Integrity)
    );
    assert_eq!(supervisor.metrics().starts(), 0);

    let executable_path = Path::new(executable());
    let altered = ExpectedArtifact::new(executable_path, [9; 32])
        .unwrap_or_else(|error| unreachable!("fixture artifact must be valid: {error}"));
    let supervisor = FileTypeSupervisor::new(
        SidecarSpec::test_fixture(altered, ["success"])
            .unwrap_or_else(|error| unreachable!("fixture spec must be valid: {error}")),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Integrity)
    );
    assert_eq!(supervisor.metrics().starts(), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn symlinked_sidecar_is_rejected_before_spawn() {
    use std::os::unix::fs::symlink;

    let directory =
        TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
    let link = directory.path().join("sidecar-link");
    symlink(executable(), &link).unwrap_or_else(|error| unreachable!("sidecar symlink must create: {error}"));
    let linked = ExpectedArtifact::new(
        &link,
        Sha256::digest(
            std::fs::read(executable())
                .unwrap_or_else(|error| unreachable!("fixture sidecar must read: {error}")),
        )
        .into(),
    )
    .unwrap_or_else(|error| unreachable!("linked artifact spec must build: {error}"));
    let supervisor = FileTypeSupervisor::new(
        SidecarSpec::test_fixture(linked, [] as [OsString; 0])
            .unwrap_or_else(|error| unreachable!("linked sidecar spec must build: {error}")),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Integrity)
    );
    assert_eq!(supervisor.metrics().starts(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_or_altered_adjacent_runtime_is_rejected_before_spawn() {
    let directory =
        TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
    let copied_sidecar = directory.path().join("fixture-sidecar");
    std::fs::copy(executable(), &copied_sidecar)
        .unwrap_or_else(|error| unreachable!("fixture sidecar must copy: {error}"));
    let runtime = directory.path().join(if cfg!(target_os = "windows") {
        "onnxruntime.dll"
    } else if cfg!(target_os = "linux") {
        "libonnxruntime.so"
    } else {
        "libonnxruntime.dylib"
    });
    let missing_runtime = ExpectedArtifact::new(&runtime, [3; 32])
        .unwrap_or_else(|error| unreachable!("runtime artifact must be valid: {error}"));
    #[cfg(target_os = "windows")]
    let runtimes = {
        let provider = directory.path().join("onnxruntime_providers_shared.dll");
        let provider = ExpectedArtifact::new(provider, [4; 32])
            .unwrap_or_else(|error| unreachable!("provider artifact must be valid: {error}"));
        vec![missing_runtime, provider]
    };
    #[cfg(not(target_os = "windows"))]
    let runtimes = vec![missing_runtime];
    let supervisor = FileTypeSupervisor::new(
        SidecarSpec::new(artifact(&copied_sidecar), runtimes, ["success"])
            .unwrap_or_else(|error| unreachable!("production spec must be valid: {error}")),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Integrity)
    );
    assert_eq!(supervisor.metrics().starts(), 0);

    std::fs::write(&runtime, b"expected runtime")
        .unwrap_or_else(|error| unreachable!("runtime fixture must write: {error}"));
    let expected_runtime = artifact(&runtime);
    std::fs::write(&runtime, b"altered runtime")
        .unwrap_or_else(|error| unreachable!("runtime fixture must alter: {error}"));
    #[cfg(target_os = "windows")]
    let runtimes = {
        let provider = directory.path().join("onnxruntime_providers_shared.dll");
        std::fs::write(&provider, b"provider")
            .unwrap_or_else(|error| unreachable!("provider fixture must write: {error}"));
        vec![expected_runtime, artifact(&provider)]
    };
    #[cfg(not(target_os = "windows"))]
    let runtimes = vec![expected_runtime];
    let supervisor = FileTypeSupervisor::new(
        SidecarSpec::new(artifact(&copied_sidecar), runtimes, ["success"])
            .unwrap_or_else(|error| unreachable!("production spec must be valid: {error}")),
        config(Duration::from_secs(1), Duration::from_secs(1), 0),
    );
    assert_eq!(
        supervisor
            .detect(request(), &SupervisorCancellation::default())
            .await,
        Err(SupervisorError::Integrity)
    );
    assert_eq!(supervisor.metrics().starts(), 0);
}

#[test]
fn production_spec_requires_the_platform_runtime_count() {
    let directory =
        TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
    let copied_sidecar = directory.path().join("fixture-sidecar");
    std::fs::copy(executable(), &copied_sidecar)
        .unwrap_or_else(|error| unreachable!("fixture sidecar must copy: {error}"));
    let runtime_a = directory.path().join("runtime-a");
    let runtime_b = directory.path().join("runtime-b");
    std::fs::write(&runtime_a, b"runtime-a")
        .unwrap_or_else(|error| unreachable!("runtime fixture must write: {error}"));
    std::fs::write(&runtime_b, b"runtime-b")
        .unwrap_or_else(|error| unreachable!("runtime fixture must write: {error}"));
    let sidecar = artifact(&copied_sidecar);
    let empty = SidecarSpec::new(sidecar.clone(), [] as [ExpectedArtifact; 0], [] as [OsString; 0]);
    let one = SidecarSpec::new(sidecar.clone(), [artifact(&runtime_a)], [] as [OsString; 0]);
    let two = SidecarSpec::new(
        sidecar,
        [artifact(&runtime_a), artifact(&runtime_b)],
        [] as [OsString; 0],
    );
    assert!(empty.is_err());
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        assert!(one.is_ok());
        assert!(two.is_err());
    }
    #[cfg(target_os = "windows")]
    {
        assert!(one.is_err());
        assert!(two.is_ok());
    }
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn altered_bundle_worker_or_runtime_is_rejected_before_spawn() {
    for alter_worker in [false, true] {
        let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let contents = directory.path().join("Viewer.app/Contents");
        let executables = contents.join("MacOS");
        let frameworks = contents.join("Frameworks");
        std::fs::create_dir_all(&executables).unwrap_or_else(|error| unreachable!("fixture: {error}"));
        std::fs::create_dir_all(&frameworks).unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let worker = executables.join("atlas-file-type-worker");
        let runtime = frameworks.join("libonnxruntime.dylib");
        std::fs::copy(executable(), &worker).unwrap_or_else(|error| unreachable!("fixture: {error}"));
        std::fs::write(&runtime, b"expected runtime")
            .unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let spec = SidecarSpec::new(artifact(&worker), [artifact(&runtime)], ["success"])
            .unwrap_or_else(|error| unreachable!("bundle spec: {error}"));
        std::fs::write(if alter_worker { &worker } else { &runtime }, b"altered")
            .unwrap_or_else(|error| unreachable!("fixture mutation: {error}"));
        let supervisor =
            FileTypeSupervisor::new(spec, config(Duration::from_secs(1), Duration::from_secs(1), 0));
        assert_eq!(
            supervisor
                .detect(request(), &SupervisorCancellation::default())
                .await,
            Err(SupervisorError::Integrity)
        );
        assert_eq!(supervisor.metrics().starts(), 0);
    }
}
