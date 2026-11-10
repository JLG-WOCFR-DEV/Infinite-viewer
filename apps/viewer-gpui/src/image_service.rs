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

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use decoded_image::DecodedImage;
use media_transport::{ClientOptions, DecodeClient, TransportError};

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
    current: Mutex<Option<(Ticket, Arc<DecodedImage>)>>,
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
            }),
        }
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
        if self.is_latest(ticket) {
            *lock(&self.inner.current) = Some((ticket, Arc::new(image)));
        }
        Ok(info)
    }

    /// The latest request's pixels, for the viewport host (lot A3). Never for the chrome.
    #[must_use]
    pub fn current_image(&self) -> Option<Arc<DecodedImage>> {
        lock(&self.inner.current)
            .as_ref()
            .filter(|(ticket, _)| self.is_latest(*ticket))
            .map(|(_, image)| Arc::clone(image))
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
