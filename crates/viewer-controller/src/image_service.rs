//! The image service (lot A1): it owns the decode worker and the decoded pixels, outside the chrome's state.
//!
//! The worker (`decode-worker`, through `media-transport`) starts on the first request, never at launch, and always
//! off the UI thread: [`ImageService::decode`] blocks, so the shell runs it on GPUI's background executor. When the
//! worker has died, the next request relaunches it once; if that fails, the request answers
//! [`ViewerError::WorkerUnavailable`]. A request during which the worker dies answers [`ViewerError::WorkerDied`]
//! and is not retried: the file may be what killed it.
//!
//! The chrome receives only [`ImageState`]: name, dimensions, encoding and progress. The pixels stay here, where
//! the viewport host will read them (lot A3). `AGENTS.md`: image pixels never enter chrome state.
//!
//! Lot A2, the preview cache (`preview-cache`, decision D13). A request has three blocking steps, all off the UI
//! thread, and the first two run side by side:
//!
//! 1. [`ImageService::preview`] hashes the file and looks its preview up. A hit becomes the current image at once.
//! 2. [`ImageService::decode`] decodes the full image, which replaces the preview.
//! 3. [`ImageService::store_previews`] writes the preview of what step 2 decoded, when step 1 missed.
//!
//! The cache opens on the first request, never at launch. It is only a cache: when it cannot open, read or write,
//! the failure is logged and the decode goes on without it.
//!
//! Decoded neighbours (the prefetch lot). Beside the current image the service keeps a few decoded ones, within
//! [`NEIGHBOUR_BYTES`]: the photo the session will show next, decoded ahead by [`ImageService::plan_prefetch`]
//! while the current one is looked at, and the photos that were just left. A request for one of them is answered
//! from memory, without the worker, when the file has not changed since. A request for a photo whose decode ahead
//! is still running waits for it instead of decoding the file twice. The worker's own memory budget (lot B1)
//! bounds what decodes at once; nothing is decoded ahead of a photo too large to be kept.
//!
//! A decode ahead is given up as soon as a request arrives for another file: the session is going elsewhere, and
//! that request must not wait behind it in the worker. The worker stops as soon as it can (`decode-worker`).

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use decoded_image::DecodedImage;
use media_transport::{Cancellation, ClientOptions, DecodeClient, GivenUp, TransportError};
use preview_cache::{DEFAULT_BUDGET_BYTES, DEFAULT_MAX_EDGE, PreviewCache, PreviewKey, Stored};

use crate::catalog::group_digits;
use crate::error::ViewerError;

/// What the decoded neighbours may take in memory beside the current image: two photos of 24 MP, or one of 64 MP,
/// in f16.
pub const NEIGHBOUR_BYTES: u64 = 512 * 1024 * 1024;
/// How long the worker has to stop a decode that was given up before it is killed and replaced (decision D24). A
/// file decoded a band at a time stops in a few tens of milliseconds; a codec that has started does not stop.
const GIVEN_UP_GRACE: Duration = Duration::from_millis(100);
/// How many decoded neighbours are kept at most: the photo ahead and the one just left.
const NEIGHBOURS: usize = 2;
/// Cap for the in-memory `(path, max_edge) -> (FileStamp, PreviewKey)` index so repeated cache lookups
/// avoid re-hashing unchanged files while keeping memory bounded.
const MAX_KEY_INDEX_ENTRIES: usize = 16_384;
/// Longest edge for gallery / grid / canvas thumbnails decoded through the worker's fast thumbnail path.
pub const GALLERY_THUMBNAIL_MAX_EDGE: u32 = 512;

/// Gives the worker's options for each launch, numbered from 0. Production always answers the same; tests start
/// the first worker with a fault and its relaunch without.
pub type Launcher = dyn Fn(u64) -> Result<ClientOptions, TransportError> + Send + Sync;

/// What the chrome knows about a decoded image. It holds no pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    /// The file's name, without its folder.
    pub file_name: String,
    pub width: u32,
    pub height: u32,
    /// The source codec's stable identifier (`SourceEncoding::codec`): `avif`, `jpeg-xl`…
    pub codec: String,
    pub bits_per_sample: u8,
    pub float_samples: bool,
}

impl ImageInfo {
    fn of(file_name: String, image: &DecodedImage) -> Self {
        let source = image.source();
        Self {
            file_name,
            width: image.width(),
            height: image.height(),
            codec: source.codec().to_owned(),
            bits_per_sample: source.bits_per_sample(),
            float_samples: source.float_samples(),
        }
    }

