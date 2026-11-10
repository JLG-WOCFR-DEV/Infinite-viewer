//! Infinite Viewer v2 preview entry point.

use std::time::Instant;

use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::identity::{APP_NAME, Paths};
use infinite_viewer_gpui::image_service::{ImageService, PreviewOptions};
use infinite_viewer_gpui::shell::{self, ShellOptions};
use infinite_viewer_gpui::{catalog, logging};
use ui_kit::theme;

fn main() {
    let started = Instant::now();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    // `--measure-startup`: print the time from `main` to the window's first frame as JSON, then quit.
    let measure_startup = arguments.iter().any(|argument| argument == "--measure-startup");
    // `--theme light|dark`: ignore the system appearance (snapshots, screenshots).
    let forced_theme = arguments
        .iter()
        .position(|argument| argument == "--theme")
        .and_then(|index| arguments.get(index + 1))
        .and_then(|name| match name.as_str() {
            "light" => Some(theme::Mode::Light),
            "dark" => Some(theme::Mode::Dark),
            _ => None,
        });
    // `--dump-ax <file>`: write the window's NSAccessibility tree, then quit (macOS, `autotest` builds).
    #[cfg(all(feature = "autotest", target_os = "macos"))]
    let dump_ax = arguments
        .iter()
        .position(|argument| argument == "--dump-ax")
        .and_then(|index| arguments.get(index + 1))
        .map(std::path::PathBuf::from);
    // `--dump-ax-focus <file>`: walk the keyboard focus (⌘F, Tab, Shift-Tab) and record what `VoiceOver` announces.
    #[cfg(all(feature = "autotest", target_os = "macos"))]
    let dump_ax_focus = arguments
        .iter()
        .position(|argument| argument == "--dump-ax-focus")
        .and_then(|index| arguments.get(index + 1))
        .map(std::path::PathBuf::from);
    // `--decode <file>`: decode one file in the worker and show its state in the status bar (lot A1 diagnostic,
    // until the viewport shows images). It has no key binding.
    let decode = arguments
        .iter()
        .position(|argument| argument == "--decode")
        .and_then(|index| arguments.get(index + 1))
        .map(|file| std::path::absolute(file).unwrap_or_else(|_| file.into()));
    let paths = Paths::resolve(|name| std::env::var_os(name));
    let log_problem = logging::init(paths.as_ref().ok().map(|paths| paths.logs.as_path()));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting {APP_NAME}");
    let (paths, startup_problem) = match paths {
        Ok(paths) => (Some(paths), log_problem),
        Err(error) => (None, Some(error)),
    };
    // VoiceOver asks the application for the focused element; GPUI's windows answer with themselves unless the
    // question is forwarded to the content view, where AccessKit knows the focused node.
    viewport_surface::forward_accessibility_focus(ui_kit::NATIVE_WINDOW_CLASSES);
    ui_kit::application().run(move |cx| {
        if let Err(error) =
            infinite_viewer_gpui::init(forced_theme.unwrap_or_else(|| theme::system_mode(cx)), cx)
        {
            tracing::error!(%error, "cannot initialise the chrome");
            cx.quit();
            return;
        }
        let catalog_path = paths.as_ref().map(|paths| paths.catalog.clone());
        // The worker starts on the first request, not here: launching it would delay the first frame.
        let session_file = paths
            .as_ref()
            .map(|paths| paths.data.join("decode-worker.session"));
        // Nor does the preview cache open here: its directory is read on the first request.
        let images = ImageService::beside_executable(session_file);
        let images = match paths.as_ref() {
            Some(paths) => images.with_previews(PreviewOptions::at(&paths.previews)),
            None => images,
        };
        let options = ShellOptions {
            native_viewport: true,
            paths,
            startup_problem,
            images: Some(images),
        };
        let Some((window, shell)) = shell::open(cx, options) else {
            return;
        };
        if let Some(path) = decode.clone() {
            shell.update(cx, |shell, cx| shell.open_image(path, cx));
        }
        if measure_startup {
            let _ = window.update(cx, |_, window, _| {
                window.on_next_frame(move |_, cx| {
                    println!(
                        "{{\"first_frame_ms\": {:.2}}}",
                        started.elapsed().as_secs_f64() * 1000.0
                    );
                    cx.quit();
                });
            });
        }
        #[cfg(all(feature = "autotest", target_os = "macos"))]
        if let Some(path) = dump_ax.clone() {
            infinite_viewer_gpui::autotest::spawn_accessibility_dump(cx, shell.clone(), path);
        }
        #[cfg(all(feature = "autotest", target_os = "macos"))]
        if let Some(path) = dump_ax_focus.clone() {
            infinite_viewer_gpui::autotest::spawn_focus_walk(cx, window, shell.clone(), path);
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let read = cx.background_executor().spawn(async move {
            catalog_path.map_or(Err(ViewerError::NoDataDirectory), |path| {
                catalog::read_summary(&path)
            })
        });
        cx.spawn(async move |cx| {
            let result = read.await;
            shell.update(cx, |shell, cx| shell.set_catalog(result, cx));
        })
        .detach();
    });
}
