use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};

use atlas_delivery_core::{
    ConflictPolicy, DeliveryProvider, ProviderCapabilities, RemoteObject, UploadRequest,
};
use atlas_delivery_runtime::{
    DeliveryProgress, ExecutionControl, FailureDisposition, ProgressStage, ProviderExecutionError,
    ProviderExecutor,
};
use thiserror::Error;
use uuid::Uuid;

const COPY_BUFFER_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone)]
pub struct LocalFolderProvider {
    root: PathBuf,
}

impl LocalFolderProvider {
    /// Opens a local-folder provider rooted at `root`.
    ///
    /// # Errors
    ///
    /// Returns [`LocalFolderError::Io`] when the root cannot be created or
    /// canonicalized.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, LocalFolderError> {
        let root = root.into();
        fs::create_dir_all(&root).map_err(|source| LocalFolderError::Io {
            operation: "create provider root",
            path: root.clone(),
            source,
        })?;
        let root = root.canonicalize().map_err(|source| LocalFolderError::Io {
            operation: "canonicalize provider root",
            path: root,
            source,
        })?;
        Ok(Self { root })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Copies an artifact into the configured local folder.
    ///
    /// # Errors
    ///
    /// Returns an error when the source or destination is invalid, unsafe, or
    /// inaccessible, the source changes size, or the conflict policy cannot be
    /// satisfied.
    pub fn upload(&self, request: &UploadRequest) -> Result<RemoteObject, LocalFolderError> {
        self.upload_with_progress(request, |_, _| false)
    }

    fn upload_with_progress(
        &self,
        request: &UploadRequest,
        mut observe: impl FnMut(u64, u64) -> bool,
    ) -> Result<RemoteObject, LocalFolderError> {
        let source = &request.artifact.local_path;
        let expected_size = request.artifact.size_bytes;
        if observe(0, expected_size) {
            return Err(LocalFolderError::Cancelled);
        }
        let source_metadata = fs::metadata(source).map_err(|source_error| LocalFolderError::Io {
            operation: "read source metadata",
            path: source.clone(),
            source: source_error,
        })?;
        if !source_metadata.is_file() {
            return Err(LocalFolderError::SourceIsNotFile(source.clone()));
        }
        if source_metadata.len() != expected_size {
            return Err(LocalFolderError::SourceSizeChanged {
                expected: expected_size,
                actual: source_metadata.len(),
            });
        }

        let relative_folder = validate_relative_folder(&request.remote_folder)?;
        let destination_directory = self.root.join(relative_folder);
        fs::create_dir_all(&destination_directory).map_err(|source_error| LocalFolderError::Io {
            operation: "create remote folder",
            path: destination_directory.clone(),
            source: source_error,
        })?;
        ensure_within_root(&self.root, &destination_directory)?;

        let requested_name = validate_file_name(&request.artifact.file_name)?;
        let destination =
            resolve_destination(&destination_directory, requested_name, request.conflict_policy)?;
        let temporary_path =
            destination_directory.join(format!(".atlas-upload-{}.tmp", Uuid::new_v4().as_simple()));

        let copy_result = copy_verified(source, &temporary_path, expected_size, |copied| {
            observe(copied, expected_size)
        });
        if let Err(error) = copy_result {
            let _ = fs::remove_file(&temporary_path);
            return Err(error);
        }
        if observe(expected_size, expected_size) {
            let _ = fs::remove_file(&temporary_path);
            return Err(LocalFolderError::Cancelled);
        }

        if let Err(error) = publish_temporary(&temporary_path, &destination, request.conflict_policy) {
            let _ = fs::remove_file(&temporary_path);
            return Err(error);
        }

        self.remote_object_for_destination(&destination, expected_size)
    }

