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

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use decoded_image::DecodedImage;
use media_transport::{ClientOptions, DecodeClient, TransportError};
use preview_cache::{DEFAULT_BUDGET_BYTES, DEFAULT_MAX_EDGE, PreviewCache, PreviewKey, Stored};

use crate::catalog::group_digits;
use crate::error::ViewerError;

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
}

/// The image the viewport host shows.
struct Current {
    ticket: Ticket,
    image: Arc<DecodedImage>,
    /// Whether this is the cached preview, shown until the full image arrives.
    preview: bool,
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
            }),
        }
    }

    /// The same service with a preview cache. Nothing is opened or read until the first request.
    #[must_use]
    pub fn with_previews(self, options: PreviewOptions) -> Self {
        *lock(&self.inner.previews) = Previews::Closed(options);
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
        let client = self.client()?;
        let decoded = client.decode(path);
        let image = decoded.map_err(|error| {
            let error = ViewerError::from_decode(error, client.is_alive());
            let causes = crate::error::causes(&error);
            tracing::warn!(target: "images", %error, %causes, "decode failed");
            error
        })?;
        let info = ImageInfo::of(file_name(path), &image);
        tracing::info!(
            target: "images",
            width = info.width,
            height = info.height,
            codec = %info.codec,
            bits = info.bits_per_sample,
            "image decoded"
        );
        let image = Arc::new(image);
        if self.is_latest(ticket) {
            *lock(&self.inner.current) = Some(Current {
                ticket,
                image: Arc::clone(&image),
                preview: false,
            });
        }
        let lookup = lock(&self.inner.lookup)
            .take_if(|(asked, _)| *asked == ticket)
            .map(|(_, lookup)| lookup);
        let cached = lookup.is_some_and(|lookup| lookup.hit);
        if !cached && !matches!(*lock(&self.inner.previews), Previews::Off) {
            lock(&self.inner.unsaved).push(Unsaved {
                path: path.to_owned(),
                lookup,
                image,
            });
        }
        Ok(info)
    }

    /// Looks the preview of `path` up in the cache. **Blocks** while it reads the file: call it off the UI thread,
    /// beside [`Self::decode`]. A hit becomes the current image and is answered, unless `ticket` was superseded
    /// or its full image has already arrived.
    #[must_use]
    pub fn preview(&self, ticket: Ticket, path: &Path) -> Option<ImageInfo> {
        let (cache, max_edge) = self.previews()?;
        let (key, stamp) = identify(path, max_edge)?;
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
        *current = Some(Current {
            ticket,
            image: Arc::new(image),
            preview: true,
        });
        drop(current);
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
            let Some((key, stamp)) = known.or_else(|| identify(&path, max_edge)) else {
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

    /// How many workers this service has started.
    #[must_use]
    pub fn launches(&self) -> u64 {
        self.inner.launches.load(Ordering::Acquire)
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
        let relaunch = slot.take().is_some();
        let launch = self.inner.launches.fetch_add(1, Ordering::AcqRel);
        let started = (self.inner.launcher)(launch).and_then(DecodeClient::spawn);
        match started {
            Ok(client) => {
                if relaunch {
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
