//! Sibling GDK child window that owns the wgpu swapchain above `WebKitGTK`.
//!
//! The parent `WebviewWindow` surface is covered by `WebKit`. Wrapping the `WebView` in a
//! `GtkOverlay` shrinks the chrome, so this overlay is a child `GdkWindow` of the toplevel,
//! sized from `ViewportSyncPayload.viewport` and raised above the `WebView`. Native pointer and
//! wheel input keep the viewport controller as the single camera authority.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    unsafe_code,
    reason = "GDK native handles are the only raw window boundary; widgets stay on the GTK thread and wgpu borrows the handles only while the overlay lives"
)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread_local;
use std::time::{Duration, Instant};

use gdk::{EventMask, ModifierType, ScrollDirection, WindowAttr, WindowType, WindowWindowClass};
use glib::ObjectExt;
use gtk::prelude::*;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    WaylandDisplayHandle, WaylandWindowHandle, WindowHandle, XlibDisplayHandle, XlibWindowHandle,
};
use tauri::WebviewWindow;
use tokio::sync::mpsc::Sender;
use viewport_engine::ViewportInputEvent;

pub type LinuxViewportInputSender = Sender<ViewportInputEvent>;

const WHEEL_PAN_LOGICAL_PX: f32 = 48.0;
const WHEEL_ZOOM_LOG2: f64 = 0.3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy)]
enum OverlayBackend {
    Xlib {
        window: u64,
        display: NonNull<c_void>,
        screen: i32,
    },
    Wayland {
        surface: NonNull<c_void>,
        display: NonNull<c_void>,
    },
}

// SAFETY: the pointers are GDK/Wayland objects that outlive the overlay; wgpu only reads them.
unsafe impl Send for OverlayBackend {}
unsafe impl Sync for OverlayBackend {}

pub struct LinuxViewportOverlay {
    window_id: usize,
    last_rect: OverlayRect,
    native: OverlayBackend,
}

pub struct OverlaySurfaceTarget {
    native: OverlayBackend,
}

struct OverlayInputState {
    sender: LinuxViewportInputSender,
    dpi_scale: f32,
    gdk_scale: i32,
    pointer_active: bool,
    last_pointer_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LogicalRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

thread_local! {
    static GDK_WINDOWS: RefCell<HashMap<usize, gdk::Window>> = RefCell::new(HashMap::new());
}

// SAFETY: the target only copies native surface integers/pointers. wgpu requires Send+Sync on
// WindowHandle; the live GDK window remains owned by the GTK thread.
unsafe impl Send for OverlaySurfaceTarget {}
unsafe impl Sync for OverlaySurfaceTarget {}
unsafe impl Send for LinuxViewportOverlay {}
unsafe impl Sync for LinuxViewportOverlay {}

impl LinuxViewportOverlay {
    pub fn create(
        window: &WebviewWindow,
        rect: OverlayRect,
        dpi_scale: f32,
        input_sender: LinuxViewportInputSender,
    ) -> Result<Self, String> {
        ensure_gdk_initialized();
        let gtk_window = window
            .gtk_window()
            .map_err(|error| format!("failed to read the Infinite Viewer GTK window: {error}"))?;
        if !gtk_window.is_realized() {
            gtk_window.realize();
        }
        let parent = gtk_window
            .window()
            .ok_or_else(|| "viewport overlay GTK window was not realized".to_owned())?;
        let logical = logical_rect(rect, parent.scale_factor());
        let overlay_surface = create_child_window(&parent, logical);
        let window_id = window_key(&overlay_surface);
        let native = native_backend(&overlay_surface)?;
        register_input_state(window_id, dpi_scale, parent.scale_factor(), input_sender);
        hook_gtk_window_input(&gtk_window);
        GDK_WINDOWS.with(|windows| {
            windows.borrow_mut().insert(window_id, overlay_surface);
        });
        Ok(Self {
            window_id,
            last_rect: rect,
            native,
        })
    }

    pub fn sync_rect(&mut self, rect: OverlayRect, dpi_scale: f32) -> Result<(), String> {
        update_input_scale(self.window_id, dpi_scale);
        if self.last_rect == rect {
            return Ok(());
        }
        let window_id = self.window_id;
        run_on_gtk_thread(move || apply_rect(window_id, rect))?;
        self.last_rect = rect;
        Ok(())
    }

    #[must_use]
    pub const fn surface_target(&self) -> OverlaySurfaceTarget {
        OverlaySurfaceTarget { native: self.native }
    }