    /// `AVIF 10 bits`, `OpenEXR 16 bits flottants`.
    #[must_use]
    pub fn encoding(&self) -> String {
        let samples = if self.float_samples { " flottants" } else { "" };
        format!(
            "{} {} bits{samples}",
            codec_label(&self.codec),
            self.bits_per_sample
        )
    }

    /// `256 × 48 px`, digits grouped.
    #[must_use]
    pub fn dimensions(&self) -> String {
        format!(
            "{} × {} px",
            group_digits(u64::from(self.width)),
            group_digits(u64::from(self.height))
        )
    }
}

/// The display name of a codec identifier.
#[must_use]
pub fn codec_label(codec: &str) -> String {
    match codec {
        "jpeg-xl" => "JPEG XL".to_owned(),
        "jpeg2000" => "JPEG 2000".to_owned(),
        "openexr" => "OpenEXR".to_owned(),
        "webp" => "WebP".to_owned(),
        other => other.to_uppercase(),
    }
}

/// The image the chrome shows the state of.
#[derive(Debug, Default)]
pub enum ImageState {
    /// Nothing was asked for.
    #[default]
    Idle,
    Decoding {
        file_name: String,
    },
    /// The cached preview is the current image while the full image decodes. Its dimensions are the preview's.
    Preview(ImageInfo),
    Ready(ImageInfo),
    Failed {
        file_name: String,
        error: ViewerError,
    },
}

impl ImageState {
    /// The status bar sentence, or `None` when nothing was asked for. It names the file, never its folder.
    #[must_use]
    pub fn status_line(&self) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Decoding { file_name } => Some(format!("{file_name} · décodage en cours…")),
            Self::Preview(info) => Some(format!(
                "{} · aperçu {} · {} · décodage en cours…",
                info.file_name,
                info.dimensions(),
                info.encoding()
            )),
            Self::Ready(info) => Some(format!(
                "{} · {} · {} · prêt",
                info.file_name,
                info.dimensions(),
                info.encoding()
            )),
            Self::Failed { file_name, error } => Some(format!("{file_name} · {}", error.user_message())),
        }
    }
}

/// A request, in the order they were made. Only the latest one's answer is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);

/// The latest request's pixels, for the viewport host. Never for the chrome.
#[derive(Clone, Debug)]
pub struct CurrentImage {
    /// The request these pixels answer: the same for a file's cached preview and for its full image.
    pub request: Ticket,
    pub image: Arc<DecodedImage>,
    /// The cached preview, shown until the full image arrives.
    pub preview: bool,
}

/// Where the preview cache lives and what it may hold (decision D13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewOptions {
    pub root: PathBuf,
    /// Bytes on disk; the least recently used previews go first.
    pub budget: u64,
    /// The longest side of a preview, in pixels.
    pub max_edge: u32,
}

impl PreviewOptions {
    /// The cache at `root`, with D13's defaults: 2048 px and 2 GiB.
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            budget: DEFAULT_BUDGET_BYTES,
            max_edge: DEFAULT_MAX_EDGE,
        }
    }
}

/// The image service. Cloning shares it.
#[derive(Clone)]
pub struct ImageService {
    inner: Arc<Inner>,
}

struct Inner {
    launcher: Box<Launcher>,
    launches: AtomicU64,
    latest: AtomicU64,
    client: Mutex<Option<Arc<DecodeClient>>>,
    current: Mutex<Option<Current>>,
    previews: Mutex<Previews>,
    /// What [`ImageService::preview`] learnt about the latest request's file.
    lookup: Mutex<Option<(Ticket, Lookup)>>,
    /// Decoded images whose preview is still to write.
    unsaved: Mutex<Vec<Unsaved>>,
    /// Decoded images kept beside the current one, the oldest first.
    neighbours: Mutex<Vec<Neighbour>>,
    /// What the neighbours may take, in bytes; 0 keeps none and decodes nothing ahead.
    neighbour_budget: AtomicU64,
    /// The decodes ahead that are running.
    ahead: Mutex<Vec<Arc<Ahead>>>,
    /// Fast `(path, max_edge) -> (FileStamp, PreviewKey)` index to avoid full-file BLAKE3 hashing on revisits.
    key_index: Mutex<HashMap<(PathBuf, u32), (FileStamp, PreviewKey)>>,
    /// Decodes asked of the worker.
    decodes: AtomicU64,
}

