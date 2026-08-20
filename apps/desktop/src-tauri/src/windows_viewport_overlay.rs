//! Sibling HWND that owns the wgpu swapchain above `WebView2`.
//!
//! The parent `WebviewWindow` surface is covered by `WebView2`. This child is sized from
//! `ViewportSyncPayload.viewport`, raised above the `WebView`, and owns native pointer and wheel
//! input so the viewport controller remains the single camera authority.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    unsafe_code,
    reason = "Win32 overlay creation is the only raw HWND boundary; the parent window owns the process, the child is destroyed in Drop, and wgpu borrows the handle only while the overlay lives"
)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::ptr::{self, NonNull};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};
use tokio::sync::mpsc::Sender;
use viewport_engine::ViewportInputEvent;
#[cfg(feature = "e2e")]
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
};
use windows_sys::Win32::System::SystemServices::MK_CONTROL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
#[cfg(feature = "e2e")]
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOP, RegisterClassExW, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetWindowPos, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WNDCLASSEXW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_VISIBLE,
};

pub type WindowsViewportInputSender = Sender<ViewportInputEvent>;

const WHEEL_DELTA: f64 = 120.0;
const WHEEL_PAN_LOGICAL_PX: f32 = 48.0;
const WHEEL_ZOOM_LOG2: f64 = 0.3;

const CLASS_NAME: [u16; 21] = [
    0x41, 0x74, 0x6c, 0x61, 0x73, 0x56, 0x69, 0x65, 0x77, 0x70, 0x6f, 0x72, 0x74, 0x53, 0x75, 0x72, 0x66,
    0x61, 0x63, 0x65, 0x00,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub struct WindowsViewportOverlay {
    hwnd: NonNull<c_void>,
    hinstance: NonNull<c_void>,
    last_rect: OverlayRect,
}

pub struct OverlaySurfaceTarget {
    hwnd: NonNull<c_void>,
    hinstance: NonNull<c_void>,
}

struct OverlayInputState {
    sender: WindowsViewportInputSender,
    dpi_scale: f32,
    pointer_active: bool,
    last_pointer_at: Instant,
}

// SAFETY: the HWND is a process-local window. ViewportHost's mutex serializes resize and drop.
unsafe impl Send for WindowsViewportOverlay {}
unsafe impl Sync for WindowsViewportOverlay {}

// SAFETY: the target only copies HWND/HINSTANCE integers. wgpu requires Send+Sync on WindowHandle;
// the live window remains owned by WindowsViewportOverlay.
unsafe impl Send for OverlaySurfaceTarget {}
unsafe impl Sync for OverlaySurfaceTarget {}

impl WindowsViewportOverlay {
    pub fn create(
        parent: HWND,
        rect: OverlayRect,
        dpi_scale: f32,
        input_sender: WindowsViewportInputSender,
    ) -> Result<Self, String> {
        let hinstance = module_handle()?;
        register_class(hinstance)?;
        let hwnd = create_child_window(parent, hinstance, rect)?;
        let overlay = Self {
            hwnd,
            hinstance,
            last_rect: rect,
        };
        register_input_state(hwnd, dpi_scale, input_sender);
        position_overlay(hwnd, rect)?;
        Ok(overlay)
    }

    pub fn sync_rect(&mut self, rect: OverlayRect, dpi_scale: f32) -> Result<(), String> {
        update_input_scale(self.hwnd, dpi_scale);
        if self.last_rect == rect {
            return Ok(());
        }
        position_overlay(self.hwnd, rect)?;
        self.last_rect = rect;
        Ok(())
    }

    #[must_use]
    pub const fn surface_target(&self) -> OverlaySurfaceTarget {
        OverlaySurfaceTarget {
            hwnd: self.hwnd,
            hinstance: self.hinstance,
        }
    }

    #[cfg(feature = "e2e")]
    pub fn client_extent(&self) -> Result<(u32, u32), String> {
        let mut rect = RECT::default();
        // SAFETY: hwnd is the live child owned by this overlay and rect is writable for the call.
        let succeeded = unsafe { GetClientRect(self.hwnd.as_ptr(), &raw mut rect) };
        if succeeded == 0 {
            return Err("failed to read the Infinite Viewer viewport overlay client extent".to_owned());
        }
        let width = u32::try_from((rect.right - rect.left).max(0))
            .map_err(|_| "viewport overlay client width is invalid".to_owned())?;
        let height = u32::try_from((rect.bottom - rect.top).max(0))
            .map_err(|_| "viewport overlay client height is invalid".to_owned())?;
        Ok((width, height))
    }
}

impl Drop for WindowsViewportOverlay {
    fn drop(&mut self) {
        unregister_input_state(self.hwnd);
        destroy_overlay(self.hwnd.as_ptr());
    }
}

impl HasWindowHandle for OverlaySurfaceTarget {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.hwnd.as_ptr() as isize).ok_or(HandleError::Unavailable)?;
        let mut handle = Win32WindowHandle::new(hwnd);
        handle.hinstance = NonZeroIsize::new(self.hinstance.as_ptr() as isize);
        // SAFETY: the HWND remains valid for the overlay lifetime, which outlives the wgpu surface.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl HasDisplayHandle for OverlaySurfaceTarget {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: Windows has a single process-wide display handle.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Windows(WindowsDisplayHandle::new())) })
    }
}