    #[cfg(feature = "e2e")]
    #[allow(
        clippy::unnecessary_wraps,
        clippy::missing_const_for_fn,
        reason = "matches the Windows overlay client-extent contract used by E2E snapshots"
    )]
    pub const fn client_extent(&self) -> Result<(u32, u32), String> {
        Ok((
            u32_dimension(self.last_rect.width),
            u32_dimension(self.last_rect.height),
        ))
    }
}

impl Drop for LinuxViewportOverlay {
    fn drop(&mut self) {
        let window_id = self.window_id;
        unregister_input_state(window_id);
        let _ = run_on_gtk_thread(move || destroy_child_window(window_id));
    }
}

impl HasWindowHandle for OverlaySurfaceTarget {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = match self.native {
            OverlayBackend::Xlib { window, .. } => RawWindowHandle::Xlib(XlibWindowHandle::new(window)),
            OverlayBackend::Wayland { surface, .. } => {
                RawWindowHandle::Wayland(WaylandWindowHandle::new(surface))
            }
        };
        // SAFETY: native surface pointers remain valid for the overlay lifetime.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for OverlaySurfaceTarget {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = match self.native {
            OverlayBackend::Xlib { display, screen, .. } => {
                RawDisplayHandle::Xlib(XlibDisplayHandle::new(Some(display), screen))
            }
            OverlayBackend::Wayland { display, .. } => {
                RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display))
            }
        };
        // SAFETY: display pointers remain valid for the overlay lifetime.
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

fn ensure_gdk_initialized() {
    // SAFETY: Tauri already called gtk_init on the UI thread before overlay creation.
    unsafe {
        gdk::set_initialized();
    }
}

fn create_child_window(parent: &gdk::Window, logical: LogicalRect) -> gdk::Window {
    let gdk_window = gdk::Window::new(
        Some(parent),
        &WindowAttr {
            event_mask: EventMask::BUTTON_PRESS_MASK
                | EventMask::BUTTON_RELEASE_MASK
                | EventMask::POINTER_MOTION_MASK
                | EventMask::LEAVE_NOTIFY_MASK
                | EventMask::SCROLL_MASK
                | EventMask::SMOOTH_SCROLL_MASK,
            x: Some(logical.x),
            y: Some(logical.y),
            width: logical.width.max(1),
            height: logical.height.max(1),
            wclass: WindowWindowClass::InputOutput,
            window_type: WindowType::Child,
            ..WindowAttr::default()
        },
    );
    gdk_window.set_event_compression(false);
    gdk_window.show();
    gdk_window.raise();
    gdk_window.display().sync();
    gdk_window
}

fn apply_rect(window_id: usize, rect: OverlayRect) {
    GDK_WINDOWS.with(|windows| {
        if let Some(gdk_window) = windows.borrow().get(&window_id) {
            let gdk_scale = gdk_window.scale_factor();
            let logical = logical_rect(rect, gdk_scale);
            gdk_window.move_resize(logical.x, logical.y, logical.width.max(1), logical.height.max(1));
            gdk_window.raise();
            gdk_window.display().sync();
            update_input_gdk_scale(window_id, gdk_scale);
        }
    });
}

fn destroy_child_window(window_id: usize) {
    GDK_WINDOWS.with(|windows| {
        if let Some(gdk_window) = windows.borrow_mut().remove(&window_id) {
            gdk_window.hide();
            gdk_window.destroy();
        }
    });
}

