//! Sibling HWND that owns the wgpu swapchain above `WebView2`.
//!
//! The parent `WebviewWindow` surface is covered by `WebView2`. This child is sized from
//! `ViewportSyncPayload.viewport`, raised above the `WebView`, and click-through so React keeps
//! pointer and wheel input.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    unsafe_code,
    reason = "Win32 overlay creation is the only raw HWND boundary; the parent window owns the process, the child is destroyed in Drop, and wgpu borrows the handle only while the overlay lives"
)]

use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::ptr::{self, NonNull};
use std::sync::OnceLock;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};
#[cfg(feature = "e2e")]
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
};
#[cfg(feature = "e2e")]
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOP, LWA_ALPHA, RegisterClassExW,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, WM_NCHITTEST, WNDCLASSEXW,
    WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT, WS_VISIBLE,
};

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

// SAFETY: the HWND is a process-local window. ViewportHost's mutex serializes resize and drop.
unsafe impl Send for WindowsViewportOverlay {}
unsafe impl Sync for WindowsViewportOverlay {}

// SAFETY: the target only copies HWND/HINSTANCE integers. wgpu requires Send+Sync on WindowHandle;
// the live window remains owned by WindowsViewportOverlay.
unsafe impl Send for OverlaySurfaceTarget {}
unsafe impl Sync for OverlaySurfaceTarget {}

impl WindowsViewportOverlay {
    pub fn create(parent: HWND, rect: OverlayRect) -> Result<Self, String> {
        let hinstance = module_handle()?;
        register_class(hinstance)?;
        let hwnd = create_child_window(parent, hinstance, rect)?;
        position_overlay(hwnd, rect)?;
        Ok(Self {
            hwnd,
            hinstance,
            last_rect: rect,
        })
    }

    pub fn sync_rect(&mut self, rect: OverlayRect) -> Result<(), String> {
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
            return Err("failed to read the Atlas viewport overlay client extent".to_owned());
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
                Err("failed to register the Atlas viewport overlay window class".to_owned())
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
            overlay_extended_style(),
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
    let hwnd =
        NonNull::new(hwnd).ok_or_else(|| "failed to create the Atlas viewport overlay HWND".to_owned())?;
    // SAFETY: hwnd is the live layered child created immediately above. Full opacity keeps the
    // Vulkan surface visible while WS_EX_TRANSPARENT routes spatial input to WebView2 below it.
    let configured = unsafe { SetLayeredWindowAttributes(hwnd.as_ptr(), 0, u8::MAX, LWA_ALPHA) };
    if configured == 0 {
        destroy_overlay(hwnd.as_ptr());
        return Err("failed to configure the Atlas viewport overlay input transparency".to_owned());
    }
    Ok(hwnd)
}

const fn overlay_extended_style() -> u32 {
    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE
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
        return Err("failed to raise the Atlas viewport overlay above WebView2".to_owned());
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
    if let Some(result) = overlay_message_result(message) {
        return result;
    }
    // SAFETY: DefWindowProcW is the documented default for an owner-draw child with no extra state.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

const fn overlay_message_result(message: u32) -> Option<LRESULT> {
    if message == WM_NCHITTEST {
        Some(HTTRANSPARENT as LRESULT)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTTRANSPARENT, WM_NCHITTEST, WM_PAINT};

    use super::{overlay_extended_style, overlay_message_result};

    #[test]
    fn overlay_is_layered_and_transparent_so_input_reaches_cross_thread_webview() {
        let style = overlay_extended_style();
        assert_ne!(style & super::WS_EX_LAYERED, 0);
        assert_ne!(style & super::WS_EX_TRANSPARENT, 0);
        assert_ne!(style & super::WS_EX_NOACTIVATE, 0);
    }

    #[test]
    fn overlay_forwards_hit_testing_without_swallowing_other_window_messages() {
        assert_eq!(overlay_message_result(WM_NCHITTEST), Some(HTTRANSPARENT as isize));
        assert_eq!(overlay_message_result(WM_PAINT), None);
    }
}