    /// Deletes a remote object from the configured local folder.
    ///
    /// # Errors
    ///
    /// Returns an error when the object belongs to another provider, its path
    /// is invalid or escapes the provider root, or the file cannot be removed.
    pub fn delete_remote(&self, object: &RemoteObject) -> Result<bool, LocalFolderError> {
        if object.provider_id != self.id() {
            return Err(LocalFolderError::WrongProvider {
                expected: self.id().to_owned(),
                actual: object.provider_id.clone(),
            });
        }
        let relative = validate_relative_folder(&object.remote_path)?;
        let destination = self.root.join(relative);
        ensure_within_root(&self.root, &destination)?;
        match fs::remove_file(&destination) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(LocalFolderError::Io {
                operation: "delete remote artifact",
                path: destination,
                source,
            }),
        }
    }

    fn recover_deterministic_upload(
        &self,
        request: &UploadRequest,
    ) -> Result<RemoteObject, LocalFolderError> {
        let relative_folder = validate_relative_folder(&request.remote_folder)?;
        let file_name = validate_file_name(&request.artifact.file_name)?;
        let destination = self.root.join(relative_folder).join(file_name);
        ensure_within_root(&self.root, &destination)?;
        if !files_match(
            &request.artifact.local_path,
            &destination,
            request.artifact.size_bytes,
        )? {
            return Err(LocalFolderError::DeterministicConflict(destination));
        }
        self.remote_object_for_destination(&destination, request.artifact.size_bytes)
    }

    fn remote_object_for_destination(
        &self,
        destination: &Path,
        size_bytes: u64,
    ) -> Result<RemoteObject, LocalFolderError> {
        let relative_path = destination
            .strip_prefix(&self.root)
            .map_err(|_| LocalFolderError::EscapedProviderRoot(destination.to_path_buf()))?;
        let remote_path = portable_path(relative_path);
        Ok(RemoteObject {
            provider_id: self.id().to_owned(),
            remote_id: blake3::hash(remote_path.as_bytes()).to_hex().to_string(),
            remote_path,
            size_bytes,
        })
    }
}

impl DeliveryProvider for LocalFolderProvider {
    fn id(&self) -> &'static str {
        "local-folder"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            upload: true,
            delete_remote: true,
            remote_folders: true,
            ..ProviderCapabilities::default()
        }
    }
}

impl ProviderExecutor for LocalFolderProvider {
    fn upload(
        &self,
        job_id: Uuid,
        request: &UploadRequest,
        control: &ExecutionControl<'_>,
    ) -> Result<RemoteObject, ProviderExecutionError> {
        control.check_cancelled()?;
        let runtime_request = runtime_upload_request(request).map_err(|error| map_execution_error(&error))?;
        let object = match self.upload_with_progress(&runtime_request, |completed_bytes, total_bytes| {
            control.progress.report(DeliveryProgress {
                job_id,
                artifact_id: Some(request.artifact.id),
                stage: ProgressStage::Uploading,
                completed_bytes,
                total_bytes,
            });
            control.cancellation.is_cancelled()
        }) {
            Ok(object) => object,
            Err(LocalFolderError::Conflict(_)) if request.conflict_policy == ConflictPolicy::Rename => self
                .recover_deterministic_upload(&runtime_request)
                .map_err(|error| map_execution_error(&error))?,
            Err(error) => return Err(map_execution_error(&error)),
        };
        // Once the destination has been published, return the object even if a cancellation
        // arrives in the final instruction window. The runtime can then persist the remote
        // object before cancelling the job, avoiding an untracked remote orphan.
        control.progress.report(DeliveryProgress {
            job_id,
            artifact_id: Some(request.artifact.id),
            stage: ProgressStage::Uploading,
            completed_bytes: request.artifact.size_bytes,
            total_bytes: request.artifact.size_bytes,
        });
        Ok(object)
    }

    fn delete_remote(
        &self,
        object: &RemoteObject,
        control: &ExecutionControl<'_>,
    ) -> Result<bool, ProviderExecutionError> {
        control.check_cancelled()?;
        Self::delete_remote(self, object).map_err(|error| map_execution_error(&error))
    }
}

fn map_execution_error(error: &LocalFolderError) -> ProviderExecutionError {
    let disposition = match error {
        LocalFolderError::Cancelled => FailureDisposition::Cancelled,
        LocalFolderError::Io { source, .. }
            if matches!(
                source.kind(),
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            FailureDisposition::Retryable
        }
        _ => FailureDisposition::Fatal,
    };
    ProviderExecutionError {
        disposition,
        message: error.to_string(),
    }
}

fn runtime_upload_request(request: &UploadRequest) -> Result<UploadRequest, LocalFolderError> {
    if request.conflict_policy != ConflictPolicy::Rename {
        return Ok(request.clone());
    }
    let mut request = request.clone();
    request.artifact.file_name = deterministic_file_name(&request.artifact.file_name, request.artifact.id)?;
    request.conflict_policy = ConflictPolicy::Fail;
    Ok(request)
}

