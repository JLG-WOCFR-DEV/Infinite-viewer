use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use atlas_file_type_coordinator::{FileTypeCoordinationControl, FileTypeCoordinator};
use atlas_file_type_core::FileTypeDetector;
use atlas_file_type_runtime_inventory::{
    RuntimeDescriptorIdentity, RuntimeTarget, Sha256Digest, pinned_model_sha256,
};
use atlas_file_type_scheduler::{DeferredFileTypeScheduler, DeferredFileTypeSchedulerConfig};
use atlas_file_type_supervisor::{
    ExpectedArtifact, FileTypeSupervisor, SidecarFileTypeDetector, SidecarSpec, SupervisorConfig,
};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use sha2::{Digest, Sha256};
use tauri::AppHandle;
use uuid::Uuid;

use crate::library_commands::catalog_database_path;
use crate::native_admission::NativeAdmission;

const CANONICAL_SIDECAR_DIR_ENV: &str = "INFINITE_VIEWER_FILE_TYPE_SIDECAR_DIR";
const COMPATIBILITY_SIDECAR_DIR_ENV: &str = "ATLAS_FILE_TYPE_SIDECAR_DIR";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const TERMINATION_GRACE: Duration = Duration::from_millis(250);
const IDLE_TIMEOUT: Duration = Duration::from_mins(5);
const STDERR_LIMIT: u64 = 8 * 1024;
const SCHEDULER_CONCURRENCY: usize = 1;
const SCHEDULER_QUEUE: usize = 0;
const SCHEDULER_CACHE: usize = 128;

/// Native Magika file-type host, with optional initialization isolated from the UI thread.
///
/// Detection is optional and fail-closed: a missing or untrusted sidecar leaves this host disabled
/// without affecting scan success. Magika is Apache-2.0, so presence of the application-owned
/// sidecar and pinned ONNX Runtime is sufficient; there is no product-activation gate.
#[derive(Clone, Default)]
pub struct FileTypeHostState {
    initialization: Arc<Mutex<FileTypeHostInitialization>>,
    admission: Arc<NativeAdmission>,
}

#[derive(Default)]
enum FileTypeHostInitialization {
    /// Optional detection is not configured for this runtime.
    #[default]
    Disabled,
    /// Only the latest completed generation is retained while optional startup is pending.
    Loading(Option<(Uuid, Uuid)>),
    /// Sidecar, scheduler, and catalogue connection are ready; the detector process stays lazy.
    Ready(FileTypeHost),
}

/// Result of an internal post-scan generation notification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileTypeHostNotification {
    /// Optional file-type analysis is disabled and no work was started.
    Disabled,
    /// The latest generation is retained until optional initialization completes.
    Deferred,
    /// Deferred advisory detection was admitted for the completed generation.
    Started,
    /// The host is configured but could not schedule work on the current runtime.
    Unavailable,
}

/// Exclusive Magika coordinator bound to one catalogue connection.
pub struct FileTypeHost {
    coordinator: FileTypeCoordinator,
    supervisor: FileTypeSupervisor,
    control: Mutex<FileTypeCoordinationControl>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileTypeHostError {
    Unavailable,
}

impl FileTypeHostState {
    /// Schedules discovery of a hash-pinned sidecar and a dedicated catalogue connection.
    ///
    /// Missing artifacts, hash mismatches, and catalogue errors stay disabled. Scan commands must
    /// not depend on this result. Filesystem discovery never runs on the startup caller's thread.
    #[must_use]
    pub fn start(app: &AppHandle) -> Self {
        let app = app.clone();
        Self::start_owned(crate::native_work::admission(&app), move || Self::discover(&app))
    }

    #[cfg(test)]
    fn start_with(initialize: impl FnOnce() -> Option<FileTypeHost> + Send + 'static) -> Self {
        Self::start_owned(Arc::default(), initialize)
    }