fn native_backend(gdk_window: &gdk::Window) -> Result<OverlayBackend, String> {
    match overlay_window_backend(gdk_window.type_().name())? {
        OverlayWindowBackend::Xlib => x11_backend(gdk_window),
        OverlayWindowBackend::Wayland => wayland_backend(gdk_window, &gdk_window.display()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayWindowBackend {
    Xlib,
    Wayland,
}

fn overlay_window_backend(type_name: &str) -> Result<OverlayWindowBackend, String> {
    match type_name {
        "GdkX11Window" => Ok(OverlayWindowBackend::Xlib),
        "GdkWaylandWindow" => Ok(OverlayWindowBackend::Wayland),
        other => Err(format!(
            "viewport overlay requires an X11 or Wayland GDK window, got {other}"
        )),
    }
}

fn x11_backend(gdk_window: &gdk::Window) -> Result<OverlayBackend, String> {
    let x11 = gdk_window
        .clone()
        .downcast::<gdkx11::X11Window>()
        .map_err(|_| "viewport overlay X11 window downcast failed".to_owned())?;
    let xid = x11.xid();
    if xid == 0 {
        return Err("viewport overlay X11 window id was 0".to_owned());
    }
    let x11_display = gdk_window
        .display()
        .downcast::<gdkx11::X11Display>()
        .map_err(|_| "viewport overlay X11 display downcast failed".to_owned())?;
    let xdisplay = unsafe { gdkx11::ffi::gdk_x11_display_get_xdisplay(x11_display.as_ptr()) };
    let display = NonNull::new(xdisplay.cast::<c_void>())
        .ok_or_else(|| "viewport overlay X11 display handle was null".to_owned())?;
    let screen = gdk_window
        .screen()
        .downcast::<gdkx11::X11Screen>()
        .map_err(|_| "viewport overlay X11 screen downcast failed".to_owned())?
        .screen_number();
    Ok(OverlayBackend::Xlib {
        window: xid,
        display,
        screen,
    })
}

fn wayland_backend(gdk_window: &gdk::Window, display: &gdk::Display) -> Result<OverlayBackend, String> {
    let window_ptr = gdk_window.as_ptr().cast::<c_void>();
    let surface = NonNull::new(unsafe { gdk_wayland_window_get_wl_surface(window_ptr) })
        .ok_or_else(|| "viewport overlay Wayland surface handle was null".to_owned())?;
    let display_ptr = display.as_ptr().cast::<c_void>();
    let wl_display = NonNull::new(unsafe { gdk_wayland_display_get_wl_display(display_ptr) })
        .ok_or_else(|| "viewport overlay Wayland display handle was null".to_owned())?;
    Ok(OverlayBackend::Wayland {
        surface,
        display: wl_display,
    })
}

fn hook_gtk_window_input(gtk_window: &gtk::ApplicationWindow) {
    static HOOKED: AtomicBool = AtomicBool::new(false);
    if HOOKED.swap(true, Ordering::AcqRel) {
        return;
    }
    gtk_window.connect_button_press_event(|_, event| dispatch_button_press(event));
    gtk_window.connect_motion_notify_event(|_, event| dispatch_motion(event));
    gtk_window.connect_leave_notify_event(|_, event| dispatch_leave(event));
    gtk_window.connect_button_release_event(|_, event| dispatch_button_release(event));
    gtk_window.connect_scroll_event(|_, event| dispatch_scroll(event));
}

fn overlay_window_id(event_window: &gdk::Window) -> usize {
    event_window.as_ptr() as usize
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "input state must stay locked across pointer-active mutation and the matching send"
)]
fn dispatch_button_press(event: &gdk::EventButton) -> glib::Propagation {
    if event.button() != 1 && event.button() != 2 {
        return glib::Propagation::Proceed;
    }
    let Some(event_window) = event.window() else {
        return glib::Propagation::Proceed;
    };
    let window_id = overlay_window_id(&event_window);
    let mut states = lock_input_states();
    let Some(state) = states.get_mut(&window_id) else {
        return glib::Propagation::Proceed;
    };
    let [x, y] = event_logical_point(event.position(), state.dpi_scale, state.gdk_scale);
    state.pointer_active = true;
    state.last_pointer_at = Instant::now();
    let _sent = state.sender.try_send(ViewportInputEvent::PointerDown { x, y });
    glib::Propagation::Stop
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "input state must stay locked across pointer-active mutation and the matching send"
)]
fn dispatch_motion(event: &gdk::EventMotion) -> glib::Propagation {
    let Some(event_window) = event.window() else {
        return glib::Propagation::Proceed;
    };
    let window_id = overlay_window_id(&event_window);
    let mut states = lock_input_states();
    let Some(state) = states.get_mut(&window_id) else {
        return glib::Propagation::Proceed;
    };
    let [x, y] = event_logical_point(event.position(), state.dpi_scale, state.gdk_scale);
    if !state.pointer_active {
        // A mouse moving with no button held drives hover feedback only.
        let _sent = state.sender.try_send(ViewportInputEvent::PointerHover { x, y });
        return glib::Propagation::Proceed;
    }
    let now = Instant::now();
    let dt_ms =
        (now.saturating_duration_since(state.last_pointer_at).as_secs_f32() * 1_000.0).clamp(0.0, 50.0);
    state.last_pointer_at = now;
    let _sent = state
        .sender
        .try_send(ViewportInputEvent::PointerMove { x, y, dt_ms });
    glib::Propagation::Stop
}

fn dispatch_leave(event: &gdk::EventCrossing) -> glib::Propagation {
    let Some(event_window) = event.window() else {
        return glib::Propagation::Proceed;
    };
    let window_id = overlay_window_id(&event_window);
    let sender = lock_input_states()
        .get(&window_id)
        .filter(|state| !state.pointer_active)
        .map(|state| state.sender.clone());
    if let Some(sender) = sender {
        let _sent = sender.try_send(ViewportInputEvent::PointerLeave);
    }
    glib::Propagation::Proceed
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "input state must stay locked across pointer-active mutation and the matching send"
)]
fn dispatch_button_release(event: &gdk::EventButton) -> glib::Propagation {
    if event.button() != 1 && event.button() != 2 {
        return glib::Propagation::Proceed;
    }
    let Some(event_window) = event.window() else {
        return glib::Propagation::Proceed;
    };
    let window_id = overlay_window_id(&event_window);
    let mut states = lock_input_states();
    let Some(state) = states.get_mut(&window_id) else {
        return glib::Propagation::Proceed;
    };
    if !state.pointer_active {
        return glib::Propagation::Proceed;
    }
    state.pointer_active = false;
    let _sent = state.sender.try_send(ViewportInputEvent::PointerUp);
    glib::Propagation::Stop
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "input state must stay locked across scroll delta construction and the matching send"
)]
fn dispatch_scroll(event: &gdk::EventScroll) -> glib::Propagation {
    let Some(event_window) = event.window() else {
        return glib::Propagation::Proceed;
    };
    let window_id = overlay_window_id(&event_window);
    let states = lock_input_states();
    let Some(state) = states.get(&window_id) else {
        return glib::Propagation::Proceed;
    };
    let [x, y] = event_logical_point(event.position(), state.dpi_scale, state.gdk_scale);
    let control = event.state().contains(ModifierType::CONTROL_MASK);
    let (delta_x, delta_y) = scroll_delta(event);
    let event = if control {
        ViewportInputEvent::Zoom {
            x,
            y,
            delta_log2: f64::from(-delta_y) * WHEEL_ZOOM_LOG2,
        }
    } else {
        ViewportInputEvent::ScrollPan {
            delta_x: delta_x * WHEEL_PAN_LOGICAL_PX,
            delta_y: delta_y * WHEEL_PAN_LOGICAL_PX,
        }
    };
    let _sent = state.sender.try_send(event);
    glib::Propagation::Stop
}