/// The image the viewport host shows.
struct Current {
    ticket: Ticket,
    image: Arc<DecodedImage>,
    /// Whether this is the cached preview, shown until the full image arrives.
    preview: bool,
    path: PathBuf,
    /// The file as it was when it was decoded; `None` for a preview, which is never kept as a neighbour.
    stamp: Option<FileStamp>,
}

/// A decoded image kept beside the current one.
struct Neighbour {
    path: PathBuf,
    /// The file as it was just before it was decoded: a file that changed since is decoded again.
    stamp: FileStamp,
    image: Arc<DecodedImage>,
}

/// A decode ahead that is running, for a request of the same file to wait on.
struct Ahead {
    path: PathBuf,
    done: Mutex<bool>,
    finished: Condvar,
    /// Gives the decode up when the session goes to another photo.
    cancellation: Cancellation,
}

/// A decode ahead of a photo the session will show next, planned on the UI thread and run off it.
///
/// While it exists, a request for the same file waits for it. Dropping it, run or not, lets them go on.
pub struct Prefetch {
    service: ImageService,
    ahead: Arc<Ahead>,
}

impl Prefetch {
    /// Decodes the photo in the worker and keeps it as a neighbour. **Blocks**: call it off the UI thread. Answers
    /// whether the photo was kept. A failure is only logged: the photo says why when it is asked for.
    #[must_use]
    pub fn run(self) -> bool {
        let path = &self.ahead.path;
        let Some(stamp) = FileStamp::of(path) else {
            return false;
        };
        match self.service.decode_in_worker(path, &self.ahead.cancellation) {
            Ok(image) => {
                let image = Arc::new(image);
                self.service.remember_unsaved(path, None, &image);
                self.service.keep(path, Some(stamp), image)
            }
            Err(ViewerError::Superseded) => {
                tracing::info!(target: "images", "the decode ahead was given up: the session went elsewhere");
                // This thread sees to it that the codec stops, so that the request that gave it up does not wait.
                self.service.stop_given_up();
                false
            }
            Err(error) => {
                tracing::info!(target: "images", %error, "the photo ahead could not be decoded");
                false
            }
        }
    }
}

impl Drop for Prefetch {
    fn drop(&mut self) {
        lock(&self.service.inner.ahead).retain(|ahead| !Arc::ptr_eq(ahead, &self.ahead));
        *lock(&self.ahead.done) = true;
        self.ahead.finished.notify_all();
    }
}

/// The bytes a decoded image takes in memory: its f16 pixels and its gain map.
fn image_bytes(image: &DecodedImage) -> u64 {
    let samples = image.pixels().len() + image.gain_map().map_or(0, |map| map.samples().len());
    u64::try_from(samples.saturating_mul(2)).unwrap_or(u64::MAX)
}

/// The preview cache, opened on the first request.
enum Previews {
    Off,
    Closed(PreviewOptions),
    Open(Arc<PreviewCache>, u32),
}

/// A file as it was when it was hashed. A file that changed since is not the one the worker decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    bytes: u64,
    modified: Option<SystemTime>,
}

impl FileStamp {
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(Self {
            bytes: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

#[derive(Clone, Copy)]
struct Lookup {
    key: PreviewKey,
    stamp: FileStamp,
    hit: bool,
}

struct Unsaved {
    path: PathBuf,
    lookup: Option<Lookup>,
    image: Arc<DecodedImage>,
}

impl ImageService {
    /// A service whose worker is the one installed beside this executable. `session_file` records the worker's
    /// session while it runs, so that the next start removes what a crash of both processes left in shared memory.
    #[must_use]
    pub fn beside_executable(session_file: Option<PathBuf>) -> Self {
        Self::new(move |_| {
            let mut options = ClientOptions::beside_executable()?;
            options.session_file.clone_from(&session_file);
            Ok(options)
        })
    }

    /// A service that launches its worker with `launcher`'s options. Nothing starts until the first request.
    pub fn new(
        launcher: impl Fn(u64) -> Result<ClientOptions, TransportError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                launcher: Box::new(launcher),
                launches: AtomicU64::new(0),
                latest: AtomicU64::new(0),
                client: Mutex::new(None),
                current: Mutex::new(None),
                previews: Mutex::new(Previews::Off),
                lookup: Mutex::new(None),
                unsaved: Mutex::new(Vec::new()),
                neighbours: Mutex::new(Vec::new()),
                neighbour_budget: AtomicU64::new(NEIGHBOUR_BYTES),
                ahead: Mutex::new(Vec::new()),
                key_index: Mutex::new(HashMap::new()),
                decodes: AtomicU64::new(0),
            }),
        }
    }