    fn start_owned(
        admission: Arc<NativeAdmission>,
        initialize: impl FnOnce() -> Option<FileTypeHost> + Send + 'static,
    ) -> Self {
        let Ok(activity) = admission.activity() else {
            return Self {
                admission,
                ..Self::default()
            };
        };
        let state = Self {
            initialization: Arc::new(Mutex::new(FileTypeHostInitialization::Loading(None))),
            admission,
        };
        let startup = state.clone();
        drop(tauri::async_runtime::spawn_blocking(move || {
            let _activity = activity;
            let initialized = initialize();
            let _ = startup.complete_initialization(initialized);
        }));
        state
    }

    fn discover(app: &AppHandle) -> Option<FileTypeHost> {
        let target = RuntimeTarget::current()?;
        let (spec, identity) = discover_sidecar_spec(
            |name| std::env::var_os(name),
            std::env::current_exe().ok().as_deref(),
            debug_workspace_root().as_deref(),
            target,
        )?;
        let database_path = catalog_database_path(app).ok()?;
        let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(database_path)).ok()?;
        FileTypeHost::try_new(spec, &identity, catalog).ok()
    }

    fn complete_initialization(&self, host: Option<FileTypeHost>) -> Option<FileTypeHostNotification> {
        let mut initialization = self.initialization.lock().ok()?;
        let pending = match &*initialization {
            FileTypeHostInitialization::Loading(pending) => *pending,
            _ => return None,
        };
        *initialization = host.map_or(
            FileTypeHostInitialization::Disabled,
            FileTypeHostInitialization::Ready,
        );
        // Admit the retained generation before a later scan can replace its coordination control.
        let notification =
            pending.map(|(root_id, generation)| initialization.notify(root_id, generation, &self.admission));
        drop(initialization);
        notification
    }

    /// Called after application admission is closed; accepted publications retain their leases.
    pub fn cancel_background(&self) -> Result<(), String> {
        let initialization = self
            .initialization
            .lock()
            .map_err(|_| "file type host unavailable")?;
        if let FileTypeHostInitialization::Ready(host) = &*initialization {
            let _ = host
                .control
                .lock()
                .map_err(|_| "file type control unavailable")?
                .shutdown();
        }
        drop(initialization);
        Ok(())
    }

    /// Blocking and explicit: never rely on managed-state Drop during process exit.
    pub fn stop_after_drain(&self) -> Result<(), String> {
        let retired = {
            let mut initialization = self
                .initialization
                .lock()
                .map_err(|_| "file type host unavailable")?;
            std::mem::take(&mut *initialization)
        };
        if let FileTypeHostInitialization::Ready(host) = retired {
            host.supervisor
                .shutdown()
                .map_err(|_| "file type process shutdown failed")?;
        }
        Ok(())
    }

    /// Optional discovery can be disabled, as on startup. Runs while close still owns admission.
    pub fn restore_after_failed_close(&self, app: &AppHandle) -> Result<(), String> {
        let discovered = Self::discover(app);
        let mut initialization = self
            .initialization
            .lock()
            .map_err(|_| "file type host unavailable")?;
        *initialization = discovered.map_or(
            FileTypeHostInitialization::Disabled,
            FileTypeHostInitialization::Ready,
        );
        drop(initialization);
        Ok(())
    }

    /// Accepts an authoritative generation notification without making scan success depend on the
    /// optional detector.
    #[must_use]
    pub fn notify_completed_generation(&self, root_id: Uuid, generation: Uuid) -> FileTypeHostNotification {
        let Ok(mut initialization) = self.initialization.lock() else {
            return FileTypeHostNotification::Unavailable;
        };
        initialization.notify(root_id, generation, &self.admission)
    }
}

impl FileTypeHostInitialization {
    fn notify(
        &mut self,
        root_id: Uuid,
        generation: Uuid,
        admission: &Arc<NativeAdmission>,
    ) -> FileTypeHostNotification {
        match self {
            Self::Disabled => FileTypeHostNotification::Disabled,
            Self::Loading(pending) => {
                *pending = Some((root_id, generation));
                FileTypeHostNotification::Deferred
            }
            Self::Ready(host) => host.schedule(root_id, generation, admission),
        }
    }
}