fn deterministic_file_name(value: &str, artifact_id: Uuid) -> Result<String, LocalFolderError> {
    validate_file_name(value)?;
    let path = Path::new(value);
    let stem = path
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or_else(|| LocalFolderError::InvalidFileName(value.to_owned()))?;
    let suffix = artifact_id.as_simple();
    Ok(path.extension().and_then(OsStr::to_str).map_or_else(
        || format!("{stem}--{suffix}"),
        |extension| format!("{stem}--{suffix}.{extension}"),
    ))
}

fn files_match(source: &Path, destination: &Path, expected_size: u64) -> Result<bool, LocalFolderError> {
    let destination_metadata = match fs::metadata(destination) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(LocalFolderError::Io {
                operation: "read deterministic destination metadata",
                path: destination.to_path_buf(),
                source,
            });
        }
    };
    if !destination_metadata.is_file() || destination_metadata.len() != expected_size {
        return Ok(false);
    }
    Ok(hash_file(source)? == hash_file(destination)?)
}

fn hash_file(path: &Path) -> Result<blake3::Hash, LocalFolderError> {
    let file = File::open(path).map_err(|source| LocalFolderError::Io {
        operation: "open artifact for deterministic verification",
        path: path.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::with_capacity(COPY_BUFFER_BYTES, file);
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0_u8; COPY_BUFFER_BYTES];
    loop {
        let read = reader.read(&mut buffer).map_err(|source| LocalFolderError::Io {
            operation: "read artifact for deterministic verification",
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize())
}

fn validate_relative_folder(value: &str) -> Result<PathBuf, LocalFolderError> {
    let path = Path::new(value);
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(segment) => clean.push(segment),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(LocalFolderError::InvalidRemotePath(value.to_owned()));
            }
        }
    }
    Ok(clean)
}

fn validate_file_name(value: &str) -> Result<&OsStr, LocalFolderError> {
    let path = Path::new(value);
    if value.trim().is_empty()
        || path.components().count() != 1
        || !matches!(path.components().next(), Some(Component::Normal(_)))
    {
        return Err(LocalFolderError::InvalidFileName(value.to_owned()));
    }
    Ok(path.as_os_str())
}

fn resolve_destination(
    directory: &Path,
    file_name: &OsStr,
    policy: ConflictPolicy,
) -> Result<PathBuf, LocalFolderError> {
    let requested = directory.join(file_name);
    if !requested.exists() || policy == ConflictPolicy::Replace {
        return Ok(requested);
    }
    if policy == ConflictPolicy::Fail {
        return Err(LocalFolderError::Conflict(requested));
    }

    let file_path = Path::new(file_name);
    let stem = file_path
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or_else(|| LocalFolderError::InvalidFileName(file_name.to_string_lossy().into_owned()))?;
    let extension = file_path.extension().and_then(OsStr::to_str);
    for suffix in 1_u32..=10_000 {
        let candidate_name = extension.map_or_else(
            || format!("{stem} ({suffix})"),
            |extension| format!("{stem} ({suffix}).{extension}"),
        );
        let candidate = directory.join(candidate_name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(LocalFolderError::RenameSpaceExhausted(requested))
}

fn copy_verified(
    source: &Path,
    destination: &Path,
    expected_size: u64,
    should_cancel: impl FnMut(u64) -> bool,
) -> Result<(), LocalFolderError> {
    let source_file = File::open(source).map_err(|source_error| LocalFolderError::Io {
        operation: "open source artifact",
        path: source.to_path_buf(),
        source: source_error,
    })?;
    let destination_file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(destination)
        .map_err(|source_error| LocalFolderError::Io {
            operation: "create temporary destination",
            path: destination.to_path_buf(),
            source: source_error,
        })?;

    let result = copy_open_files_verified(
        source,
        destination,
        source_file,
        destination_file,
        expected_size,
        should_cancel,
    );
    if result.is_err() {
        // The create-new open succeeded, so this process owns the partial file. File handles
        // have already been dropped by `copy_open_files_verified` before cleanup runs.
        let _ = fs::remove_file(destination);
    }
    result
}

fn copy_open_files_verified(
    source: &Path,
    destination: &Path,
    source_file: File,
    destination_file: File,
    expected_size: u64,
    mut should_cancel: impl FnMut(u64) -> bool,
) -> Result<(), LocalFolderError> {
    let mut reader = BufReader::with_capacity(COPY_BUFFER_BYTES, source_file);
    let mut writer = BufWriter::with_capacity(COPY_BUFFER_BYTES, destination_file);
    let mut buffer = vec![0_u8; COPY_BUFFER_BYTES];
    let mut copied = 0_u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|source_error| LocalFolderError::Io {
                operation: "read source artifact",
                path: source.to_path_buf(),
                source: source_error,
            })?;
        if read == 0 {
            break;
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|source_error| LocalFolderError::Io {
                operation: "write temporary destination",
                path: destination.to_path_buf(),
                source: source_error,
            })?;
        let read = u64::try_from(read).map_err(|_| LocalFolderError::PlatformSizeOverflow)?;
        copied = copied.saturating_add(read);
        if should_cancel(copied) {
            return Err(LocalFolderError::Cancelled);
        }
    }
    writer.flush().map_err(|source_error| LocalFolderError::Io {
        operation: "flush temporary destination",
        path: destination.to_path_buf(),
        source: source_error,
    })?;
    writer
        .get_ref()
        .sync_all()
        .map_err(|source_error| LocalFolderError::Io {
            operation: "sync temporary destination",
            path: destination.to_path_buf(),
            source: source_error,
        })?;
    if copied != expected_size {
        return Err(LocalFolderError::CopiedSizeMismatch {
            expected: expected_size,
            actual: copied,
        });
    }
    Ok(())
}