    /// The same service with a preview cache. Nothing is opened or read until the first request.
    #[must_use]
    pub fn with_previews(self, options: PreviewOptions) -> Self {
        *lock(&self.inner.previews) = Previews::Closed(options);
        self
    }

    /// The same service with `bytes` for its decoded neighbours instead of [`NEIGHBOUR_BYTES`]. With 0 it keeps
    /// none and decodes nothing ahead.
    #[must_use]
    pub fn with_neighbour_budget(self, bytes: u64) -> Self {
        self.inner.neighbour_budget.store(bytes, Ordering::Release);
        self
    }

    /// Starts a request. Its answer is kept only while no later request has started.
    #[must_use]
    pub fn begin(&self) -> Ticket {
        Ticket(self.inner.latest.fetch_add(1, Ordering::AcqRel) + 1)
    }

    /// Whether `ticket` is the latest request.
    #[must_use]
    pub fn is_latest(&self, ticket: Ticket) -> bool {
        self.inner.latest.load(Ordering::Acquire) == ticket.0
    }

    /// Decodes `path` in the worker, starting it if needed. **Blocks**: call it off the UI thread. The pixels stay
    /// in the service when `ticket` is still the latest request; the answer carries only what the chrome shows.
    ///
    /// # Errors
    ///
    /// [`ViewerError::WorkerUnavailable`] when the worker cannot start, [`ViewerError::WorkerDied`] when it died
    /// during this decode, and the other decode variants of [`ViewerError::from_decode`].
    pub fn decode(&self, ticket: Ticket, path: &Path) -> Result<ImageInfo, ViewerError> {
        // The session is going to `path`: a decode ahead of another file is no longer wanted, and this request
        // must not wait behind it.
        self.give_up_prefetches_except(path);
        // A decode ahead of this very file is running: its answer is this request's.
        let waited = self.wait_for_prefetch(path);
        let stamp = FileStamp::of(path);
        let kept = stamp.and_then(|stamp| self.take_neighbour(path, stamp));
        let image = if let Some(image) = kept {
            tracing::info!(target: "images", "image taken from the decoded neighbours");
            image
        } else if waited && !self.is_latest(ticket) {
            // The decode ahead it waited for was given up by a later request, which replaced this one too.
            return Err(ViewerError::Superseded);
        } else {
            Arc::new(self.decode_in_worker(path, &Cancellation::default())?)
        };
        let info = ImageInfo::of(file_name(path), &image);
        tracing::info!(
            target: "images",
            width = info.width,
            height = info.height,
            codec = %info.codec,
            bits = info.bits_per_sample,
            "image decoded"
        );
        let lookup = lock(&self.inner.lookup)
            .take_if(|(asked, _)| *asked == ticket)
            .map(|(_, lookup)| lookup);
        if !lookup.is_some_and(|lookup| lookup.hit) {
            self.remember_unsaved(path, lookup, &image);
        }
        self.show(ticket, path, stamp, image);
        Ok(info)
    }

    /// Reads gallery pixels without publishing a new foreground request. Runs on the thumbnail worker.
    ///
    /// # Errors
    ///
    /// Returns a [`ViewerError`] if decoding the file through the worker fails or is cancelled.
    pub fn gallery_image(
        &self,
        path: &Path,
        cancel: &Cancellation,
    ) -> Result<Arc<DecodedImage>, ViewerError> {
        if let Some(current) = lock(&self.inner.current)
            .as_ref()
            .filter(|photo| photo.path == path && self.is_latest(photo.ticket))
        {
            return Ok(Arc::clone(&current.image));
        }
        if let Some(stamp) = FileStamp::of(path)
            && let Some(neighbour) = lock(&self.inner.neighbours)
                .iter()
                .find(|entry| entry.path == path && entry.stamp == stamp)
        {
            return Ok(Arc::clone(&neighbour.image));
        }
        let previews = self.previews();
        if let Some((cache, max_edge)) = &previews {
            // Check existing full-size preview first, then dedicated thumbnail entry.
            if let Some((key, _)) = self.identify_cached(path, *max_edge)
                && let Ok(Some(image)) = cache.get(&key)
            {
                return Ok(Arc::new(image));
            }
            if GALLERY_THUMBNAIL_MAX_EDGE != *max_edge
                && let Some((thumb_key, _)) = self.identify_cached(path, GALLERY_THUMBNAIL_MAX_EDGE)
                && let Ok(Some(image)) = cache.get(&thumb_key)
            {
                return Ok(Arc::new(image));
            }
        }
        let decoded = self.decode_in_worker_with_edge(path, Some(GALLERY_THUMBNAIL_MAX_EDGE), cancel)?;
        let image = Arc::new(decoded);
        if let Some((cache, _)) = previews
            && let Some((thumb_key, stamp)) = self.identify_cached(path, GALLERY_THUMBNAIL_MAX_EDGE)
            && FileStamp::of(path) == Some(stamp)
            && !cache.contains(&thumb_key)
            && let Err(error) = cache.put(&thumb_key, &image)
        {
            tracing::warn!(target: "images", %error, "the gallery thumbnail cannot be stored");
        }
        Ok(image)
    }