impl FileTypeHost {
    fn try_new(
        spec: SidecarSpec,
        identity: &RuntimeDescriptorIdentity,
        catalog: CatalogStore,
    ) -> Result<Self, FileTypeHostError> {
        let protocol_descriptor = identity
            .protocol_descriptor()
            .map_err(|_error| FileTypeHostError::Unavailable)?;
        let cache_descriptor = identity
            .cache_descriptor()
            .map_err(|_error| FileTypeHostError::Unavailable)?;
        let supervisor_config =
            SupervisorConfig::new(REQUEST_TIMEOUT, TERMINATION_GRACE, IDLE_TIMEOUT, STDERR_LIMIT)
                .map_err(|_error| FileTypeHostError::Unavailable)?;
        let supervisor = FileTypeSupervisor::new(spec, supervisor_config);
        let detector = SidecarFileTypeDetector::with_descriptors(
            supervisor.clone(),
            protocol_descriptor,
            cache_descriptor,
        );
        let scheduler_config = DeferredFileTypeSchedulerConfig::new(
            REQUEST_TIMEOUT,
            SCHEDULER_CONCURRENCY,
            SCHEDULER_QUEUE,
            SCHEDULER_CACHE,
        )
        .map_err(|_error| FileTypeHostError::Unavailable)?;
        let scheduler =
            DeferredFileTypeScheduler::new(Arc::new(detector) as Arc<dyn FileTypeDetector>, scheduler_config);
        Ok(Self {
            coordinator: FileTypeCoordinator::new(catalog, scheduler),
            supervisor,
            control: Mutex::new(FileTypeCoordinationControl::default()),
        })
    }

    fn schedule(
        &self,
        root_id: Uuid,
        generation: Uuid,
        admission: &Arc<NativeAdmission>,
    ) -> FileTypeHostNotification {
        let Ok(activity) = admission.activity() else {
            return FileTypeHostNotification::Unavailable;
        };
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return FileTypeHostNotification::Unavailable;
        };
        let Ok(mut control) = self.control.lock() else {
            return FileTypeHostNotification::Unavailable;
        };
        let _ = control.cancel();
        let next = FileTypeCoordinationControl::default();
        *control = next.clone();
        drop(control);
        let coordinator = self.coordinator.clone();
        drop(handle.spawn(async move {
            let _activity = activity;
            let _ = coordinator.run(root_id, generation, &next).await;
        }));
        FileTypeHostNotification::Started
    }
}

fn debug_workspace_root() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
    } else {
        None
    }
}

fn discover_sidecar_spec(
    mut read_env: impl FnMut(&str) -> Option<OsString>,
    current_exe: Option<&Path>,
    workspace_root: Option<&Path>,
    target: RuntimeTarget,
) -> Option<(SidecarSpec, RuntimeDescriptorIdentity)> {
    for name in [CANONICAL_SIDECAR_DIR_ENV, COMPATIBILITY_SIDECAR_DIR_ENV] {
        if let Some(value) = read_env(name) {
            return load_sidecar_spec(Path::new(&value), target).ok();
        }
    }
    let mut candidates = Vec::new();
    if let Some(parent) = current_exe.and_then(Path::parent) {
        candidates.push(parent.to_path_buf());
    }
    if let Some(root) = workspace_root {
        candidates.push(root.join(".cache/file-type-sidecar").join(target.triple()));
    }
    candidates
        .into_iter()
        .find_map(|directory| load_sidecar_spec(&directory, target).ok())
}

