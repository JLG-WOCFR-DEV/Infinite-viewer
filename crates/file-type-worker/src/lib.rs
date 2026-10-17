//! Native, source-fenced runtime for the dedicated file-type worker.

#![deny(missing_docs)]

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_file_type_protocol::{
    DetectRequest, DetectionPayload, ProtocolError, SourceFingerprintWire, WorkerCommand, WorkerFailureCode,
    WorkerResponse, decode_command, encode_response, read_frame, write_frame,
};
use atlas_native_file_id::{NativeFileIdProbe, probe_file};
use thiserror::Error;

/// Synchronous classifier hosted by the single-session sidecar.
pub trait ContentClassifier {
    /// Classifies content through the already-open, source-fenced regular-file handle.
    ///
    /// # Errors
    ///
    /// Returns only a normalized, path-free worker failure.
    fn classify(&mut self, source: &mut File) -> Result<DetectionPayload, WorkerFailureCode>;
}

/// Single-session worker engine. It opens and validates each source exactly once.
pub struct WorkerEngine<C> {
    classifier: C,
}

impl<C: ContentClassifier> WorkerEngine<C> {
    /// Creates a worker around one persistent classifier/session.
    #[must_use]
    pub const fn new(classifier: C) -> Self {
        Self { classifier }
    }

    /// Handles one validated command.
    #[must_use]
    pub fn handle(&mut self, command: WorkerCommand) -> WorkerResponse {
        match command {
            WorkerCommand::Detect(request) => self.detect(&request),
            WorkerCommand::Shutdown => WorkerResponse::ShutdownAck,
        }
    }

    fn detect(&mut self, request: &DetectRequest) -> WorkerResponse {
        let request_id = request.request_id();
        let result = detect_source(&mut self.classifier, request);
        match result {
            Ok(payload) => WorkerResponse::Detected { request_id, payload },
            Err(code) => WorkerResponse::Failed { request_id, code },
        }
    }
}

/// Runs the strict length-prefixed protocol until EOF or an orderly shutdown.
///
/// # Errors
///
/// Returns a redacted protocol error for malformed/oversized input or private pipe failure.
pub fn serve<C: ContentClassifier>(
    engine: &mut WorkerEngine<C>,
    reader: &mut impl Read,
    writer: &mut impl Write,
) -> Result<(), ProtocolError> {
    while let Some(frame) = read_frame(reader)? {
        let command = decode_command(&frame)?;
        let shutdown = matches!(command, WorkerCommand::Shutdown);
        let response = engine.handle(command);
        let encoded = encode_response(&response)?;
        write_frame(writer, &encoded)?;
        if shutdown {
            return Ok(());
        }
    }
    Ok(())
}

fn detect_source(
    classifier: &mut impl ContentClassifier,
    request: &DetectRequest,
) -> Result<DetectionPayload, WorkerFailureCode> {
    let path = request
        .native_path()
        .to_path_buf()
        .map_err(|_| WorkerFailureCode::Unsupported)?;
    let mut file = open_regular_no_follow(&path).map_err(|_| WorkerFailureCode::SourceChanged)?;
    let before = observe(&file)?;
    if before != *request.fingerprint() {
        return Err(WorkerFailureCode::SourceChanged);
    }
    let payload = classifier.classify(&mut file)?;
    let after = observe(&file)?;
    if after != before {
        return Err(WorkerFailureCode::SourceChanged);
    }
    Ok(payload)
}

fn observe(file: &File) -> Result<SourceFingerprintWire, WorkerFailureCode> {
    let metadata = file.metadata().map_err(|_| WorkerFailureCode::SourceChanged)?;
    if !metadata.file_type().is_file() || is_reparse_point(&metadata) {
        return Err(WorkerFailureCode::Unsupported);
    }
    let file_id = match probe_file(file).map_err(|_| WorkerFailureCode::SourceChanged)? {
        NativeFileIdProbe::Supported(file_id) => file_id,
        NativeFileIdProbe::Unsupported(_) => return Err(WorkerFailureCode::Unsupported),
    };
    let (seconds, nanoseconds) = native_timestamp(
        metadata
            .modified()
            .map_err(|_| WorkerFailureCode::SourceChanged)?,
    )
    .ok_or(WorkerFailureCode::SourceChanged)?;
    SourceFingerprintWire::new(file_id, metadata.len(), seconds, nanoseconds)
        .map_err(|_| WorkerFailureCode::Internal)
}

