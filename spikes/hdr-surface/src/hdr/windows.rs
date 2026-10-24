//! Windows: DirectComposition, no extra HWND.
//!
//! GPUI (this rev) already presents through DirectComposition: its HWND has
//! `WS_EX_NOREDIRECTIONBITMAP` and GPUI binds a premultiplied-alpha swap chain to a *topmost*
//! `IDCompositionTarget` (`CreateTargetForHwnd(hwnd, TRUE)`). An HWND can carry one topmost and
//! one non-topmost target, so the HDR viewport gets the *non-topmost* one: DWM composes it below
//! GPUI's visual tree, and where GPUI clears to alpha 0 (transparent window background) the
//! scRGB swap chain shows through.
//!
//! wgpu (DX12) creates the composition swap chain for our visual (`SurfaceTargetUnsafe::
//! CompositionVisual`) and sets `DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709` for
//! `Rgba16Float + ExtendedSrgbLinear`. We own the DComp device, so we commit geometry ourselves.
//!
//! Input: a visual is not a window. There is nothing to hit-test, so every message keeps going to
//! GPUI's HWND. (The alternative, an input-transparent child HWND with its own flip swap chain,
//! needs `WM_NCHITTEST -> HTTRANSPARENT` or `WS_DISABLED` and sits *above* GPUI's
//! non-topmost content but below its topmost target; not needed here.)
//!
//! Sync: GPUI's DX11 device and our DComp device commit independently. Unlike macOS there is no
//! shared transaction, so a geometry change can be one DWM frame out of step. See REPORT.md.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, GetWindowRect, HWND_TOPMOST, IsIconic, PostMessageW, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WindowFromPoint,
};
use windows::core::Interface;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{LogicalRect, NativeSyncInfo};

/// The DComp visual has no window procedure, so it can never receive input.
pub fn layer_events() -> u64 {
    0
}

pub struct NativeLayer {
    visual: IDCompositionVisual,
    _target: IDCompositionTarget,
    device: IDCompositionDevice,
    hwnd: HWND,
    offset: (f32, f32),
}

impl NativeLayer {
    pub fn create(window: &gpui::Window) -> Result<Self, String> {
        let handle = HasWindowHandle::window_handle(window).map_err(|error| format!("window_handle: {error}"))?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err("expected a Win32 window handle".to_owned());
        };
        let hwnd = HWND(handle.hwnd.get() as *mut core::ffi::c_void);
        // SAFETY: plain COM object creation on the UI thread; the HWND is GPUI's live window.
        unsafe {
            let device: IDCompositionDevice =
                DCompositionCreateDevice2(None).map_err(|error| format!("DCompositionCreateDevice2: {error}"))?;
            // `false` = non-topmost: composed beneath GPUI's topmost target on the same HWND.
            let target = device
                .CreateTargetForHwnd(hwnd, false)
                .map_err(|error| format!("CreateTargetForHwnd(non-topmost): {error}"))?;
            let visual = device.CreateVisual().map_err(|error| format!("CreateVisual: {error}"))?;
            target.SetRoot(&visual).map_err(|error| format!("SetRoot: {error}"))?;
            device.Commit().map_err(|error| format!("Commit: {error}"))?;
            Ok(Self { visual, _target: target, device, hwnd, offset: (f32::NAN, f32::NAN) })
        }
    }

    pub fn surface_target(&self) -> wgpu::SurfaceTargetUnsafe {
        wgpu::SurfaceTargetUnsafe::CompositionVisual(self.visual.as_raw())
    }

    pub fn sync_frame(&mut self, rect: LogicalRect, scale: f32) -> NativeSyncInfo {
        // DComp visual offsets are in client-area physical pixels.
        let offset = ((rect.x * scale).round(), (rect.y * scale).round());
        if offset != self.offset {
            // SAFETY: COM calls on our own visual.
            unsafe {
                let _ = self.visual.SetOffsetX2(offset.0);
                let _ = self.visual.SetOffsetY2(offset.1);
            }
            self.offset = offset;
        }
        let mut client = RECT::default();
        // SAFETY: GPUI's HWND outlives the layer.
        let _ = unsafe { GetClientRect(self.hwnd, &mut client) };
        NativeSyncInfo {
            host_presents_with_transaction: None,
            in_live_resize: false,
            host_device_size: [(client.right - client.left) as u32, (client.bottom - client.top) as u32],
        }
    }

    /// Called after every present and every reconfigure: flushes offset changes and the
    /// swap-chain binding wgpu set on the visual.
    pub fn after_present(&mut self) {
        // SAFETY: COM call on our own device.
        let _ = unsafe { self.device.Commit() };
    }

    pub fn set_transactional(&self, _on: bool) {}

    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "mechanism": "DirectComposition non-topmost target on GPUI's HWND",
            "hwnd_is_iconic": unsafe { IsIconic(self.hwnd) }.as_bool(),
        })
    }

    pub fn driver(&self) -> Driver {
        Driver { hwnd: self.hwnd }
    }
}