fn load_sidecar_spec(
    directory: &Path,
    target: RuntimeTarget,
) -> Result<(SidecarSpec, RuntimeDescriptorIdentity), FileTypeHostError> {
    let directory = canonicalize_directory(directory)?;
    let runtime_directory = atlas_file_type_runtime_layout::runtime_directory(&directory)
        .ok_or(FileTypeHostError::Unavailable)?;
    let runtime_directory = canonicalize_directory(&runtime_directory)?;
    let sidecar_path = directory.join(target.sidecar_name());
    let sidecar_hash = hash_regular_file(&sidecar_path)?;
    let sidecar =
        ExpectedArtifact::new(sidecar_path, sidecar_hash).map_err(|_error| FileTypeHostError::Unavailable)?;
    let mut runtimes = Vec::new();
    for (name, expected_hash) in target.pinned_runtime_artifacts() {
        let path = runtime_directory.join(name);
        let hash = hash_regular_file(&path)?;
        if hash != *expected_hash.as_bytes() {
            return Err(FileTypeHostError::Unavailable);
        }
        runtimes.push(ExpectedArtifact::new(path, hash).map_err(|_error| FileTypeHostError::Unavailable)?);
    }
    if runtimes.is_empty() {
        return Err(FileTypeHostError::Unavailable);
    }
    let spec = SidecarSpec::new(sidecar, runtimes, std::iter::empty::<OsString>())
        .map_err(|_error| FileTypeHostError::Unavailable)?;
    let binary = Sha256Digest::from_bytes(sidecar_hash).map_err(|_error| FileTypeHostError::Unavailable)?;
    let model = pinned_model_sha256().map_err(|_error| FileTypeHostError::Unavailable)?;
    Ok((
        spec,
        RuntimeDescriptorIdentity::from_binary_and_model(binary, model),
    ))
}

fn canonicalize_directory(path: &Path) -> Result<PathBuf, FileTypeHostError> {
    let metadata = fs::symlink_metadata(path).map_err(|_error| FileTypeHostError::Unavailable)?;
    if !metadata.file_type().is_dir() {
        return Err(FileTypeHostError::Unavailable);
    }
    let canonical = fs::canonicalize(path).map_err(|_error| FileTypeHostError::Unavailable)?;
    if !canonical.is_absolute() {
        return Err(FileTypeHostError::Unavailable);
    }
    Ok(canonical)
}