fn native_timestamp(time: SystemTime) -> Option<(i64, u32)> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => Some((i64::try_from(duration.as_secs()).ok()?, duration.subsec_nanos())),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs()).ok()?;
            let nanoseconds = duration.subsec_nanos();
            if nanoseconds == 0 {
                Some((seconds.checked_neg()?, 0))
            } else {
                Some((
                    seconds.checked_neg()?.checked_sub(1)?,
                    1_000_000_000 - nanoseconds,
                ))
            }
        }
    }
}

#[cfg(unix)]
fn open_regular_no_follow(path: &Path) -> Result<File, std::io::Error> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW)
        .open(path)
}

#[cfg(windows)]
fn open_regular_no_follow(path: &Path) -> Result<File, std::io::Error> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
fn open_regular_no_follow(path: &Path) -> Result<File, std::io::Error> {
    OpenOptions::new().read(true).open(path)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
const fn is_reparse_point(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// Startup or native backend initialization failure, always safe to log.
#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum WorkerStartupError {
    /// Application-derived ONNX Runtime location is unavailable.
    #[error("file type native runtime is unavailable")]
    RuntimeUnavailable,
    /// Magika session initialization failed.
    #[error("file type detector initialization failed")]
    DetectorUnavailable,
}

/// Platform file name of the ONNX Runtime library.
#[must_use]
pub const fn runtime_file_name() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "libonnxruntime.dylib"
    }
    #[cfg(target_os = "windows")]
    {
        "onnxruntime.dll"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        "libonnxruntime.so"
    }
}

/// Resolves and checks the application-derived runtime before native loading.
///
/// A macOS app uses `Contents/Frameworks`, without fallback to `Contents/MacOS`. Standalone
/// stages retain the adjacent layout. The supervisor separately verifies the expected digest.
///
/// `ort::init_from` can hang on Linux when the library path does not exist. The sidecar therefore
/// fails closed on metadata before asking the native loader to open the file.
///
/// # Errors
///
/// Returns [`WorkerStartupError::RuntimeUnavailable`] for an invalid layout, a missing or
/// non-regular library, a symbolic link at the runtime directory or file, or an inspection error.
pub fn require_runtime(directory: &Path) -> Result<PathBuf, WorkerStartupError> {
    let runtime_directory = atlas_file_type_runtime_layout::runtime_directory(directory)
        .ok_or(WorkerStartupError::RuntimeUnavailable)?;
    let directory_metadata =
        std::fs::symlink_metadata(&runtime_directory).map_err(|_| WorkerStartupError::RuntimeUnavailable)?;
    if !directory_metadata.is_dir() || directory_metadata.file_type().is_symlink() {
        return Err(WorkerStartupError::RuntimeUnavailable);
    }
    let path = runtime_directory.join(runtime_file_name());
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| WorkerStartupError::RuntimeUnavailable)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(WorkerStartupError::RuntimeUnavailable);
    }
    Ok(path)
}

/// Official Magika 1.1 adapter hosted only in the dedicated sidecar.
#[cfg(feature = "magika-runtime")]
pub struct MagikaClassifier {
    session: magika::Session,
}

#[cfg(feature = "magika-runtime")]
impl MagikaClassifier {
    /// Creates one bounded persistent Magika session.
    ///
    /// # Errors
    ///
    /// Returns a redacted error when the embedded model or native runtime cannot initialize.
    pub fn new() -> Result<Self, WorkerStartupError> {
        let session = magika::Session::builder()
            .with_inter_threads(1)
            .with_intra_threads(1)
            .with_parallel_execution(false)
            .build()
            .map_err(|_| WorkerStartupError::DetectorUnavailable)?;
        Ok(Self { session })
    }
}