    /// Asks the worker for `path`, starting it if needed. **Blocks**, until `cancellation` gives the decode up:
    /// the answer is then [`ViewerError::Superseded`].
    fn decode_in_worker(
        &self,
        path: &Path,
        cancellation: &Cancellation,
    ) -> Result<DecodedImage, ViewerError> {
        self.decode_in_worker_with_edge(path, None, cancellation)
    }

    fn decode_in_worker_with_edge(
        &self,
        path: &Path,
        max_edge: Option<u32>,
        cancellation: &Cancellation,
    ) -> Result<DecodedImage, ViewerError> {
        let mut client = self.client()?;
        // A decode that was given up may still hold the worker: it gets a moment to stop, then the worker is
        // replaced, so that this decode does not wait behind a codec nobody wants the result of.
        if client.stop_given_up(GIVEN_UP_GRACE) == GivenUp::Killed {
            client = self.client()?;
        }
        self.inner.decodes.fetch_add(1, Ordering::AcqRel);
        let run = |client: &DecodeClient| {
            max_edge.map_or_else(
                || client.decode_unless(path, cancellation),
                |edge| client.decode_thumbnail_unless(path, edge, cancellation),
            )
        };
        let mut decoded = run(&client);
        if matches!(decoded, Err(TransportError::WorkerStopped)) {
            // Another request replaced the worker between the two steps: the file is not at fault, so once more.
            client = self.client()?;
            decoded = run(&client);
        }
        decoded.map_err(|error| {
            let error = ViewerError::from_decode(error, client.is_alive());
            if !matches!(error, ViewerError::Superseded) {
                let causes = crate::error::causes(&error);
                tracing::warn!(target: "images", %error, %causes, "decode failed");
            }
            error
        })
    }

    /// Lets the running worker stop the decodes that were given up, and kills it when one still runs alone. The
    /// next request starts another. **Blocks** for [`GIVEN_UP_GRACE`] at most.
    fn stop_given_up(&self) {
        let client = lock(&self.inner.client).as_ref().map(Arc::clone);
        if let Some(client) = client
            && client.stop_given_up(GIVEN_UP_GRACE) == GivenUp::Killed
        {
            tracing::info!(target: "images", "decode worker stopped: it ran a decode that was given up");
        }
    }

    /// Gives up the decodes ahead of every file but `path`.
    fn give_up_prefetches_except(&self, path: &Path) {
        let unwanted: Vec<Cancellation> = lock(&self.inner.ahead)
            .iter()
            .filter(|ahead| ahead.path != path)
            .map(|ahead| ahead.cancellation.clone())
            .collect();
        for cancellation in unwanted {
            cancellation.cancel();
        }
    }

    /// Makes `image` the current one when `ticket` is still the latest request, and keeps the image it replaces
    /// as a neighbour. The image of a superseded request is kept as a neighbour too: it is decoded, and the
    /// photo is close by.
    fn show(&self, ticket: Ticket, path: &Path, stamp: Option<FileStamp>, image: Arc<DecodedImage>) {
        if !self.is_latest(ticket) {
            self.keep(path, stamp, image);
            return;
        }
        let replaced = lock(&self.inner.current).replace(Current {
            ticket,
            image,
            preview: false,
            path: path.to_owned(),
            stamp,
        });
        if let Some(replaced) = replaced.filter(|replaced| !replaced.preview && replaced.path != path) {
            self.keep(&replaced.path, replaced.stamp, replaced.image);
        }
    }

