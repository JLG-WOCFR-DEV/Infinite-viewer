//! Infinite Viewer v2 preview entry point.

use std::time::Instant;

use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::identity::{APP_NAME, Paths};
use infinite_viewer_gpui::image_service::{ImageService, PreviewOptions};
use infinite_viewer_gpui::shell::{self, ShellOptions};
use infinite_viewer_gpui::{catalog, logging};
use ui_kit::theme;

/// Options that take a value, which is therefore not a path to open.
const VALUE_OPTIONS: [&str; 7] = [
    "--theme",
    "--dump-ax",
    "--dump-ax-focus",
    "--decode",
    "--measure-open",
    "--measure-browse",
    "--runs",
];

fn value_of<'a>(arguments: &'a [String], option: &str) -> Option<&'a String> {
    arguments
        .iter()
        .position(|argument| argument == option)
        .and_then(|index| arguments.get(index + 1))
}

/// The last argument, when it is a path: not an option, and not the value of the option before it.
fn positional(arguments: &[String]) -> Option<&String> {
    let last = arguments.last().filter(|argument| !argument.starts_with("--"))?;
    let before = arguments
        .len()
        .checked_sub(2)
        .and_then(|index| arguments.get(index));
    (!before.is_some_and(|option| VALUE_OPTIONS.contains(&option.as_str()))).then_some(last)
}

/// Opens `path` `runs` times, one after the other, then prints the time from each opening to its first pixels on
/// the GPU and quits. A failed opening ends the measure and is said in the output.
fn measure_openings(
    cx: &ui_kit::App,
    shell: ui_kit::Entity<infinite_viewer_gpui::shell::Shell>,
    path: std::path::PathBuf,
    runs: usize,
) {
    use infinite_viewer_gpui::image_service::ImageState;
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        let pause = |milliseconds| executor.timer(std::time::Duration::from_millis(milliseconds));
        // The first paint creates the layer, which the measure needs.
        pause(1500).await;
        let mut failure = None;
        for run in 0..runs {
            let path = path.clone();
            shell.update(cx, |shell, cx| shell.open_path(path, cx));
            loop {
                pause(2).await;
                let (measured, failed) = shell.read_with(cx, |shell, _| {
                    (
                        shell.open_timings().len() > run,
                        matches!(shell.image(), ImageState::Failed { .. }),
                    )
                });
                if measured {
                    break;
                }
                if failed {
                    failure = Some("the file could not be opened");
                    break;
                }
            }
            if failure.is_some() {
                break;
            }
            // Let the full image and its preview's write finish before the next opening.
            pause(400).await;
        }
        let timings = shell.read_with(cx, |shell, _| shell.open_timings().to_vec());
        println!(
            "{}",
            serde_json::json!({ "open_to_first_pixels_ms": timings, "error": failure })
        );
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Opens `folder` on its first photo, then goes to the next photo `runs` times, and prints the time from each
/// move to its first pixels on the GPU, then quits. Each move waits for the photo before it to be ready and for
/// the decode ahead, when there is one, to end: the time measured is the move's own.
fn measure_browsing(
    cx: &ui_kit::App,
    shell: ui_kit::Entity<infinite_viewer_gpui::shell::Shell>,
    images: ImageService,
    folder: std::path::PathBuf,
    runs: usize,
) {
    use infinite_viewer_gpui::image_service::ImageState;
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        let pause = |milliseconds| executor.timer(std::time::Duration::from_millis(milliseconds));
        // The first paint creates the layer, which the measure needs.
        pause(1500).await;
        shell.update(cx, |shell, cx| shell.open_path(folder, cx));
        let mut failure = None;
        // The opening is move 0; it is left out of the answer.
        for shown in 0..=runs {
            loop {
                pause(2).await;
                let (measured, ready, failed) = shell.read_with(cx, |shell, _| {
                    (
                        shell.open_timings().len() > shown,
                        matches!(shell.image(), ImageState::Ready(_)),
                        matches!(shell.image(), ImageState::Failed { .. }),
                    )
                });
                if failed {
                    failure = Some("a photo could not be opened");
                    break;
                }
                if measured && ready && !images.prefetching() {
                    break;
                }
            }
            if failure.is_some() || shown == runs {
                break;
            }
            // What a reader does between two photos: look at one.
            pause(300).await;
            let moved = shell.update(cx, |shell, cx| {
                let before = shell.position_label();
                shell.go(viewer_session::NavigateCommand::Next, cx);
                shell.position_label() != before
            });
            if !moved {
                failure = Some("the folder holds fewer photos than the moves asked for");
                break;
            }
        }
        let timings = shell.read_with(cx, |shell, _| shell.open_timings().to_vec());
        println!(
            "{}",
            serde_json::json!({
                "move_to_first_pixels_ms": timings.get(1..).unwrap_or_default(),
                "opening_ms": timings.first(),
                "decodes": images.decodes(),
                "error": failure,
            })
        );
        cx.update(|cx| cx.quit());
    })
    .detach();
}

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
    // A file or a folder to open: the last argument when it is not an option nor an option's value, or
    // `--decode <file>`, the spelling of lot A1.
    let open = arguments
        .iter()
        .position(|argument| argument == "--decode")
        .and_then(|index| arguments.get(index + 1))
        .or_else(|| positional(&arguments))
        .map(|file| std::path::absolute(file).unwrap_or_else(|_| file.into()));
    // `--measure-open <file> [--runs N]`: open the file N times, print the time from each opening to its first
    // pixels on the GPU as JSON, then quit. `--no-preview-cache` measures the decode every time.
    let measure_open = value_of(&arguments, "--measure-open")
        .map(|file| std::path::absolute(file).unwrap_or_else(|_| file.into()));
    let runs = value_of(&arguments, "--runs")
        .and_then(|runs| runs.parse::<usize>().ok())
        .unwrap_or(10);
    let preview_cache = !arguments.iter().any(|argument| argument == "--no-preview-cache");
    // `--measure-browse <folder> [--runs N]`: open the folder, go to the next photo N times, print the time from
    // each move to its first pixels as JSON, then quit. `--no-prefetch` keeps no decoded neighbour and decodes
    // nothing ahead; `--measure-open` implies it, since it measures the decode.
    let measure_browse = value_of(&arguments, "--measure-browse")
        .map(|folder| std::path::absolute(folder).unwrap_or_else(|_| folder.into()));
    let prefetch = measure_open.is_none() && !arguments.iter().any(|argument| argument == "--no-prefetch");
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
        let images = match paths.as_ref().filter(|_| preview_cache) {
            Some(paths) => images.with_previews(PreviewOptions::at(&paths.previews)),
            None => images,
        };
        let images = if prefetch {
            images
        } else {
            images.with_neighbour_budget(0)
        };
        let measured_images = images.clone();
        let options = ShellOptions {
            native_viewport: true,
            paths,
            startup_problem,
            images: Some(images),
        };
        let Some((window, shell)) = shell::open(cx, options) else {
            return;
        };
        if let Some(path) = open.clone() {
            shell.update(cx, |shell, cx| shell.open_path(path, cx));
        }
        if let Some(path) = measure_open.clone() {
            measure_openings(cx, shell.clone(), path, runs);
        }
        if let Some(folder) = measure_browse.clone() {
            measure_browsing(cx, shell.clone(), measured_images, folder, runs);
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