fn publish_temporary(
    temporary_path: &Path,
    destination: &Path,
    policy: ConflictPolicy,
) -> Result<(), LocalFolderError> {
    if policy == ConflictPolicy::Replace {
        return publish_replacement(temporary_path, destination);
    }

    match fs::hard_link(temporary_path, destination) {
        Ok(()) => {
            discard_published_temporary(temporary_path);
            Ok(())
        }
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
            Err(LocalFolderError::Conflict(destination.to_path_buf()))
        }
        // Some synchronized folders and network filesystems do not support hard links.
        // A create-new copy preserves no-clobber semantics while keeping the verified
        // temporary file in the same destination directory.
        Err(_) => publish_create_new_copy(temporary_path, destination),
    }
}

fn publish_replacement(temporary_path: &Path, destination: &Path) -> Result<(), LocalFolderError> {
    if !destination.exists() {
        return fs::rename(temporary_path, destination).map_err(|source| LocalFolderError::Io {
            operation: "publish replacement artifact",
            path: destination.to_path_buf(),
            source,
        });
    }

    let parent = destination
        .parent()
        .ok_or_else(|| LocalFolderError::EscapedProviderRoot(destination.to_path_buf()))?;
    let backup = parent.join(format!(".atlas-replaced-{}.bak", Uuid::new_v4().as_simple()));
    fs::rename(destination, &backup).map_err(|source| LocalFolderError::Io {
        operation: "stage existing destination for replacement",
        path: destination.to_path_buf(),
        source,
    })?;

    match fs::rename(temporary_path, destination) {
        Ok(()) => {
            // Publication is already complete. Backup cleanup is best-effort so a cleanup
            // failure cannot turn a successful publish into an untracked remote object.
            let _ = fs::remove_file(&backup);
            Ok(())
        }
        Err(source) => {
            let restore_result = fs::rename(&backup, destination);
            if let Err(restore_source) = restore_result {
                return Err(LocalFolderError::ReplacementRollback {
                    destination: destination.to_path_buf(),
                    backup,
                    publish_source: source,
                    restore_source,
                });
            }
            Err(LocalFolderError::Io {
                operation: "publish replacement artifact",
                path: destination.to_path_buf(),
                source,
            })
        }
    }
}

fn publish_create_new_copy(temporary_path: &Path, destination: &Path) -> Result<(), LocalFolderError> {
    let expected_size = fs::metadata(temporary_path)
        .map_err(|source| LocalFolderError::Io {
            operation: "read verified temporary metadata",
            path: temporary_path.to_path_buf(),
            source,
        })?
        .len();
    let copy_result = copy_verified(temporary_path, destination, expected_size, |_| false);
    if let Err(error) = copy_result {
        return match error {
            LocalFolderError::Io { source, .. } if source.kind() == io::ErrorKind::AlreadyExists => {
                Err(LocalFolderError::Conflict(destination.to_path_buf()))
            }
            other => Err(other),
        };
    }
    discard_published_temporary(temporary_path);
    Ok(())
}

fn discard_published_temporary(temporary_path: &Path) {
    // Publication is already durable. A cleanup failure must not hide the remote object from
    // the queue receipt; stale temporary files are handled by provider maintenance.
    let _ = fs::remove_file(temporary_path);
}