    /// Keeps `image` as a neighbour, and lets the oldest go beyond the budget. Answers whether it was kept: not
    /// without a stamp, and not when it alone is over the budget.
    fn keep(&self, path: &Path, stamp: Option<FileStamp>, image: Arc<DecodedImage>) -> bool {
        let budget = self.inner.neighbour_budget.load(Ordering::Acquire);
        let Some(stamp) = stamp.filter(|_| image_bytes(&image) <= budget) else {
            return false;
        };
        let mut neighbours = lock(&self.inner.neighbours);
        neighbours.retain(|neighbour| neighbour.path != path);
        neighbours.push(Neighbour {
            path: path.to_owned(),
            stamp,
            image,
        });
        let bytes = |neighbours: &[Neighbour]| -> u64 {
            neighbours
                .iter()
                .map(|neighbour| image_bytes(&neighbour.image))
                .sum()
        };
        while neighbours.len() > NEIGHBOURS || bytes(&neighbours) > budget {
            neighbours.remove(0);
        }
        drop(neighbours);
        true
    }

    /// The decoded neighbour for `path`, taken out, when the file is still the one that was decoded. A neighbour
    /// of a file that changed is let go.
    fn take_neighbour(&self, path: &Path, stamp: FileStamp) -> Option<Arc<DecodedImage>> {
        let mut neighbours = lock(&self.inner.neighbours);
        let index = neighbours.iter().position(|neighbour| neighbour.path == path)?;
        let neighbour = neighbours.remove(index);
        drop(neighbours);
        (neighbour.stamp == stamp).then_some(neighbour.image)
    }

    /// Plans the decode ahead of `path`, the photo the session will show next. `None` when there is nothing to do:
    /// the photo is the current one, is already kept or is already being decoded ahead, or the current image is
    /// too large for its neighbours to be kept, so that none is decoded for nothing. Cheap: call it on the UI
    /// thread, and run the answer off it.
    #[must_use]
    pub fn plan_prefetch(&self, path: &Path) -> Option<Prefetch> {
        let budget = self.inner.neighbour_budget.load(Ordering::Acquire);
        let fits = lock(&self.inner.current).as_ref().is_some_and(|current| {
            !current.preview && current.path != path && image_bytes(&current.image) <= budget
        });
        let kept = lock(&self.inner.neighbours)
            .iter()
            .any(|neighbour| neighbour.path == path);
        let mut running = lock(&self.inner.ahead);
        if !fits || kept || running.iter().any(|ahead| ahead.path == path) {
            return None;
        }
        let ahead = Arc::new(Ahead {
            path: path.to_owned(),
            done: Mutex::new(false),
            finished: Condvar::new(),
            cancellation: Cancellation::default(),
        });
        running.push(Arc::clone(&ahead));
        drop(running);
        Some(Prefetch {
            service: self.clone(),
            ahead,
        })
    }

    /// Waits for the decode ahead of `path`, if one is running, and answers whether it waited. **Blocks.**
    fn wait_for_prefetch(&self, path: &Path) -> bool {
        let running = lock(&self.inner.ahead)
            .iter()
            .find(|ahead| ahead.path == path)
            .map(Arc::clone);
        let Some(ahead) = running else {
            return false;
        };
        let mut done = lock(&ahead.done);
        while !*done {
            done = ahead.finished.wait(done).unwrap_or_else(PoisonError::into_inner);
        }
        drop(done);
        true
    }

    /// Notes that the preview of `image` is still to write, when the service has a preview cache.
    fn remember_unsaved(&self, path: &Path, lookup: Option<Lookup>, image: &Arc<DecodedImage>) {
        if !matches!(*lock(&self.inner.previews), Previews::Off) {
            lock(&self.inner.unsaved).push(Unsaved {
                path: path.to_owned(),
                lookup,
                image: Arc::clone(image),
            });
        }
    }

