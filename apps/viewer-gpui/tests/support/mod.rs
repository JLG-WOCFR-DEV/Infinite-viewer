//! Shared helpers for the headless shell tests.

#![allow(dead_code, reason = "each test binary uses a subset of the helpers")]
#![allow(clippy::panic, reason = "test helpers report setup failure by panicking")]

use std::path::{Path, PathBuf};

use base64::Engine as _;
use catalog_store::{AssetRecord, CatalogStore, CatalogStoreConfig, RootRecord};
use infinite_viewer_gpui::catalog::{CatalogSummary, SourceSummary};
use infinite_viewer_gpui::image_service::ImageService;
use infinite_viewer_gpui::shell::{Shell, ShellOptions};
use ui_kit::testing::{TestAppContext, TestWindowExt as _};
use ui_kit::theme::Mode;
use ui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Point, WindowBounds, WindowOptions, px, size,
};
use uuid::Uuid;

/// Initialises the app as `main` does (theme, key bindings, menus) and opens the shell without a native layer.
pub fn open_shell(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Shell>) {
    open_shell_with(cx, ShellOptions::default())
}

/// [`open_shell`] with `options`.
pub fn open_shell_with(cx: &mut TestAppContext, options: ShellOptions) -> (AnyWindowHandle, Entity<Shell>) {
    cx.update(|cx| {
        if let Err(error) = infinite_viewer_gpui::init(Mode::Light, cx) {
            panic!("init: {error}");
        }
        // Dialog entrances animate on wall-clock time; reduced motion shows their final layout at once.
        cx.set_reduce_motion(true);
    });
    let opened = cx.update(|cx| {
        let window_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(1200.0), px(780.0)),
            })),
            ..WindowOptions::default()
        };
        ui_kit::open_window(window_options, cx, |window, cx| {
            cx.new(|cx| Shell::new(window, cx, options))
        })
    });
    let (window, shell) = match opened {
        Ok(opened) => opened,
        Err(error) => panic!("open window: {error}"),
    };
    draw(cx, window);
    (window, shell)
}

/// Completes a frame so queries see the current state.
pub fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.run_until_parked();
    let drawn = cx.update_window(window, |_, window, cx| window.render_frame(cx));
    assert!(drawn.is_ok(), "the test window is gone");
}

/// A catalogue summary with three sources, one with accents.
pub fn summary() -> CatalogSummary {
    CatalogSummary {
        photos: 1294,
        sources: 3,
        recent_sources: vec![
            SourceSummary {
                name: "Été 2024".to_owned(),
                photos: 1204,
            },
            SourceSummary {
                name: "Studio".to_owned(),
                photos: 87,
            },
            SourceSummary {
                name: "Voyages".to_owned(),
                photos: 3,
            },
        ],
    }
}

/// A migrated catalogue owned by a "V1" that has since closed it: two sources and three assets. The library
/// folders sit below `marker`, so tests can check that the path never reaches a log or a message.
pub fn fixture_catalog(directory: &Path, marker: &str) -> PathBuf {
    let path = directory.join("catalog").join("infinite-viewer.sqlite3");
    let store = match CatalogStore::open(&CatalogStoreConfig::local_default(path.clone())) {
        Ok(store) => store,
        Err(error) => panic!("fixture catalogue: {error}"),
    };
    for (id, name) in [(1, "Voyages"), (2, "Studio")] {
        let root = RootRecord {
            id: Uuid::from_u128(id),
            path: directory.join(marker).join(name),
            volume_id: None,
            created_at: 1,
        };
        if let Err(error) = store.upsert_root(&root) {
            panic!("fixture root: {error}");
        }
    }
    for id in 10..13 {
        let asset = AssetRecord {
            id: Uuid::from_u128(id),
            content_hash: None,
            media_type: "image/jpeg".to_owned(),
            width: Some(4000),
            height: Some(3000),
            captured_at: None,
            rating: 0,
            favorite: false,
            label: None,
            missing: false,
            geometry_revision: 0,
            created_at: 1,
            updated_at: 1,
        };
        if let Err(error) = store.upsert_asset(&asset) {
            panic!("fixture asset: {error}");
        }
    }
    path
}

/// The real decode worker, built beside this test's executable. `cargo v2-test` builds it with `--all-features`, so
/// with its fault points (`decode-worker` feature `fault-injection`).
pub fn worker() -> PathBuf {
    let worker = std::env::current_exe()
        .ok()
        .and_then(|test| Some(test.parent()?.parent()?.to_path_buf()))
        .map(|directory| {
            directory.join(format!(
                "infinite-viewer-decode-worker{}",
                std::env::consts::EXE_SUFFIX
            ))
        });
    match worker {
        Some(worker) if worker.is_file() => worker,
        _ => panic!(
            "the decode worker is not built beside the tests: run `cargo v2-test`, or build \
             `infinite-viewer-decode-worker` with `--features fault-injection` first"
        ),
    }
}

/// An image service on the real worker, every launch with `arguments`.
pub fn service(arguments: &'static [&'static str]) -> ImageService {
    ImageService::new(move |_| {
        let mut options = media_transport::ClientOptions::new(worker());
        options.worker_arguments = arguments.iter().map(|&argument| argument.to_owned()).collect();
        Ok(options)
    })
}

/// An AVIF from the repository: 256 × 48, 10 bits, HLG.
pub const AVIF_NAME: &str = "ffmpeg-av1-hlg-10bit-420-256x48.avif";

/// Writes the [`AVIF_NAME`] fixture into `directory` and returns its path.
pub fn avif_fixture(directory: &Path) -> PathBuf {
    fixture(
        directory,
        AVIF_NAME,
        include_str!("../../../../tests/fixtures/ffmpeg-av1-hlg-10bit-420-256x48.avif.b64"),
    )
}

/// A JPEG with an ISO 21496-1 gain map from the repository: 192 × 256.
pub const GAIN_MAP_NAME: &str = "imageio-iso-gainmap-192x256.jpg";

/// Writes the [`GAIN_MAP_NAME`] fixture into `directory` and returns its path.
pub fn gain_map_fixture(directory: &Path) -> PathBuf {
    fixture(
        directory,
        GAIN_MAP_NAME,
        include_str!("../../../../tests/fixtures/imageio-iso-gainmap-192x256.jpg.b64"),
    )
}

fn fixture(directory: &Path, name: &str, encoded: &str) -> PathBuf {
    let bytes = match base64::engine::general_purpose::STANDARD
        .decode(encoded.split_whitespace().collect::<String>())
    {
        Ok(bytes) => bytes,
        Err(error) => panic!("fixture: {error}"),
    };
    let path = directory.join(name);
    if let Err(error) = std::fs::write(&path, bytes) {
        panic!("fixture: {error}");
    }
    path
}
