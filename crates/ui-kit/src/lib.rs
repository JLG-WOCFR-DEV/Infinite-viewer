//! v2 chrome kit (ADR 0035).
//!
//! Chrome code imports this crate, never `gpui_kit` or `gpui_component` directly (AGENTS.md, v2). It owns:
//!
//! - the Quiet Gallery themes ([`theme`]);
//! - accessible text ([`text`], [`text_with_id`]) and controls that require a name ([`button`], [`icon_button`],
//!   [`toggle_button`], [`text_field`], [`switch`], [`slider`]);
//! - the accessible table ([`Table`]);
//! - menus ([`install_menus`], [`MenuBar`]), context menus ([`with_context_menu`]) and popovers
//!   ([`popover_options`]);
//! - modal dialogs ([`open_message_dialog`], [`open_confirm_dialog`], [`open_prompt_dialog`]) and the command
//!   palette ([`open_command_palette`]);
//! - window creation, including the window that hosts the native viewport layer.

mod context_menu;
mod controls;
mod dialog;
mod field;
mod form;
mod menus;
pub mod palette;
mod popover;
mod table;
mod text;
pub mod theme;

pub use context_menu::{MenuEntry, with_context_menu};
pub use controls::{Button, ButtonStyle, button, icon_button, toggle_button};
pub use dialog::{
    ConfirmDialog, DIALOG_ID, PromptDialog, close_dialog, has_dialog, open_confirm_dialog,
    open_message_dialog, open_prompt_dialog,
};
pub use field::{TextField, TextFieldEvent, TextFieldState, text_field};
pub use form::{SliderModel, Switch, slider, switch};
pub use menus::{MenuBar, install_menus, menu_bar, menu_bar_for_tests};
pub use palette::{PaletteEntry, open_command_palette};
pub use popover::{anchored_origin, open_popover, popover_options};
pub use table::{
    KEY_CONTEXT as TABLE_KEY_CONTEXT, SelectFirst, SelectLast, SelectNext, SelectPageDown, SelectPageUp,
    SelectPrevious, Table, TableColumn, TableEvent, TableSource,
};
pub use text::{decorative_text, text, text_with_id};

/// GPUI's element traits (`Styled`, `ParentElement`, `InteractiveElement`, `FluentBuilder`, ...).
pub mod prelude {
    pub use gpui_kit::prelude::*;
}

/// Declares unit actions, as GPUI's `actions!`. Its derive expands to `gpui::` paths: bring [`gpui`] into scope
/// next to it (`use ui_kit::gpui;`).
pub use gpui_kit::actions;
/// The path the GPUI derive and test macros expand to.
pub use gpui_kit::gpui;

pub use gpui_kit::{
    Action, AnyElement, AnyWindowHandle, App, AppContext, Application, AsyncApp, Bounds, ClickEvent, Context,
    Div, ElementId, Entity, EventEmitter, FocusHandle, Focusable, Hsla, IntoElement, KeyBinding,
    KeyDownEvent, KeyUpEvent, Keystroke, Menu, MenuItem, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PinchEvent, Pixels, Point, Render, Role, ScrollWheelEvent, SharedString,
    Size, Stateful, Styled, Subscription, Text, TitlebarOptions, WeakEntity, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, WindowVisibility,
    canvas, div, point, px, relative, rgb, rgba, size, transparent_black,
};

/// Registers an element for headless test queries; inert without the `test-support` feature.
pub use gpui_kit::TestSupportExt;

/// Headless UI testing for crates built on ui-kit: run tests with `#[ui_kit::testing::test]` and keep `gpui` in
/// scope (`use ui_kit::gpui;`), which the test macro expands to.
#[cfg(feature = "test-support")]
pub mod testing {
    pub use gpui_kit::test::*;
    pub use gpui_kit::{TestAppContext, test};
}

/// Objective-C classes of GPUI's macOS windows: the main window and the panels popovers use.
///
/// They come from `gpui-pre-macos` (`build_classes`). Platform helpers that patch window behaviour take them from
/// here, so no other crate names GPUI internals.
pub const NATIVE_WINDOW_CLASSES: &[&str] = &["GPUIWindow", "GPUIPanel"];

/// Creates the platform application with the bundled default assets.
#[must_use]
pub fn application() -> Application {
    gpui_kit::application().with_assets(gpui_kit::assets::Assets)
}

/// Initialises GPUI Base and GPUI Component, installs Quiet Gallery in `mode` and the table key bindings. Call
/// once, before opening any window.
///
/// # Errors
///
/// Returns an error when the bundled theme cannot be loaded.
pub fn init(mode: theme::Mode, cx: &mut App) -> anyhow::Result<()> {
    gpui_kit::init(cx);
    theme::install(mode, cx)?;
    cx.bind_keys(table::key_bindings());
    Ok(())
}

/// Opens a window whose root is the GPUI Base `Root`, which popovers, dialogs and notifications need.
///
/// # Errors
///
/// Returns the platform error when the window cannot be created.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<(AnyWindowHandle, Entity<V>)> {
    gpui_kit::open_window(options, cx, build)
}

/// Opens a window that hosts the native viewport layer below its content (ADR 0035).
///
/// The window background is transparent and the `Root` paints no theme background, so every region the view
/// leaves unpainted shows the viewport layer. The chrome must paint its own panel backgrounds.
///
/// # Errors
///
/// Returns the platform error when the window cannot be created.
pub fn open_viewport_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<(AnyWindowHandle, Entity<V>)> {
    let options = WindowOptions {
        window_background: WindowBackgroundAppearance::Transparent,
        ..options
    };
    let mut content = None;
    let window = cx.open_window(options, |window, cx| {
        let view = build(window, cx);
        content = Some(view.clone());
        // The Root's own style applies after GPUI Component's theme background, so it can clear it.
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx).bg(transparent_black()))
    })?;
    let view = content.ok_or_else(|| anyhow::anyhow!("the window was opened without building its view"))?;
    Ok((window.into(), view))
}