    /// Looks the preview of `path` up in the cache. **Blocks** while it reads the file: call it off the UI thread,
    /// beside [`Self::decode`]. A hit becomes the current image and is answered, unless `ticket` was superseded
    /// or its full image has already arrived.
    #[must_use]
    pub fn preview(&self, ticket: Ticket, path: &Path) -> Option<ImageInfo> {
        let (cache, max_edge) = self.previews()?;
        let (key, stamp) = self.identify_cached(path, max_edge)?;
        let found = cache.get(&key).unwrap_or_else(|error| {
            tracing::warn!(target: "images", %error, "the preview cache cannot be read");
            None
        });
        if self.is_latest(ticket) {
            let lookup = Lookup {
                key,
                stamp,
                hit: found.is_some(),
            };
            *lock(&self.inner.lookup) = Some((ticket, lookup));
        }
        let image = found?;
        let info = ImageInfo::of(file_name(path), &image);
        let mut current = lock(&self.inner.current);
        let full_arrived = current
            .as_ref()
            .is_some_and(|current| current.ticket == ticket && !current.preview);
        if full_arrived || !self.is_latest(ticket) {
            return None;
        }
        // The image a preview replaces is a neighbour like any other: the photo was just left.
        let replaced = current.replace(Current {
            ticket,
            image: Arc::new(image),
            preview: true,
            path: path.to_owned(),
            stamp: None,
        });
        drop(current);
        if let Some(replaced) = replaced.filter(|replaced| !replaced.preview && replaced.path != path) {
            self.keep(&replaced.path, replaced.stamp, replaced.image);
        }
        tracing::info!(target: "images", width = info.width, height = info.height, "preview read from the cache");
        Some(info)
    }

    /// Writes the previews of the images decoded since the last call, and answers how many were written.
    /// **Blocks**: call it off the UI thread, once the decoded image is shown. A file that changed while it was
    /// decoded is skipped, so that a key never names another file's pixels.
    pub fn store_previews(&self) -> usize {
        let unsaved = std::mem::take(&mut *lock(&self.inner.unsaved));
        if unsaved.is_empty() {
            return 0;
        }
        let Some((cache, max_edge)) = self.previews() else {
            return 0;
        };
        let mut written = 0;
        for Unsaved { path, lookup, image } in unsaved {
            let known = lookup.map(|lookup| (lookup.key, lookup.stamp));
            let Some((key, stamp)) = known.or_else(|| self.identify_cached(&path, max_edge)) else {
                continue;
            };
            if FileStamp::of(&path) != Some(stamp) {
                tracing::info!(target: "images", "the file changed while it was decoded: no preview is stored");
                continue;
            }
            if cache.contains(&key) {
                continue;
            }
            match cache.put(&key, &image) {
                Ok(Stored::Written(bytes)) => {
                    written += 1;
                    tracing::info!(target: "images", bytes, "preview stored");
                }
                Ok(Stored::Present) => {}
                Ok(Stored::TooLarge(bytes)) => {
                    tracing::warn!(target: "images", bytes, "the preview alone exceeds the cache budget");
                }
                Err(error) => {
                    tracing::warn!(target: "images", %error, "the preview cannot be stored");
                }
            }
        }
        written
    }

    /// The latest request's pixels, for the viewport host (lot A3). Never for the chrome.
    #[must_use]
    pub fn current_image(&self) -> Option<Arc<DecodedImage>> {
        self.current().map(|current| current.image)
    }

    /// The latest request's pixels with the request they answer, for the viewport host. Never for the chrome.
    #[must_use]
    pub fn current(&self) -> Option<CurrentImage> {
        lock(&self.inner.current)
            .as_ref()
            .filter(|current| self.is_latest(current.ticket))
            .map(|current| CurrentImage {
                request: current.ticket,
                image: Arc::clone(&current.image),
                preview: current.preview,
            })
    }

    /// Whether [`Self::current_image`] is the cached preview, still waiting for the full image.
    #[must_use]
    pub fn shows_preview(&self) -> bool {
        lock(&self.inner.current)
            .as_ref()
            .is_some_and(|current| self.is_latest(current.ticket) && current.preview)
    }

    /// The bytes the preview cache takes on disk, or `None` while it is not open.
    #[must_use]
    pub fn preview_bytes(&self) -> Option<u64> {
        match &*lock(&self.inner.previews) {
            Previews::Open(cache, _) => Some(cache.used_bytes()),
            Previews::Off | Previews::Closed(_) => None,
        }
    }

    /// The preview cache and its maximum edge, opened on the first call. A cache that cannot open is turned off.
    fn previews(&self) -> Option<(Arc<PreviewCache>, u32)> {
        let mut slot = lock(&self.inner.previews);
        if let Previews::Closed(options) = &*slot {
            *slot = match PreviewCache::open(&options.root, options.budget) {
                Ok(cache) => Previews::Open(Arc::new(cache), options.max_edge),
                Err(error) => {
                    tracing::warn!(target: "images", %error, "the preview cache cannot open: images decode without it");
                    Previews::Off
                }
            };
        }
        match &*slot {
            Previews::Open(cache, max_edge) => Some((Arc::clone(cache), *max_edge)),
            Previews::Off | Previews::Closed(_) => None,
        }
    }

