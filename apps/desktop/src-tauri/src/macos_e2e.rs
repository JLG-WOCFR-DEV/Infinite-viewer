#![allow(
    unsafe_code,
    reason = "the feature-gated macOS E2E presenter must retain Tauri's borrowed NSWindow pointer"
)]

use objc2::{
    MainThreadMarker, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
    NSWindow, NSWindowCollectionBehavior, NSWindowOcclusionState,
};
use tauri::WebviewWindow;

use crate::ViewportE2eWindowState;

const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const QUIT_APPLICATION_EVENT: u32 = u32::from_be_bytes(*b"quit");

fn suppress_external_quit_events() -> Result<(), String> {
    let manager_class = AnyClass::get(c"NSAppleEventManager")
        .ok_or_else(|| "NSAppleEventManager is unavailable".to_owned())?;
    // SAFETY: NSAppleEventManager is a process singleton and both selectors are stable Foundation
    // APIs. This E2E-only hook runs on the main thread before the WebDriver starts interacting with
    // the native window.
    let manager: Retained<AnyObject> = unsafe { msg_send![manager_class, sharedAppleEventManager] };
    unsafe {
        let _: () = msg_send![
            &manager,
            removeEventHandlerForEventClass: CORE_EVENT_CLASS,
            andEventID: QUIT_APPLICATION_EVENT
        ];
    }
    Ok(())
}

fn native_window(window: &WebviewWindow) -> Result<Retained<NSWindow>, String> {
    let raw_window = window
        .ns_window()
        .map_err(|error| format!("failed to access the macOS E2E window: {error}"))?
        .cast::<NSWindow>();
    // SAFETY: Tauri owns a live NSWindow for the duration of this main-thread callback. Retaining it
    // prevents the borrowed pointer from becoming invalid while the AppKit presentation calls run.
    unsafe { Retained::retain(raw_window) }.ok_or_else(|| "Tauri returned a null macOS E2E window".to_owned())
}

pub fn present_window(window: &WebviewWindow) -> Result<bool, String> {
    let main_thread = MainThreadMarker::new()
        .ok_or_else(|| "macOS E2E presentation must run on the main thread".to_owned())?;
    suppress_external_quit_events()?;
    let native_window = native_window(window)?;
    let application = NSApplication::sharedApplication(main_thread);

    application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    application.unhide(None);
    application.activate();
    let running_application = NSRunningApplication::currentApplication();
    let _activation_requested =
        running_application.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    let behavior = native_window.collectionBehavior()
        | NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary;
    native_window.setCollectionBehavior(behavior);
    native_window.setCanHide(false);
    native_window.setHidesOnDeactivate(false);
    native_window.displayIfNeeded();
    native_window.makeMainWindow();
    native_window.makeKeyWindow();
    native_window.makeKeyAndOrderFront(None);
    #[allow(deprecated, reason = "required to activate an unbundled Cargo E2E executable")]
    application.activateIgnoringOtherApps(true);
    native_window.orderFrontRegardless();
    native_window.displayIfNeeded();
    Ok(native_window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible))
}

pub fn window_is_visible(window: &WebviewWindow) -> Result<bool, String> {
    let _main_thread = MainThreadMarker::new()
        .ok_or_else(|| "macOS E2E occlusion checks must run on the main thread".to_owned())?;
    Ok(native_window(window)?
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible))
}

pub fn window_state(window: &WebviewWindow) -> Result<ViewportE2eWindowState, String> {
    let main_thread = MainThreadMarker::new()
        .ok_or_else(|| "macOS E2E window-state checks must run on the main thread".to_owned())?;
    let native_window = native_window(window)?;
    let application = NSApplication::sharedApplication(main_thread);
    let frame = native_window.frame();
    let occlusion_state = native_window.occlusionState();
    Ok(ViewportE2eWindowState {
        application_active: application.isActive(),
        application_hidden: application.isHidden(),
        activation_policy: application.activationPolicy().0,
        window_visible: native_window.isVisible(),
        window_key: native_window.isKeyWindow(),
        window_main: native_window.isMainWindow(),
        window_on_active_space: native_window.isOnActiveSpace(),
        window_can_become_key: native_window.canBecomeKeyWindow(),
        window_can_become_main: native_window.canBecomeMainWindow(),
        occlusion_visible: occlusion_state.contains(NSWindowOcclusionState::Visible),
        occlusion_state: occlusion_state.0,
        window_level: native_window.level(),
        window_number: native_window.windowNumber(),
        alpha_value: native_window.alphaValue(),
        frame_x: frame.origin.x,
        frame_y: frame.origin.y,
        frame_width: frame.size.width,
        frame_height: frame.size.height,
    })
}