fn ensure_within_root(root: &Path, destination: &Path) -> Result<(), LocalFolderError> {
    let canonical_parent = destination
        .canonicalize()
        .or_else(|_| {
            destination
                .parent()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing parent"))?
                .canonicalize()
        })
        .map_err(|source| LocalFolderError::Io {
            operation: "canonicalize destination",
            path: destination.to_path_buf(),
            source,
        })?;
    if canonical_parent == root || canonical_parent.starts_with(root) {
        Ok(())
    } else {
        Err(LocalFolderError::EscapedProviderRoot(destination.to_path_buf()))
    }
}

fn portable_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(segment) => Some(segment.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[derive(Debug, Error)]
pub enum LocalFolderError {
    #[error("local-folder upload was cancelled before publication")]
    Cancelled,
    #[error("invalid remote path: {0}")]
    InvalidRemotePath(String),
    #[error("invalid artifact file name: {0}")]
    InvalidFileName(String),
    #[error("source artifact is not a regular file: {0}")]
    SourceIsNotFile(PathBuf),
    #[error("source artifact changed size: expected {expected} bytes, found {actual}")]
    SourceSizeChanged { expected: u64, actual: u64 },
    #[error("copied artifact has an unexpected size: expected {expected} bytes, copied {actual}")]
    CopiedSizeMismatch { expected: u64, actual: u64 },
    #[error("platform buffer length cannot be represented as a delivery byte count")]
    PlatformSizeOverflow,
    #[error("destination already exists: {0}")]
    Conflict(PathBuf),
    #[error("deterministic destination exists with different content: {0}")]
    DeterministicConflict(PathBuf),
    #[error("no available renamed destination for: {0}")]
    RenameSpaceExhausted(PathBuf),
    #[error("destination escaped the provider root: {0}")]
    EscapedProviderRoot(PathBuf),
    #[error("remote object belongs to {actual}, expected {expected}")]
    WrongProvider { expected: String, actual: String },
    #[error(
        "replacement publish failed for {destination}: {publish_source}; \
         rollback from {backup} also failed: {restore_source}"
    )]
    ReplacementRollback {
        destination: PathBuf,
        backup: PathBuf,
        #[source]
        publish_source: io::Error,
        restore_source: io::Error,
    },
    #[error("{operation} failed for {path}: {source}")]
    Io {
        operation: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use atlas_delivery_core::{
        ArtifactKind, ConflictPolicy, DeliveryArtifact, DeliveryProvider, UploadRequest,
    };
    use atlas_delivery_runtime::{CancellationToken, ExecutionControl, NoopProgressSink, ProviderExecutor};
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::{COPY_BUFFER_BYTES, LocalFolderError, LocalFolderProvider};

    fn request(source: PathBuf, size_bytes: u64, policy: ConflictPolicy) -> UploadRequest {
        UploadRequest {
            artifact: DeliveryArtifact {
                id: Uuid::new_v4(),
                kind: ArtifactKind::PreviewSdr,
                local_path: source,
                file_name: "capture.png".to_owned(),
                content_type: "image/png".to_owned(),
                size_bytes,
            },
            remote_folder: "Screenshots/2026".to_owned(),
            conflict_policy: policy,
        }
    }

    #[test]
    fn upload_publishes_verified_file_and_delete_is_idempotent() -> Result<(), Box<dyn std::error::Error>> {
        let source_directory = TempDir::new()?;
        let remote_directory = TempDir::new()?;
        let source = source_directory.path().join("capture.png");
        fs::write(&source, b"atlas capture")?;
        let provider = LocalFolderProvider::new(remote_directory.path())?;

        let object = provider.upload(&request(source, 13, ConflictPolicy::Fail))?;
        assert_eq!(object.provider_id, "local-folder");
        assert_eq!(object.remote_path, "Screenshots/2026/capture.png");
        assert_eq!(
            fs::read(remote_directory.path().join(&object.remote_path))?,
            b"atlas capture"
        );
        assert!(provider.delete_remote(&object)?);
        assert!(!provider.delete_remote(&object)?);
        Ok(())
    }

    #[test]
    fn rename_policy_preserves_existing_destination() -> Result<(), Box<dyn std::error::Error>> {
        let source_directory = TempDir::new()?;
        let remote_directory = TempDir::new()?;
        let source = source_directory.path().join("capture.png");
        fs::write(&source, b"new")?;
        let existing_directory = remote_directory.path().join("Screenshots/2026");
        fs::create_dir_all(&existing_directory)?;
        fs::write(existing_directory.join("capture.png"), b"existing")?;
        let provider = LocalFolderProvider::new(remote_directory.path())?;

        let object = provider.upload(&request(source, 3, ConflictPolicy::Rename))?;
        assert_eq!(object.remote_path, "Screenshots/2026/capture (1).png");
        assert_eq!(fs::read(existing_directory.join("capture.png"))?, b"existing");
        Ok(())
    }

    #[test]
    fn cancellation_before_publication_removes_temporary_output() -> Result<(), Box<dyn std::error::Error>> {
        let source_directory = TempDir::new()?;
        let remote_directory = TempDir::new()?;
        let source = source_directory.path().join("capture.png");
        fs::write(&source, vec![7_u8; COPY_BUFFER_BYTES * 2])?;
        let provider = LocalFolderProvider::new(remote_directory.path())?;
        let request = request(
            source,
            u64::try_from(COPY_BUFFER_BYTES * 2)?,
            ConflictPolicy::Fail,
        );

        let result = provider.upload_with_progress(&request, |copied, _| copied > 0);
        assert!(matches!(result, Err(LocalFolderError::Cancelled)));
        let destination = remote_directory.path().join("Screenshots/2026/capture.png");
        assert!(!destination.exists());
        let directory = destination
            .parent()
            .ok_or_else(|| std::io::Error::other("missing destination parent"))?;
        let leftovers = fs::read_dir(directory)?
            .filter_map(Result::ok)
            .collect::<Vec<_>>();
        assert!(leftovers.is_empty());
        Ok(())
    }

    #[test]
    fn replacement_preserves_a_complete_destination() -> Result<(), Box<dyn std::error::Error>> {
        let source_directory = TempDir::new()?;
        let remote_directory = TempDir::new()?;
        let source = source_directory.path().join("capture.png");
        fs::write(&source, b"first")?;
        let provider = LocalFolderProvider::new(remote_directory.path())?;
        let first = provider.upload(&request(source.clone(), 5, ConflictPolicy::Fail))?;
        fs::write(&source, b"replacement")?;
        let replaced = provider.upload(&request(source, 11, ConflictPolicy::Replace))?;
        assert_eq!(replaced.remote_path, first.remote_path);
        assert_eq!(
            fs::read(remote_directory.path().join(&replaced.remote_path))?,
            b"replacement"
        );
        Ok(())
    }

    #[test]
    fn runtime_rename_is_deterministic_across_receipt_loss() -> Result<(), Box<dyn std::error::Error>> {
        let source_directory = TempDir::new()?;
        let remote_directory = TempDir::new()?;
        let source = source_directory.path().join("capture.png");
        fs::write(&source, b"atlas capture")?;
        let provider = LocalFolderProvider::new(remote_directory.path())?;
        let request = request(source, 13, ConflictPolicy::Rename);
        let cancellation = CancellationToken::default();
        let progress = NoopProgressSink;
        let control = ExecutionControl {
            cancellation: &cancellation,
            progress: &progress,
        };

        let first = ProviderExecutor::upload(&provider, Uuid::new_v4(), &request, &control)?;
        let replay = ProviderExecutor::upload(&provider, Uuid::new_v4(), &request, &control)?;
        assert_eq!(first, replay);
        assert!(
            first
                .remote_path
                .contains(&request.artifact.id.as_simple().to_string())
        );
        let uploaded = fs::read_dir(remote_directory.path().join("Screenshots/2026"))?
            .filter_map(Result::ok)
            .collect::<Vec<_>>();
        assert_eq!(uploaded.len(), 1);
        Ok(())
    }

    #[test]
    fn traversal_and_conflicts_are_rejected() -> Result<(), Box<dyn std::error::Error>> {
        let source_directory = TempDir::new()?;
        let remote_directory = TempDir::new()?;
        let source = source_directory.path().join("capture.png");
        fs::write(&source, b"x")?;
        let provider = LocalFolderProvider::new(remote_directory.path())?;
        let mut traversal = request(source.clone(), 1, ConflictPolicy::Fail);
        traversal.remote_folder = "../escape".to_owned();
        assert!(matches!(
            provider.upload(&traversal),
            Err(LocalFolderError::InvalidRemotePath(_))
        ));

        let first = request(source, 1, ConflictPolicy::Fail);
        provider.upload(&first)?;
        assert!(matches!(
            provider.upload(&first),
            Err(LocalFolderError::Conflict(_))
        ));
        assert!(provider.capabilities().upload);
        assert!(!provider.capabilities().share_link);
        Ok(())
    }
}