fn hash_regular_file(path: &Path) -> Result<[u8; 32], FileTypeHostError> {
    let path_metadata = fs::symlink_metadata(path).map_err(|_error| FileTypeHostError::Unavailable)?;
    if !path_metadata.file_type().is_file() || path_metadata.file_type().is_symlink() {
        return Err(FileTypeHostError::Unavailable);
    }
    let mut file = File::open(path).map_err(|_error| FileTypeHostError::Unavailable)?;
    let metadata = file.metadata().map_err(|_error| FileTypeHostError::Unavailable)?;
    if !metadata.file_type().is_file() {
        return Err(FileTypeHostError::Unavailable);
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 8 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_error| FileTypeHostError::Unavailable)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::time::Duration;

    use atlas_file_type_core::DetectorDescriptor;
    use catalog_store::{CatalogStore, CatalogStoreConfig};
    use library_scanner::{ScanOptions, ScanSession};
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::*;

    #[tokio::test]
    async fn shutdown_retains_optional_discovery_until_its_blocking_producer_returns() -> Result<(), String> {
        let admission = Arc::new(NativeAdmission::default());
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let host = FileTypeHostState::start_owned(Arc::clone(&admission), move || {
            let _ = entered.send(());
            let _ = wait.recv_timeout(Duration::from_secs(5));
            None
        });
        ready.await.map_err(|_| "discovery did not start")?;
        let departure = admission.shutdown()?;
        host.cancel_background()?;
        let mut drain = std::pin::pin!(departure.drain(Duration::from_secs(5)));
        let pending = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(drain.as_mut(), cx).is_pending())
        })
        .await;
        release.send(()).map_err(|_| "discovery release lost")?;
        drop(drain.await?);
        assert!(
            pending,
            "blocking discovery must remain owned after close admission"
        );
        host.stop_after_drain()?;
        host.stop_after_drain()?;
        Ok(())
    }

    #[test]
    fn shutdown_refuses_new_optional_discovery() -> Result<(), String> {
        let admission = Arc::new(NativeAdmission::default());
        let departure = admission.shutdown()?;
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed = Arc::clone(&invoked);
        let host = FileTypeHostState::start_owned(Arc::clone(&admission), move || {
            observed.store(true, std::sync::atomic::Ordering::Release);
            None
        });
        host.stop_after_drain()?;
        assert!(!invoked.load(std::sync::atomic::Ordering::Acquire));
        drop(departure);
        Ok(())
    }

    fn ready_host(host: FileTypeHost) -> FileTypeHostState {
        FileTypeHostState {
            initialization: Arc::new(Mutex::new(FileTypeHostInitialization::Ready(host))),
            ..FileTypeHostState::default()
        }
    }

    fn starting_host(root_id: Uuid, generation: Uuid) -> FileTypeHostState {
        FileTypeHostState {
            initialization: Arc::new(Mutex::new(FileTypeHostInitialization::Loading(Some((
                root_id, generation,
            ))))),
            ..FileTypeHostState::default()
        }
    }

    #[test]
    fn failed_initialization_resolves_pending_analysis_to_disabled() {
        let host = starting_host(Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(
            host.complete_initialization(None),
            Some(FileTypeHostNotification::Disabled)
        );
        assert_eq!(
            host.notify_completed_generation(Uuid::new_v4(), Uuid::new_v4()),
            FileTypeHostNotification::Disabled
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn successful_initialization_admits_the_pending_generation() {
        let directory = TempDir::new().unwrap_or_else(|error| unreachable!("fixture directory: {error}"));
        let executable = ExpectedArtifact::new(directory.path().join(target().sidecar_name()), [1; 32])
            .unwrap_or_else(|error| unreachable!("fixture executable: {error}"));
        let runtimes = target().pinned_runtime_artifacts().map(|(name, hash)| {
            ExpectedArtifact::new(directory.path().join(name), *hash.as_bytes())
                .unwrap_or_else(|error| unreachable!("fixture runtime: {error}"))
        });
        let spec = SidecarSpec::new(executable, runtimes, std::iter::empty::<OsString>())
            .unwrap_or_else(|error| unreachable!("fixture launch specification: {error}"));
        let binary =
            Sha256Digest::from_bytes([1; 32]).unwrap_or_else(|error| unreachable!("fixture hash: {error}"));
        let model = pinned_model_sha256().unwrap_or_else(|error| unreachable!("pinned model: {error}"));
        let identity = RuntimeDescriptorIdentity::from_binary_and_model(binary, model);
        let catalog = CatalogStore::open_in_memory(true)
            .unwrap_or_else(|error| unreachable!("fixture catalog: {error}"));
        let initialized = FileTypeHost::try_new(spec, &identity, catalog)
            .unwrap_or_else(|error| unreachable!("fixture host: {error:?}"));
        let host = starting_host(Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(
            host.complete_initialization(Some(initialized)),
            Some(FileTypeHostNotification::Started)
        );
    }

    #[test]
    fn blocked_discovery_returns_to_the_caller_and_defers_only_the_latest_scan() {
        let (entered, observed_entry) = std::sync::mpsc::sync_channel(1);
        let (release, wait_for_release) = std::sync::mpsc::sync_channel(1);
        let (returned, observed_return) = std::sync::mpsc::sync_channel(1);
        let caller = std::thread::spawn(move || {
            let host = FileTypeHostState::start_with(move || {
                let _ = entered.send(());
                let _ = wait_for_release.recv_timeout(Duration::from_secs(5));
                None
            });
            let _ = returned.send(host);
        });
        let entered = observed_entry.recv_timeout(Duration::from_secs(5));
        let returned = observed_return.recv_timeout(Duration::from_secs(1));
        let deferred = returned.as_ref().map(|host| {
            let root_id = Uuid::new_v4();
            let all_deferred = (0..100).all(|_| host.notify_completed_generation(root_id, Uuid::new_v4()) == FileTypeHostNotification::Deferred);
            let generation = Uuid::new_v4();
            let result = host.notify_completed_generation(root_id, generation);
            let state = host.initialization.lock().unwrap_or_else(|error| unreachable!("startup state: {error}"));
            let keeps_latest = matches!(&*state, FileTypeHostInitialization::Loading(Some(ids)) if *ids == (root_id, generation));
            drop(state);
            (result, all_deferred, keeps_latest)
        });
        // Release and join before assertions so the deliberately blocked fixture always cleans up.
        let _ = release.send(());
        let joined = caller.join();
        assert!(entered.is_ok());
        assert!(joined.is_ok());
        assert!(returned.is_ok(), "optional discovery blocked the startup caller");
        assert_eq!(deferred, Ok((FileTypeHostNotification::Deferred, true, true)));
    }

    fn target() -> RuntimeTarget {
        RuntimeTarget::current().unwrap_or_else(|| unreachable!("host tests require a supported target"))
    }

    fn write_sidecar_layout(directory: &Path, sidecar: &[u8], runtime: &[u8]) -> PathBuf {
        let sidecar_path = directory.join(target().sidecar_name());
        std::fs::write(&sidecar_path, sidecar)
            .unwrap_or_else(|error| unreachable!("sidecar fixture must write: {error}"));
        let runtime_name = target()
            .pinned_runtime_artifacts()
            .next()
            .unwrap_or_else(|| unreachable!("supported targets pin at least one runtime"))
            .0;
        std::fs::write(directory.join(runtime_name), runtime)
            .unwrap_or_else(|error| unreachable!("runtime fixture must write: {error}"));
        if cfg!(target_os = "windows") {
            std::fs::write(directory.join("onnxruntime_providers_shared.dll"), runtime)
                .unwrap_or_else(|error| unreachable!("windows provider fixture must write: {error}"));
        }
        directory.to_path_buf()
    }

    fn provisioned_runtime_bytes() -> Option<Vec<u8>> {
        let current = RuntimeTarget::current()?;
        let name = current.pinned_runtime_artifacts().next()?.0;
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.cache/file-type-runtime")
            .join(current.triple())
            .join(name);
        std::fs::read(path).ok()
    }

    fn scan_png(catalog: &mut CatalogStore, root: &Path) -> (Uuid, Uuid, Uuid) {
        let mut session = ScanSession::start(root, ScanOptions::default())
            .unwrap_or_else(|error| unreachable!("scan session must start: {error}"));
        catalog
            .begin_scan(&session.progress(), 10_000)
            .unwrap_or_else(|error| unreachable!("scan begin must succeed: {error}"));
        while let Some(batch) = session.next_batch(128) {
            catalog
                .apply_scan_batch(&batch, 10_000)
                .unwrap_or_else(|error| unreachable!("scan batch must apply: {error}"));
        }
        let completion = session
            .finish()
            .unwrap_or_else(|error| unreachable!("scan finish must succeed: {error}"));
        catalog
            .complete_scan(&completion)
            .unwrap_or_else(|error| unreachable!("scan complete must succeed: {error}"));
        let location_id = catalog
            .list_file_type_candidates(
                completion.progress.root_id,
                &DetectorDescriptor::new("unused", "1", "1", "mode")
                    .unwrap_or_else(|error| unreachable!("query descriptor: {error}")),
                completion.progress.scan_id,
                None,
                8,
            )
            .unwrap_or_else(|error| unreachable!("candidate list must succeed: {error}"))
            .candidates
            .into_iter()
            .next()
            .unwrap_or_else(|| unreachable!("scanned png must be a file-type candidate"))
            .location_id();
        (
            completion.progress.root_id,
            completion.progress.scan_id,
            location_id,
        )
    }

    #[test]
    fn default_host_is_inert() {
        let host = FileTypeHostState::default();
        assert_eq!(
            host.notify_completed_generation(Uuid::new_v4(), Uuid::new_v4()),
            FileTypeHostNotification::Disabled
        );
    }

    #[test]
    fn missing_sidecar_directory_stays_disabled() {
        let missing = PathBuf::from("/tmp/infinite-viewer-missing-file-type-sidecar");
        assert!(load_sidecar_spec(&missing, target()).is_err());
        assert!(
            discover_sidecar_spec(|_| None, Some(&missing.join("infinite-viewer")), None, target()).is_none()
        );
    }

    #[test]
    fn altered_runtime_hash_is_rejected() {
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        write_sidecar_layout(directory.path(), b"sidecar", b"not-the-pinned-runtime");
        assert!(load_sidecar_spec(directory.path(), target()).is_err());
    }

    #[test]
    fn canonical_sidecar_dir_env_does_not_fall_through() {
        let canonical = PathBuf::from("/tmp/infinite-viewer-missing-canonical-sidecar");
        let compatibility =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        write_sidecar_layout(compatibility.path(), b"sidecar", b"runtime");
        let discovered = discover_sidecar_spec(
            |name| match name {
                CANONICAL_SIDECAR_DIR_ENV => Some(OsString::from(&canonical)),
                COMPATIBILITY_SIDECAR_DIR_ENV => Some(OsString::from(compatibility.path())),
                _ => None,
            },
            None,
            None,
            target(),
        );
        assert!(discovered.is_none());
    }

    #[test]
    fn provisioned_runtime_and_dummy_sidecar_form_a_spec() {
        let Some(runtime) = provisioned_runtime_bytes() else {
            return;
        };
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        write_sidecar_layout(directory.path(), b"local-sidecar", &runtime);
        if cfg!(target_os = "windows") {
            let provider_name = "onnxruntime_providers_shared.dll";
            let provider = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../.cache/file-type-runtime")
                .join(target().triple())
                .join(provider_name);
            let Ok(bytes) = std::fs::read(&provider) else {
                return;
            };
            std::fs::write(directory.path().join(provider_name), bytes)
                .unwrap_or_else(|error| unreachable!("windows provider must copy: {error}"));
        }
        let (spec, identity) = load_sidecar_spec(directory.path(), target())
            .unwrap_or_else(|error| unreachable!("provisioned runtime spec must load: {error:?}"));
        drop(spec);
        let cache = identity
            .cache_descriptor()
            .unwrap_or_else(|error| unreachable!("cache descriptor must build: {error}"));
        assert!(cache.adapter_version().contains("binary.sha256."));
        assert!(cache.model_version().contains("sha256."));
        assert_eq!(cache.detector_id(), "magika");
    }

    #[test]
    fn notify_without_tokio_runtime_is_unavailable() {
        let Some(runtime) = provisioned_runtime_bytes() else {
            return;
        };
        let directory =
            TempDir::new().unwrap_or_else(|error| unreachable!("temporary directory must exist: {error}"));
        write_sidecar_layout(directory.path(), b"local-sidecar", &runtime);
        if cfg!(target_os = "windows") {
            return;
        }
        let (spec, identity) = load_sidecar_spec(directory.path(), target())
            .unwrap_or_else(|error| unreachable!("provisioned runtime spec must load: {error:?}"));
        let catalog = CatalogStore::open_in_memory(true)
            .unwrap_or_else(|error| unreachable!("in-memory catalog must open: {error}"));
        let host = ready_host(
            FileTypeHost::try_new(spec, &identity, catalog)
                .unwrap_or_else(|error| unreachable!("host must construct: {error:?}")),
        );
        assert_eq!(
            host.notify_completed_generation(Uuid::new_v4(), Uuid::new_v4()),
            FileTypeHostNotification::Unavailable
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires INFINITE_VIEWER_FILE_TYPE_SIDECAR_DIR pointing at a staged Magika sidecar"]
    async fn staged_sidecar_publishes_png_after_scan() {
        let stage = std::env::var_os(CANONICAL_SIDECAR_DIR_ENV).unwrap_or_else(|| {
            unreachable!("set INFINITE_VIEWER_FILE_TYPE_SIDECAR_DIR to a staged sidecar directory")
        });
        let (spec, identity) = load_sidecar_spec(Path::new(&stage), target())
            .unwrap_or_else(|error| unreachable!("staged sidecar spec must load: {error:?}"));
        assert_sidecar_publishes_png(spec, identity).await;
    }

    #[cfg(target_os = "macos")]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires an explicitly provisioned release Magika/ONNX stage; launches its copied worker"]
    async fn bundled_sidecar_publishes_png_after_scan() {
        let stage = std::env::var_os(CANONICAL_SIDECAR_DIR_ENV).map_or_else(
            || unreachable!("provide the staged sidecar explicitly"),
            PathBuf::from,
        );
        let bundle = TempDir::new().unwrap_or_else(|error| unreachable!("bundle fixture: {error}"));
        let contents = bundle.path().join("Relocated Gallery.app/Contents");
        let executables = contents.join("MacOS");
        let frameworks = contents.join("Frameworks");
        std::fs::create_dir_all(&executables).unwrap_or_else(|error| unreachable!("bundle fixture: {error}"));
        std::fs::create_dir_all(&frameworks).unwrap_or_else(|error| unreachable!("bundle fixture: {error}"));
        std::fs::copy(
            stage.join(target().sidecar_name()),
            executables.join(target().sidecar_name()),
        )
        .unwrap_or_else(|error| unreachable!("sidecar fixture: {error}"));
        for (name, _) in target().pinned_runtime_artifacts() {
            std::fs::copy(stage.join(name), frameworks.join(name))
                .unwrap_or_else(|error| unreachable!("runtime fixture: {error}"));
        }
        let (spec, identity) = discover_sidecar_spec(
            |_| None,
            Some(&executables.join("infinite-viewer")),
            None,
            target(),
        )
        .unwrap_or_else(|| unreachable!("bundle must resolve without environment or workspace fallback"));
        assert_sidecar_publishes_png(spec, identity).await;

        let altered = frameworks.join("altered-runtime");
        std::fs::write(&altered, b"altered-runtime")
            .unwrap_or_else(|error| unreachable!("altered fixture: {error}"));
        std::fs::rename(altered, frameworks.join("libonnxruntime.dylib"))
            .unwrap_or_else(|error| unreachable!("replace fixture: {error}"));
        std::fs::copy(
            stage.join("libonnxruntime.dylib"),
            executables.join("libonnxruntime.dylib"),
        )
        .unwrap_or_else(|error| unreachable!("adjacent bait: {error}"));
        assert!(
            discover_sidecar_spec(
                |_| None,
                Some(&executables.join("infinite-viewer")),
                None,
                target(),
            )
            .is_none()
        );
    }

    async fn assert_sidecar_publishes_png(spec: SidecarSpec, identity: RuntimeDescriptorIdentity) {
        let images = TempDir::new().unwrap_or_else(|error| unreachable!("image fixture directory: {error}"));
        std::fs::write(
            images.path().join("sample.png"),
            include_bytes!("../resources/sample-library/01-horizon.png"),
        )
        .unwrap_or_else(|error| unreachable!("png fixture must write: {error}"));
        let catalog_dir = TempDir::new().unwrap_or_else(|error| unreachable!("catalog directory: {error}"));
        let catalog_path = catalog_dir.path().join("catalog.sqlite");
        let mut catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_path.clone()))
            .unwrap_or_else(|error| unreachable!("catalog must open: {error}"));
        let (root_id, generation, location_id) = scan_png(&mut catalog, images.path());
        drop(catalog);
        let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_path.clone()))
            .unwrap_or_else(|error| unreachable!("coordinator catalog must open: {error}"));
        let cache_descriptor = identity
            .cache_descriptor()
            .unwrap_or_else(|error| unreachable!("cache descriptor must build: {error}"));
        let host = ready_host(
            FileTypeHost::try_new(spec, &identity, catalog)
                .unwrap_or_else(|error| unreachable!("host must construct: {error:?}")),
        );
        assert_eq!(
            host.notify_completed_generation(root_id, generation),
            FileTypeHostNotification::Started
        );
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let stored = loop {
            let catalog = CatalogStore::open(&CatalogStoreConfig::local_default(catalog_path.clone()))
                .unwrap_or_else(|error| unreachable!("poll catalog must open: {error}"));
            let detection = catalog
                .get_current_file_type_detection(root_id, location_id, &cache_descriptor)
                .unwrap_or_else(|error| unreachable!("detection lookup must succeed: {error}"));
            if let Some(detection) = detection {
                break detection;
            }
            if tokio::time::Instant::now() >= deadline {
                unreachable!("Magika detection did not publish within 30s");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert_eq!(stored.label, "png");
    }
}
