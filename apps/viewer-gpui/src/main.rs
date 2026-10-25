//! Infinite Viewer v2 entry point (ADR 0035). The window hosts the native viewport layer below its GPUI content;
//! lot P1.6 builds the real chrome around it.

#[cfg(feature = "autotest")]
mod autotest;
mod shell;
mod viewport_host;

fn main() {
    // P1.6 replaces this with the rotating log file under the v2 data directory.
    tracing_subscriber::fmt().with_writer(std::io::stderr).init();
    ui_kit::application().run(|cx| {
        if let Err(error) = ui_kit::init(ui_kit::theme::Mode::Dark, cx) {
            tracing::error!(%error, "cannot initialise the chrome");
            cx.quit();
            return;
        }
        shell::open(cx);
    });
}
