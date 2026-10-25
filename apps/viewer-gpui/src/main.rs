//! Infinite Viewer v2 preview entry point.

use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::identity::{APP_NAME, Paths};
use infinite_viewer_gpui::shell::{self, ShellOptions};
use infinite_viewer_gpui::{catalog, logging};
use ui_kit::theme;

fn main() {
    let paths = Paths::resolve(|name| std::env::var_os(name));
    let log_problem = logging::init(paths.as_ref().ok().map(|paths| paths.logs.as_path()));
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting {APP_NAME}");
    let (paths, startup_problem) = match paths {
        Ok(paths) => (Some(paths), log_problem),
        Err(error) => (None, Some(error)),
    };
    ui_kit::application().run(move |cx| {
        if let Err(error) = infinite_viewer_gpui::init(theme::system_mode(cx), cx) {
            tracing::error!(%error, "cannot initialise the chrome");
            cx.quit();
            return;
        }
        let catalog_path = paths.as_ref().map(|paths| paths.catalog.clone());
        let options = ShellOptions {
            native_viewport: true,
            paths,
            startup_problem,
        };
        let Some(shell) = shell::open(cx, options) else {
            return;
        };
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