fn scroll_delta(event: &gdk::EventScroll) -> (f32, f32) {
    let (smooth_x, smooth_y) = event.delta();
    if smooth_x != 0.0 || smooth_y != 0.0 {
        return (smooth_x as f32, smooth_y as f32);
    }
    match event.direction() {
        ScrollDirection::Up => (0.0, -1.0),
        ScrollDirection::Down => (0.0, 1.0),
        ScrollDirection::Left => (-1.0, 0.0),
        ScrollDirection::Right => (1.0, 0.0),
        _ => (0.0, 0.0),
    }
}

fn event_logical_point(position: (f64, f64), dpi_scale: f32, gdk_scale: i32) -> [f32; 2] {
    let payload = normalized_dpi_scale(dpi_scale);
    let native = gdk_scale.max(1) as f32;
    [
        (position.0 as f32) * native / payload,
        (position.1 as f32) * native / payload,
    ]
}

fn window_key(gdk_window: &gdk::Window) -> usize {
    gdk_window.as_ptr() as usize
}

fn input_states() -> &'static Mutex<HashMap<usize, OverlayInputState>> {
    static STATES: OnceLock<Mutex<HashMap<usize, OverlayInputState>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_input_states() -> MutexGuard<'static, HashMap<usize, OverlayInputState>> {
    match input_states().lock() {
        Ok(states) => states,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn register_input_state(window_id: usize, dpi_scale: f32, gdk_scale: i32, sender: LinuxViewportInputSender) {
    lock_input_states().insert(
        window_id,
        OverlayInputState {
            sender,
            dpi_scale: normalized_dpi_scale(dpi_scale),
            gdk_scale: gdk_scale.max(1),
            pointer_active: false,
            last_pointer_at: Instant::now(),
        },
    );
}

fn update_input_scale(window_id: usize, dpi_scale: f32) {
    if let Some(state) = lock_input_states().get_mut(&window_id) {
        state.dpi_scale = normalized_dpi_scale(dpi_scale);
    }
}

fn update_input_gdk_scale(window_id: usize, gdk_scale: i32) {
    if let Some(state) = lock_input_states().get_mut(&window_id) {
        state.gdk_scale = gdk_scale.max(1);
    }
}

fn unregister_input_state(window_id: usize) {
    lock_input_states().remove(&window_id);
}

fn run_on_gtk_thread<F>(func: F) -> Result<(), String>
where
    F: FnOnce() + Send + 'static,
{
    if glib::MainContext::default().is_owner() {
        func();
        return Ok(());
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    glib::idle_add_once(move || {
        func();
        let _ = sender.send(());
    });
    receiver
        .recv_timeout(Duration::from_millis(250))
        .map_err(|_| "GTK overlay update did not run on the UI thread".to_owned())
}

fn logical_rect(rect: OverlayRect, gdk_scale_factor: i32) -> LogicalRect {
    let scale = gdk_scale_factor.max(1) as f32;
    LogicalRect {
        x: (rect.x as f32 / scale).floor() as i32,
        y: (rect.y as f32 / scale).floor() as i32,
        width: (rect.width as f32 / scale).ceil().max(1.0) as i32,
        height: (rect.height as f32 / scale).ceil().max(1.0) as i32,
    }
}

fn normalized_dpi_scale(dpi_scale: f32) -> f32 {
    if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    }
}

#[cfg(feature = "e2e")]
const fn u32_dimension(value: i32) -> u32 {
    if value < 1 { 1 } else { value as u32 }
}

#[link(name = "gdk-3")]
unsafe extern "C" {
    fn gdk_wayland_window_get_wl_surface(window: *mut c_void) -> *mut c_void;
    fn gdk_wayland_display_get_wl_display(display: *mut c_void) -> *mut c_void;
}

#[cfg(test)]
mod tests {
    use super::{
        OverlayRect, OverlayWindowBackend, event_logical_point, logical_rect, normalized_dpi_scale,
        overlay_window_backend,
    };

    #[test]
    fn event_points_stay_in_widget_space() {
        let point = event_logical_point((12.0, 8.5), 1.0, 1);
        assert!((point[0] - 12.0).abs() < f32::EPSILON);
        assert!((point[1] - 8.5).abs() < f32::EPSILON);
    }

    #[test]
    fn event_points_convert_gdk_pixels_into_css_space() {
        let hidpi = event_logical_point((232.0, 48.0), 2.0, 2);
        assert!((hidpi[0] - 232.0).abs() < f32::EPSILON);
        assert!((hidpi[1] - 48.0).abs() < f32::EPSILON);
        let faked_dpi = event_logical_point((125.0, 50.0), 1.25, 1);
        assert!((faked_dpi[0] - 100.0).abs() < f32::EPSILON);
        assert!((faked_dpi[1] - 40.0).abs() < f32::EPSILON);
    }

    #[test]
    fn invalid_dpi_falls_back_to_identity() {
        assert!((normalized_dpi_scale(0.0) - 1.0).abs() < f32::EPSILON);
        assert!((normalized_dpi_scale(f32::NAN) - 1.0).abs() < f32::EPSILON);
        assert!((normalized_dpi_scale(2.0) - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn overlay_backend_uses_gdk_window_type_not_wayland_probe() {
        assert_eq!(
            overlay_window_backend("GdkX11Window"),
            Ok(OverlayWindowBackend::Xlib)
        );
        assert_eq!(
            overlay_window_backend("GdkWaylandWindow"),
            Ok(OverlayWindowBackend::Wayland)
        );
        let error = overlay_window_backend("GdkWindow").err();
        assert!(
            error
                .as_ref()
                .is_some_and(|message| message.contains("GdkWindow")),
            "{error:?}"
        );
    }

    #[test]
    fn logical_overlay_rect_uses_gdk_scale_factor_not_payload_dpi() {
        let physical = OverlayRect {
            x: 464,
            y: 96,
            width: 1_160,
            height: 900,
        };
        let identity = logical_rect(physical, 1);
        assert_eq!(identity.x, 464);
        assert_eq!(identity.y, 96);
        assert_eq!(identity.width, 1_160);
        assert_eq!(identity.height, 900);
        let hidpi = logical_rect(
            OverlayRect {
                x: 464,
                y: 96,
                width: 1_856,
                height: 1_440,
            },
            2,
        );
        assert_eq!(hidpi.x, 232);
        assert_eq!(hidpi.y, 48);
        assert_eq!(hidpi.width, 928);
        assert_eq!(hidpi.height, 720);
    }
}