fn module_handle() -> Result<NonNull<c_void>, String> {
    let mut module = ptr::null_mut();
    // SAFETY: FROM_ADDRESS reads the code pointer only to locate this module; UNCHANGED_REFCOUNT
    // does not require a matching FreeLibrary.
    let succeeded = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            overlay_wnd_proc as *const u16,
            &raw mut module,
        )
    };
    if succeeded == 0 {
        return Err("failed to resolve the desktop module handle for the viewport overlay".to_owned());
    }
    NonNull::new(module).ok_or_else(|| "desktop module handle was null".to_owned())
}

fn register_class(hinstance: NonNull<c_void>) -> Result<(), String> {
    static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>())
                    .map_err(|_| "WNDCLASSEXW is larger than u32".to_owned())?,
                style: 0,
                lpfnWndProc: Some(overlay_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance.as_ptr(),
                hIcon: ptr::null_mut(),
                hCursor: ptr::null_mut(),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: CLASS_NAME.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            // SAFETY: class points at a fully initialized WNDCLASSEXW with a 'static class name
            // and a valid WndProc; hInstance is this module.
            let atom = unsafe { RegisterClassExW(&raw const class) };
            if atom == 0 {
                Err("failed to register the Infinite Viewer viewport overlay window class".to_owned())
            } else {
                Ok(())
            }
        })
        .clone()
}

fn create_child_window(
    parent: HWND,
    hinstance: NonNull<c_void>,
    rect: OverlayRect,
) -> Result<NonNull<c_void>, String> {
    // SAFETY: parent is the live Tauri window; class is registered; the child is destroyed in Drop.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            CLASS_NAME.as_ptr(),
            ptr::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            parent,
            ptr::null_mut(),
            hinstance.as_ptr(),
            ptr::null(),
        )
    };
    NonNull::new(hwnd).ok_or_else(|| "failed to create the Infinite Viewer viewport overlay HWND".to_owned())
}

