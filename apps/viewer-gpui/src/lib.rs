//! Infinite Viewer v2 preview (ADR 0035): a GPUI chrome built with `ui-kit` over the native HDR viewport layer,
//! calling the Rust core directly. Phase 1 skeleton (lot P1.6): chrome, menus, shortcuts, the catalogue read-only,
//! a rotating diagnostic log and typed errors. Lot A1: the image service, which starts the decode worker on the
//! first request.

#![recursion_limit = "256"]

#[cfg(feature = "autotest")]
pub mod autotest;
pub mod commands;
pub mod keymap;
pub mod logging;
pub mod menus;
pub mod shell;
pub mod viewport_host;
pub use viewer_controller::{
    canvas_index, canvas_store, catalog, error, identity, image_service, photo_session,
};

use ui_kit::App;
use ui_kit::theme::Mode;

use crate::error::ViewerError;

/// Registers the theme, the key bindings and the menus. `main` and the tests share it, so the tests exercise the
/// production bindings.
///
/// # Errors
///
/// Returns [`ViewerError::Chrome`] when the bundled theme cannot be loaded.
pub fn init(mode: Mode, cx: &mut App) -> Result<(), ViewerError> {
    ui_kit::init(mode, cx).map_err(|error| ViewerError::Chrome(error.into()))?;
    let bindings = keymap::key_bindings(cx);
    cx.bind_keys(bindings);
    menus::install(cx);
    Ok(())
}