#[derive(Clone)]
pub struct Driver {
    hwnd: HWND,
}

fn lparam_point(x: i32, y: i32) -> LPARAM {
    LPARAM(((y as u16 as isize) << 16) | (x as u16 as isize))
}

impl Driver {
    pub fn can_post_events() -> bool {
        true
    }

    /// Posts window messages to GPUI's HWND (client coordinates). Our layer has no HWND, so the
    /// structural answer is that it cannot receive any of them; this exercises GPUI's side.
    pub fn send_synthetic_input(&self, point: (f32, f32)) -> u64 {
        let scale = gpui_scale(self.hwnd);
        let (x, y) = ((point.0 * scale) as i32, (point.1 * scale) as i32);
        let mut screen = POINT { x, y };
        // SAFETY: plain Win32 calls on GPUI's HWND.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut screen);
            let messages = [
                (WM_MOUSEMOVE, WPARAM(0), lparam_point(x, y)),
                (WM_LBUTTONDOWN, WPARAM(1), lparam_point(x, y)),
                (WM_LBUTTONUP, WPARAM(0), lparam_point(x, y)),
                (WM_RBUTTONDOWN, WPARAM(2), lparam_point(x, y)),
                (WM_RBUTTONUP, WPARAM(0), lparam_point(x, y)),
                // Wheel messages carry screen coordinates and the delta in the high word.
                (WM_MOUSEWHEEL, WPARAM(((-120i32 as u32 as usize) & 0xffff) << 16), lparam_point(screen.x, screen.y)),
                (WM_MOUSEWHEEL, WPARAM((120usize & 0xffff) << 16), lparam_point(screen.x, screen.y)),
                (WM_KEYDOWN, WPARAM(0x4A), LPARAM(1)),
                (WM_KEYUP, WPARAM(0x4A), LPARAM(0xC000_0001u32 as isize)),
            ];
            let mut sent = 0;
            for (message, wparam, lparam) in messages {
                if PostMessageW(Some(self.hwnd), message, wparam, lparam).is_ok() {
                    sent += 1;
                }
            }
            sent
        }
    }

    /// Which top-level HWND owns each grid point. The HDR layer adds no HWND, so every hit is
    /// GPUI's window (or something above it); the "ours" count is always zero by construction.
    pub fn hit_test_grid(&self, rect: LogicalRect, _host: &NativeLayer) -> (u32, u32, u32) {
        let scale = gpui_scale(self.hwnd);
        let (mut gpui, mut other) = (0, 0);
        for iy in 0..20 {
            for ix in 0..20 {
                let mut p = POINT {
                    x: ((rect.x + rect.width * (ix as f32 + 0.5) / 20.0) * scale) as i32,
                    y: ((rect.y + rect.height * (iy as f32 + 0.5) / 20.0) * scale) as i32,
                };
                // SAFETY: plain Win32 calls.
                let hit = unsafe {
                    let _ = ClientToScreen(self.hwnd, &mut p);
                    WindowFromPoint(p)
                };
                if hit == self.hwnd { gpui += 1 } else { other += 1 }
            }
        }
        (gpui, 0, other)
    }

    pub fn live_resize_drag(&self, _corner: (f64, f64), _dx: f64, _dy: f64, _steps: u32, _interval: std::time::Duration) {
        // Manual protocol only: a modal WM_ENTERSIZEMOVE loop needs real input.
    }

    pub fn float_above_others(&self) {
        // SAFETY: plain Win32 call.
        let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE) };
    }

    pub fn is_key(&self) -> bool {
        (unsafe { GetForegroundWindow() }) == self.hwnd
    }

    pub fn occlusion_visible(&self) -> bool {
        !unsafe { IsIconic(self.hwnd) }.as_bool()
    }

    pub fn set_window_content_size(&self, width: f64, height: f64) {
        let scale = f64::from(gpui_scale(self.hwnd));
        let mut window = RECT::default();
        let mut client = RECT::default();
        // SAFETY: plain Win32 calls on GPUI's HWND.
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut window);
            let _ = GetClientRect(self.hwnd, &mut client);
            let extra_w = (window.right - window.left) - (client.right - client.left);
            let extra_h = (window.bottom - window.top) - (client.bottom - client.top);
            let _ = SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                (width * scale) as i32 + extra_w,
                (height * scale) as i32 + extra_h,
                SWP_NOMOVE | SWP_NOZORDER,
            );
        }
    }

    pub fn window_content_size(&self) -> (f64, f64) {
        let scale = f64::from(gpui_scale(self.hwnd));
        let mut client = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut client) };
        (f64::from(client.right - client.left) / scale, f64::from(client.bottom - client.top) / scale)
    }
}

fn gpui_scale(hwnd: HWND) -> f32 {
    // SAFETY: plain Win32 call.
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}