#[cfg(feature = "magika-runtime")]
impl ContentClassifier for MagikaClassifier {
    fn classify(&mut self, source: &mut File) -> Result<DetectionPayload, WorkerFailureCode> {
        use atlas_file_type_protocol::{DetectionDecisionWire, DetectorDescriptorWire};
        use magika::{FileType, OverwriteReason};

        let result = self
            .session
            .identify_content_sync(source)
            .map_err(|_| WorkerFailureCode::Internal)?;
        let decision = match &result {
            FileType::Inferred(inferred)
                if matches!(inferred.content_type, Some((_, OverwriteReason::LowConfidence))) =>
            {
                DetectionDecisionWire::GenericFallback
            }
            FileType::Inferred(_) | FileType::Ruled(_) => DetectionDecisionWire::Trusted,
            FileType::Directory | FileType::Symlink => return Err(WorkerFailureCode::Unsupported),
        };
        let score = result.score();
        if !score.is_finite() || !(0.0..=1.0).contains(&score) {
            return Err(WorkerFailureCode::InvalidOutput);
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "finite score is range-checked to 0..=1 before conversion to millionths"
        )]
        let score_parts = (score * 1_000_000.0).round() as u32;
        let info = result.info();
        let descriptor = DetectorDescriptorWire::new(
            "magika",
            env!("CARGO_PKG_VERSION"),
            magika::MODEL_NAME,
            "high-confidence",
        )
        .map_err(|_| WorkerFailureCode::InvalidOutput)?;
        DetectionPayload::new(
            info.label,
            info.mime_type,
            info.group,
            score_parts,
            decision,
            info.extensions.iter().copied(),
            descriptor,
        )
        .map_err(|_| WorkerFailureCode::InvalidOutput)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Cursor, Seek, SeekFrom};

    use atlas_file_type_protocol::{
        DetectionDecisionWire, DetectorDescriptorWire, NativePathWire, WorkerResponse, decode_response,
        encode_command,
    };
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn adjacent_runtime_name_is_platform_specific() {
        let name = runtime_file_name();
        #[cfg(target_os = "linux")]
        assert_eq!(name, "libonnxruntime.so");
        #[cfg(target_os = "macos")]
        assert_eq!(name, "libonnxruntime.dylib");
        #[cfg(target_os = "windows")]
        assert_eq!(name, "onnxruntime.dll");
        assert!(!name.is_empty());
    }

    #[test]
    fn missing_adjacent_runtime_fails_before_native_load() {
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        assert_eq!(
            require_runtime(directory.path()),
            Err(WorkerStartupError::RuntimeUnavailable)
        );
    }

    #[test]
    fn directory_adjacent_runtime_is_rejected() {
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        let path = directory.path().join(runtime_file_name());
        fs::create_dir(&path).unwrap_or_else(|error| unreachable!("fixture directory must create: {error}"));
        assert_eq!(
            require_runtime(directory.path()),
            Err(WorkerStartupError::RuntimeUnavailable)
        );
    }

    #[test]
    fn regular_adjacent_runtime_file_is_accepted() {
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        let path = directory.path().join(runtime_file_name());
        fs::write(&path, b"placeholder")
            .unwrap_or_else(|error| unreachable!("fixture runtime must write: {error}"));
        let resolved = require_runtime(directory.path())
            .unwrap_or_else(|error| unreachable!("regular runtime must be accepted: {error}"));
        assert_eq!(resolved, path);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_bundle_loads_runtime_from_frameworks() {
        let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let contents = directory.path().join("Viewer.app/Contents");
        let executables = contents.join("MacOS");
        let frameworks = contents.join("Frameworks");
        fs::create_dir_all(&executables).unwrap_or_else(|error| unreachable!("fixture: {error}"));
        fs::create_dir_all(&frameworks).unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let runtime = frameworks.join(runtime_file_name());
        fs::write(&runtime, b"placeholder").unwrap_or_else(|error| unreachable!("fixture: {error}"));
        assert_eq!(require_runtime(&executables), Ok(runtime));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_bundle_does_not_fall_back_to_an_adjacent_runtime() {
        let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let executables = directory.path().join("Viewer.app/Contents/MacOS");
        fs::create_dir_all(&executables).unwrap_or_else(|error| unreachable!("fixture: {error}"));
        fs::write(executables.join(runtime_file_name()), b"adjacent-bait")
            .unwrap_or_else(|error| unreachable!("fixture: {error}"));
        assert_eq!(
            require_runtime(&executables),
            Err(WorkerStartupError::RuntimeUnavailable)
        );
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_link_runtime_is_rejected_before_loading() {
        let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let target = directory.path().join("target");
        fs::write(&target, b"placeholder").unwrap_or_else(|error| unreachable!("fixture: {error}"));
        std::os::unix::fs::symlink(target, directory.path().join(runtime_file_name()))
            .unwrap_or_else(|error| unreachable!("fixture: {error}"));
        assert_eq!(
            require_runtime(directory.path()),
            Err(WorkerStartupError::RuntimeUnavailable)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn symbolic_link_frameworks_directory_is_rejected() {
        let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture: {error}"));
        let contents = directory.path().join("Viewer.app/Contents");
        let executables = contents.join("MacOS");
        fs::create_dir_all(&executables).unwrap_or_else(|error| unreachable!("fixture: {error}"));
        fs::write(executables.join(runtime_file_name()), b"adjacent-bait")
            .unwrap_or_else(|error| unreachable!("fixture: {error}"));
        std::os::unix::fs::symlink(&executables, contents.join("Frameworks"))
            .unwrap_or_else(|error| unreachable!("fixture: {error}"));
        assert_eq!(
            require_runtime(&executables),
            Err(WorkerStartupError::RuntimeUnavailable)
        );
    }

    struct FakeClassifier {
        mutate_path: Option<std::path::PathBuf>,
        calls: usize,
    }

    impl ContentClassifier for FakeClassifier {
        fn classify(&mut self, source: &mut File) -> Result<DetectionPayload, WorkerFailureCode> {
            self.calls += 1;
            if let Some(path) = &self.mutate_path {
                fs::write(path, b"x").map_err(|_| WorkerFailureCode::Internal)?;
                source
                    .seek(SeekFrom::Start(0))
                    .map_err(|_| WorkerFailureCode::Internal)?;
            }
            DetectionPayload::new(
                "png",
                "image/png",
                "image",
                990_000,
                DetectionDecisionWire::Trusted,
                ["png"],
                DetectorDescriptorWire::new("fake", "1", "model", "mode")
                    .map_err(|_| WorkerFailureCode::Internal)?,
            )
            .map_err(|_| WorkerFailureCode::Internal)
        }
    }

    fn fixture() -> (TempDir, std::path::PathBuf, SourceFingerprintWire) {
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        let path = directory.path().join("sample.bin");
        fs::write(&path, b"stable sample")
            .unwrap_or_else(|error| unreachable!("fixture must write: {error}"));
        let file =
            open_regular_no_follow(&path).unwrap_or_else(|error| unreachable!("fixture must open: {error}"));
        let fingerprint =
            observe(&file).unwrap_or_else(|error| unreachable!("fixture must fingerprint: {error:?}"));
        (directory, path, fingerprint)
    }

    fn request(path: &Path, fingerprint: SourceFingerprintWire) -> DetectRequest {
        DetectRequest::new(
            Uuid::new_v4(),
            Uuid::new_v4(),
            NativePathWire::from_absolute_path(path)
                .unwrap_or_else(|error| unreachable!("fixture path must encode: {error}")),
            fingerprint,
        )
        .unwrap_or_else(|error| unreachable!("fixture request must build: {error}"))
    }

    #[test]
    fn exact_regular_source_is_classified_once() {
        let (_directory, path, fingerprint) = fixture();
        let request = request(&path, fingerprint);
        let mut engine = WorkerEngine::new(FakeClassifier {
            mutate_path: None,
            calls: 0,
        });
        assert!(matches!(
            engine.handle(WorkerCommand::Detect(request)),
            WorkerResponse::Detected { .. }
        ));
        assert_eq!(engine.classifier.calls, 1);
    }

    #[test]
    fn stale_source_is_rejected_before_classifier() {
        let (_directory, path, fingerprint) = fixture();
        fs::write(&path, b"changed").unwrap_or_else(|error| unreachable!("fixture must mutate: {error}"));
        let request = request(&path, fingerprint);
        let request_id = request.request_id();
        let mut engine = WorkerEngine::new(FakeClassifier {
            mutate_path: None,
            calls: 0,
        });
        assert_eq!(
            engine.handle(WorkerCommand::Detect(request)),
            WorkerResponse::Failed {
                request_id,
                code: WorkerFailureCode::SourceChanged,
            }
        );
        assert_eq!(engine.classifier.calls, 0);
    }

    #[test]
    fn mutation_during_sampling_discards_result() {
        let (_directory, path, fingerprint) = fixture();
        let request = request(&path, fingerprint);
        let request_id = request.request_id();
        let mut engine = WorkerEngine::new(FakeClassifier {
            mutate_path: Some(path),
            calls: 0,
        });
        assert_eq!(
            engine.handle(WorkerCommand::Detect(request)),
            WorkerResponse::Failed {
                request_id,
                code: WorkerFailureCode::SourceChanged,
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn final_symlink_is_never_followed() {
        use std::os::unix::fs::symlink;

        let (_directory, path, fingerprint) = fixture();
        let link = path.with_extension("link");
        symlink(&path, &link).unwrap_or_else(|error| unreachable!("symlink must create: {error}"));
        let request = request(&link, fingerprint);
        let request_id = request.request_id();
        let mut engine = WorkerEngine::new(FakeClassifier {
            mutate_path: None,
            calls: 0,
        });
        assert_eq!(
            engine.handle(WorkerCommand::Detect(request)),
            WorkerResponse::Failed {
                request_id,
                code: WorkerFailureCode::SourceChanged,
            }
        );
        assert_eq!(engine.classifier.calls, 0);
    }

    #[test]
    fn serve_uses_bounded_binary_frames_and_acknowledges_shutdown() {
        let command = encode_command(&WorkerCommand::Shutdown)
            .unwrap_or_else(|error| unreachable!("shutdown must encode: {error}"));
        let mut input = Vec::new();
        write_frame(&mut input, &command).unwrap_or_else(|error| unreachable!("frame must write: {error}"));
        let mut output = Vec::new();
        let mut engine = WorkerEngine::new(FakeClassifier {
            mutate_path: None,
            calls: 0,
        });
        serve(&mut engine, &mut Cursor::new(input), &mut output)
            .unwrap_or_else(|error| unreachable!("worker must serve: {error}"));
        let frame = read_frame(&mut Cursor::new(output))
            .unwrap_or_else(|error| unreachable!("response frame must read: {error}"))
            .unwrap_or_else(|| unreachable!("response frame must exist"));
        assert_eq!(
            decode_response(&frame).unwrap_or_else(|error| unreachable!("response must decode: {error}")),
            WorkerResponse::ShutdownAck
        );
    }

    #[cfg(feature = "magika-runtime")]
    const MINIMAL_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xDE, 0x00,
        0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x00, 0x03,
        0x00, 0x01, 0x00, 0x05, 0xFE, 0x02, 0xEF, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
        0x60, 0x82,
    ];

    #[cfg(feature = "magika-runtime")]
    #[test]
    #[ignore = "requires INFINITE_VIEWER_ONNX_RUNTIME_LIB pointing at a provisioned ONNX Runtime"]
    fn classifies_png_through_the_pinned_onnx_runtime() {
        let runtime = PathBuf::from(
            std::env::var_os("INFINITE_VIEWER_ONNX_RUNTIME_LIB").unwrap_or_else(|| {
                unreachable!("set INFINITE_VIEWER_ONNX_RUNTIME_LIB to the provisioned runtime library")
            }),
        );
        let committed = ort::init_from(&runtime)
            .unwrap_or_else(|error| unreachable!("ONNX Runtime must initialize: {error}"))
            .commit();
        assert!(committed, "ONNX Runtime commit must succeed");
        let mut classifier = MagikaClassifier::new()
            .unwrap_or_else(|error| unreachable!("Magika session must initialize: {error}"));
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        let path = directory.path().join("tiny.png");
        fs::write(&path, MINIMAL_PNG).unwrap_or_else(|error| unreachable!("png fixture must write: {error}"));
        let mut file =
            File::open(&path).unwrap_or_else(|error| unreachable!("png fixture must open: {error}"));
        let payload = classifier
            .classify(&mut file)
            .unwrap_or_else(|error| unreachable!("png must classify: {error:?}"));
        assert_eq!(payload.mime_type(), "image/png");
        assert_eq!(payload.group(), "image");
        assert!(payload.score_parts() > 0);
    }
}