    /// How many decodes this service has asked of its worker: a photo taken from the decoded neighbours is not
    /// one.
    #[must_use]
    pub fn decodes(&self) -> u64 {
        self.inner.decodes.load(Ordering::Acquire)
    }

    /// Whether a decode ahead is running.
    #[must_use]
    pub fn prefetching(&self) -> bool {
        !lock(&self.inner.ahead).is_empty()
    }

    /// The bytes the decoded neighbours take in memory, beside the current image.
    #[must_use]
    pub fn neighbour_bytes(&self) -> u64 {
        lock(&self.inner.neighbours)
            .iter()
            .map(|neighbour| image_bytes(&neighbour.image))
            .sum()
    }

    /// How many workers this service has started.
    #[must_use]
    pub fn launches(&self) -> u64 {
        self.inner.launches.load(Ordering::Acquire)
    }

    /// Resolves `(PreviewKey, FileStamp)` using the in-memory stamp index first, avoiding full-file BLAKE3
    /// hashing when `(len, modified)` is unchanged since the last lookup.
    fn identify_cached(&self, path: &Path, max_edge: u32) -> Option<(PreviewKey, FileStamp)> {
        let stamp = FileStamp::of(path)?;
        let cache_key = (path.to_path_buf(), max_edge);
        if let Some(&(cached_stamp, key)) = lock(&self.inner.key_index).get(&cache_key)
            && cached_stamp == stamp
        {
            return Some((key, stamp));
        }
        let (key, hashed_stamp) = identify(path, max_edge)?;
        if FileStamp::of(path) == Some(hashed_stamp) {
            let mut index = lock(&self.inner.key_index);
            if index.len() >= MAX_KEY_INDEX_ENTRIES && !index.contains_key(&cache_key) {
                index.clear();
            }
            index.insert(cache_key, (hashed_stamp, key));
        }
        Some((key, hashed_stamp))
    }

    /// The running worker's session, if one runs. Tests use it to find leaked regions.
    #[must_use]
    pub fn session(&self) -> Option<u64> {
        lock(&self.inner.client)
            .as_ref()
            .filter(|client| client.is_alive())
            .map(|client| client.session())
    }

    /// The running worker, or a new one when there is none or it died. One launch per call.
    fn client(&self) -> Result<Arc<DecodeClient>, ViewerError> {
        let mut slot = lock(&self.inner.client);
        if let Some(client) = slot.as_ref().filter(|client| client.is_alive()) {
            return Ok(Arc::clone(client));
        }
        // Drop a dead worker before its successor starts: dropping removes the session file the new one writes.
        let previous = slot.take();
        let stopped = previous.as_ref().is_some_and(|client| client.was_stopped());
        let relaunch = previous.is_some();
        drop(previous);
        let launch = self.inner.launches.fetch_add(1, Ordering::AcqRel);
        let started = (self.inner.launcher)(launch).and_then(DecodeClient::spawn);
        match started {
            Ok(client) => {
                if stopped {
                    tracing::info!(target: "images", launch, "decode worker replaced after it was stopped");
                } else if relaunch {
                    tracing::warn!(target: "images", launch, "decode worker relaunched after it died");
                } else {
                    tracing::info!(target: "images", "decode worker started");
                }
                let client = Arc::new(client);
                *slot = Some(Arc::clone(&client));
                drop(slot);
                Ok(client)
            }
            Err(error) => {
                drop(slot);
                let error = ViewerError::WorkerUnavailable(error);
                let causes = crate::error::causes(&error);
                tracing::error!(target: "images", %error, %causes, relaunch, "decode worker unavailable");
                Err(error)
            }
        }
    }
}

/// The cache key of the file at `path`, and the file as it was just before it was read. `None` when the file
/// cannot be read: the worker then says why.
fn identify(path: &Path, max_edge: u32) -> Option<(PreviewKey, FileStamp)> {
    let stamp = FileStamp::of(path)?;
    let mut reader = BufReader::new(File::open(path).ok()?);
    let key = PreviewKey::of_reader(&mut reader, max_edge).ok()?;
    Some((key, stamp))
}

/// The file's name without its folder, which never reaches the chrome or the log.
#[must_use]
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || "(sans nom)".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
