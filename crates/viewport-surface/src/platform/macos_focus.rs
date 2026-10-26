//! Routes the application's focused accessibility element to the content view (macOS).
//!
//! `VoiceOver` asks the application for its focused element; `AppKit` asks the key window, and the window's default
//! answer is the window itself, so `VoiceOver` announced the window whatever had keyboard focus (P1.9 focus walk).
//! The `AccessKit` adapter lives in the content view, which knows the focused node. `AccessKit` ships the fix for
//! windowing libraries that do not forward: an `accessibilityFocusedUIElement` on the window class that asks the
//! content view.

#![allow(
    unsafe_code,
    reason = "AccessKit's window focus forwarder patches NSWindow subclasses at run time"
)]

use std::sync::Once;

/// Adds the forwarder to each named `NSWindow` subclass, once per process. The caller (ui-kit) names the classes
/// GPUI declares. A class that does not exist is skipped.
pub fn forward_accessibility_focus(window_classes: &[&str]) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for name in window_classes {
            if objc2::runtime::AnyClass::get(&std::ffi::CString::new(*name).unwrap_or_default()).is_none() {
                tracing::warn!(
                    class = name,
                    "no such window class: accessibility focus not forwarded"
                );
                continue;
            }
            // SAFETY: the class exists and is an NSWindow subclass (the caller names GPUI's window and panel
            // classes); this crate is statically linked, so the added method's code is never unloaded; `ONCE`
            // adds it at most once, as `class_addMethod` refuses a second time.
            unsafe { accesskit_macos::add_focus_forwarder_to_window_class(name) };
        }
    });
}
