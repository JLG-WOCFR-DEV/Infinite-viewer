//! Application menus. `cx.set_menus` fills the native menu bar on macOS but only stores the menus on Windows and
//! Linux, which have no native bar for GPUI: there, the chrome places [`MenuBar`], drawn in the window and reachable
//! with F10 / Alt (phase 0 chrome spike, check C2).

use gpui_kit::component::GlobalState;
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::{AnyElement, App, Entity, IntoElement, Menu};

/// Installs the application menus. `build` is called twice: once for the platform, once for the in-window bar.
pub fn install_menus(cx: &mut App, build: impl Fn() -> Vec<Menu>) {
    cx.set_menus(build());
    GlobalState::global_mut(cx).set_app_menus(build().into_iter().map(Menu::owned).collect());
}

/// The in-window menu bar for platforms without a native one.
#[derive(Clone)]
pub struct MenuBar {
    bar: Entity<AppMenuBar>,
}

/// The in-window menu bar, or `None` on macOS, where the native bar shows the menus.
#[must_use]
pub fn menu_bar(cx: &mut App) -> Option<MenuBar> {
    if cfg!(target_os = "macos") {
        None
    } else {
        Some(MenuBar {
            bar: AppMenuBar::new(cx),
        })
    }
}

/// Builds the in-window bar on every platform, for headless tests.
#[must_use]
pub fn menu_bar_for_tests(cx: &mut App) -> MenuBar {
    MenuBar {
        bar: AppMenuBar::new(cx),
    }
}

impl IntoElement for MenuBar {
    type Element = AnyElement;

    fn into_element(self) -> Self::Element {
        self.bar.into_any_element()
    }
}