fn position_overlay(hwnd: NonNull<c_void>, rect: OverlayRect) -> Result<(), String> {
    // SAFETY: hwnd is a child we created and have not yet destroyed.
    let positioned = unsafe {
        SetWindowPos(
            hwnd.as_ptr(),
            HWND_TOP,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    };
    if positioned == 0 {
        return Err("failed to raise the Infinite Viewer viewport overlay above WebView2".to_owned());
    }
    Ok(())
}

fn destroy_overlay(hwnd: HWND) {
    // SAFETY: hwnd is the child created by this overlay; Drop runs once.
    let _destroyed = unsafe { DestroyWindow(hwnd) };
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if handle_overlay_input(hwnd, message, wparam, lparam) {
        return 0;
    }
    // SAFETY: DefWindowProcW is the documented default for an owner-draw child with no extra state.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn input_states() -> &'static Mutex<HashMap<isize, OverlayInputState>> {
    static STATES: OnceLock<Mutex<HashMap<isize, OverlayInputState>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_input_states() -> MutexGuard<'static, HashMap<isize, OverlayInputState>> {
    match input_states().lock() {
        Ok(states) => states,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn register_input_state(hwnd: NonNull<c_void>, dpi_scale: f32, sender: WindowsViewportInputSender) {
    lock_input_states().insert(
        hwnd.as_ptr() as isize,
        OverlayInputState {
            sender,
            dpi_scale: normalized_dpi_scale(dpi_scale),
            pointer_active: false,
            last_pointer_at: Instant::now(),
        },
    );
}

fn update_input_scale(hwnd: NonNull<c_void>, dpi_scale: f32) {
    if let Some(state) = lock_input_states().get_mut(&(hwnd.as_ptr() as isize)) {
        state.dpi_scale = normalized_dpi_scale(dpi_scale);
    }
}

fn unregister_input_state(hwnd: NonNull<c_void>) {
    lock_input_states().remove(&(hwnd.as_ptr() as isize));
}

fn handle_overlay_input(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    let mut states = lock_input_states();
    let Some(state) = states.get_mut(&(hwnd as isize)) else {
        return false;
    };
    match message {
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            let [x, y] = logical_client_point(lparam, state.dpi_scale);
            state.pointer_active = true;
            state.last_pointer_at = Instant::now();
            let _sent = state.sender.try_send(ViewportInputEvent::PointerDown { x, y });
            drop(states);
            let _capture = unsafe { SetCapture(hwnd) };
            true
        }
        WM_MOUSEMOVE if state.pointer_active => {
            let [x, y] = logical_client_point(lparam, state.dpi_scale);
            let now = Instant::now();
            let dt_ms = (now.saturating_duration_since(state.last_pointer_at).as_secs_f32() * 1_000.0)
                .clamp(0.0, 50.0);
            state.last_pointer_at = now;
            let _sent = state
                .sender
                .try_send(ViewportInputEvent::PointerMove { x, y, dt_ms });
            true
        }
        WM_LBUTTONUP | WM_MBUTTONUP | WM_CAPTURECHANGED if state.pointer_active => {
            state.pointer_active = false;
            let _sent = state.sender.try_send(ViewportInputEvent::PointerUp);
            if message != WM_CAPTURECHANGED {
                drop(states);
                let _released = unsafe { ReleaseCapture() };
            }
            true
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let mut point = screen_point(lparam);
            let converted = unsafe { ScreenToClient(hwnd, &raw mut point) };
            if converted == 0 {
                return true;
            }
            let logical = logical_point(point, state.dpi_scale);
            let packed_wparam = wparam.cast_signed();
            let delta = f64::from(signed_high_word(packed_wparam)) / WHEEL_DELTA;
            let control = low_word(packed_wparam) & (MK_CONTROL as u16) != 0;
            let event = wheel_input_event(logical, delta, control, message == WM_MOUSEHWHEEL);
            let _sent = state.sender.try_send(event);
            true
        }
        _ => false,
    }
}

fn wheel_input_event(point: [f32; 2], delta: f64, control: bool, horizontal: bool) -> ViewportInputEvent {
    if control {
        return ViewportInputEvent::Zoom {
            x: point[0],
            y: point[1],
            delta_log2: delta * WHEEL_ZOOM_LOG2,
        };
    }
    if horizontal {
        ViewportInputEvent::ScrollPan {
            delta_x: -(delta as f32) * WHEEL_PAN_LOGICAL_PX,
            delta_y: 0.0,
        }
    } else {
        ViewportInputEvent::ScrollPan {
            delta_x: 0.0,
            delta_y: (delta as f32) * WHEEL_PAN_LOGICAL_PX,
        }
    }
}

const fn low_word(value: isize) -> u16 {
    value as u16
}

const fn signed_low_word(value: isize) -> i16 {
    (value as u16).cast_signed()
}

const fn signed_high_word(value: isize) -> i16 {
    ((value >> 16) as u16).cast_signed()
}

fn screen_point(lparam: LPARAM) -> POINT {
    POINT {
        x: i32::from(signed_low_word(lparam)),
        y: i32::from(signed_high_word(lparam)),
    }
}

fn logical_client_point(lparam: LPARAM, dpi_scale: f32) -> [f32; 2] {
    logical_point(screen_point(lparam), dpi_scale)
}

fn logical_point(point: POINT, dpi_scale: f32) -> [f32; 2] {
    let scale = normalized_dpi_scale(dpi_scale);
    [point.x as f32 / scale, point.y as f32 / scale]
}

fn normalized_dpi_scale(dpi_scale: f32) -> f32 {
    if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use viewport_engine::ViewportInputEvent;

    use super::{logical_client_point, signed_high_word, wheel_input_event};

    #[test]
    fn native_coordinates_preserve_signed_words_and_map_physical_to_logical_pixels() {
        let packed_point = (200_u32 << 16) | u32::from((-40_i16) as u16);
        let lparam = i32::from_ne_bytes(packed_point.to_ne_bytes()) as isize;
        let logical = logical_client_point(lparam, 2.0);
        assert!((logical[0] + 20.0).abs() < f32::EPSILON);
        assert!((logical[1] - 100.0).abs() < f32::EPSILON);
        let packed_wheel = i32::from_ne_bytes(0xff88_0000_u32.to_ne_bytes()) as isize;
        assert_eq!(signed_high_word(packed_wheel), -120);
    }

    #[test]
    fn native_wheel_maps_to_pan_or_cursor_anchored_zoom() {
        assert_eq!(
            wheel_input_event([320.0, 180.0], -1.0, false, false),
            ViewportInputEvent::ScrollPan {
                delta_x: 0.0,
                delta_y: -48.0,
            }
        );
        assert_eq!(
            wheel_input_event([320.0, 180.0], 1.0, true, false),
            ViewportInputEvent::Zoom {
                x: 320.0,
                y: 180.0,
                delta_log2: 0.3,
            }
        );
    }
}
