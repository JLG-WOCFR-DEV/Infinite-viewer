use std::cell::Cell;
use std::io;

use atlas_file_type_protocol::{NativePathWire, SourceFingerprintWire};
use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};
use tempfile::TempDir;
use uuid::Uuid;

use super::*;

#[cfg(target_os = "macos")]
#[test]
fn macos_bundle_runtime_belongs_to_the_same_contents_directory() {
    let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture: {error}"));
    let contents = directory.path().join("Viewer.app/Contents");
    let executable = ExpectedArtifact::new(contents.join("MacOS/atlas-file-type-worker"), [1; 32])
        .unwrap_or_else(|error| unreachable!("fixture: {error}"));
    let runtime = ExpectedArtifact::new(contents.join("Frameworks/libonnxruntime.dylib"), [2; 32])
        .unwrap_or_else(|error| unreachable!("fixture: {error}"));
    assert!(SidecarSpec::new(executable, [runtime], [] as [OsString; 0]).is_ok());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_bundle_rejects_adjacent_cross_bundle_and_traversal_runtimes() {
    let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture: {error}"));
    let executable = ExpectedArtifact::new(
        directory
            .path()
            .join("Viewer.app/Contents/MacOS/atlas-file-type-worker"),
        [1; 32],
    )
    .unwrap_or_else(|error| unreachable!("fixture: {error}"));
    for relative in [
        "Viewer.app/Contents/MacOS/libonnxruntime.dylib",
        "Other.app/Contents/Frameworks/libonnxruntime.dylib",
        "Viewer.app/Contents/Frameworks/../Frameworks/libonnxruntime.dylib",
    ] {
        let runtime = ExpectedArtifact::new(directory.path().join(relative), [2; 32])
            .unwrap_or_else(|error| unreachable!("fixture: {error}"));
        assert!(SidecarSpec::new(executable.clone(), [runtime], [] as [OsString; 0]).is_err());
    }
}

#[test]
fn shutdown_ack_already_queued_is_observed_when_the_actor_resumes_at_deadline() {
    let (completed, receipt) = mpsc::sync_channel(1);
    completed
        .send(Ok(()))
        .unwrap_or_else(|error| unreachable!("fixture write: {error}"));
    let (output, responses) = mpsc::sync_channel(1);
    let ack = atlas_file_type_protocol::encode_response(&WorkerResponse::ShutdownAck)
        .unwrap_or_else(|error| unreachable!("fixture ack: {error}"));
    output
        .send(Ok(ack))
        .unwrap_or_else(|error| unreachable!("fixture output: {error}"));
    assert!(receive_shutdown_ack(&receipt, &responses, Instant::now()));
}

#[test]
fn shutdown_deadline_does_not_wait_for_missing_ack() {
    let (completed, receipt) = mpsc::sync_channel(1);
    completed
        .send(Ok(()))
        .unwrap_or_else(|error| unreachable!("fixture write: {error}"));
    let (_output, responses) = mpsc::sync_channel(1);
    assert!(!receive_shutdown_ack(&receipt, &responses, Instant::now()));
}

fn invocation(deadline: Instant) -> Invocation {
    #[cfg(unix)]
    let (path, identity) = (
        Path::new("/supervisor-fixture"),
        NativeFileIdParts::Unix { device: 1, inode: 2 },
    );
    #[cfg(windows)]
    let (path, identity) = (
        Path::new(r"C:\supervisor-fixture"),
        NativeFileIdParts::Windows {
            volume_serial: 1,
            file_id: [2; 16],
        },
    );
    let file_id = NativeFileIdKey::from_parts(identity)
        .unwrap_or_else(|error| unreachable!("fixture identity: {error}"));
    let request = DetectRequest::new(
        Uuid::new_v4(),
        Uuid::new_v4(),
        NativePathWire::from_absolute_path(path)
            .unwrap_or_else(|error| unreachable!("fixture path: {error}")),
        SourceFingerprintWire::new(file_id, 1, 2, 3)
            .unwrap_or_else(|error| unreachable!("fixture fingerprint: {error}")),
    )
    .unwrap_or_else(|error| unreachable!("fixture request: {error}"));
    Invocation {
        request,
        deadline,
        cancellation: watch::channel(false).1,
        abandoned: watch::channel(false).1,
        response: oneshot::channel().0,
    }
}

#[test]
fn expired_invocation_is_rejected_before_artifact_io_or_spawn() {
    let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture directory: {error}"));
    let mut actor = Actor {
        spec: SidecarSpec {
            executable: ExpectedArtifact::new(directory.path().join("missing-sidecar"), [1; 32])
                .unwrap_or_else(|error| unreachable!("fixture artifact: {error}")),
            runtimes: Vec::new(),
            arguments: Vec::new(),
        },
        config: SupervisorConfig::new(
            Duration::from_secs(1),
            Duration::from_millis(30),
            Duration::from_secs(1),
            0,
        )
        .unwrap_or_else(|error| unreachable!("fixture config: {error}")),
        metrics: SupervisorMetrics {
            inner: Arc::new(Metrics::default()),
        },
        process: None,
        idle_deadline: None,
    };
    assert_eq!(
        actor.execute(&invocation(Instant::now()), &AtomicBool::new(false)),
        Err(SupervisorError::TimedOut),
    );
    assert_eq!(actor.metrics.starts(), 0);
}

struct InterruptingReader<'a> {
    interrupted: &'a Cell<bool>,
    reads: usize,
}

impl Read for InterruptingReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        if self.reads == 1 {
            buffer.fill(1);
            self.interrupted.set(true);
            Ok(buffer.len())
        } else {
            Ok(0)
        }
    }
}

#[test]
fn artifact_hashing_observes_interruption_between_chunks() {
    for error in [
        SupervisorError::TimedOut,
        SupervisorError::Cancelled,
        SupervisorError::Unavailable,
    ] {
        let interrupted = Cell::new(false);
        let mut reader = InterruptingReader {
            interrupted: &interrupted,
            reads: 0,
        };
        let result = hash_artifact(
            &mut reader,
            || {
                if interrupted.get() { Err(error) } else { Ok(()) }
            },
        );
        assert_eq!(result, Err(error));
        assert_eq!(reader.reads, 1, "interrupted hashing must not read another chunk");
    }
}
