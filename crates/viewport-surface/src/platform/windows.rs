//! Windows: a `DirectComposition` visual on a non-topmost target of GPUI's window, with no extra window.
//!
//! GPUI already presents through `DirectComposition`: its `HWND` has `WS_EX_NOREDIRECTIONBITMAP`, and its swap chain is
//! bound to a topmost `IDCompositionTarget`. A window can carry one topmost and one non-topmost target, so the
//! viewport takes the non-topmost one: the desktop compositor draws it below GPUI's tree, and where GPUI clears to
//! alpha 0 the scRGB swap chain shows through. wgpu (DX12) creates the composition swap chain for the visual
//! (`SurfaceTargetUnsafe::CompositionVisual`).
//!
//! Input: a visual is not a window, so every message keeps going to GPUI's `HWND`.
//!
//! Sync: GPUI's DX11 device and this `DirectComposition` device commit independently, so a geometry change can be
//! one compositor frame out of step (manual check W2). The planned fix is a GPUI patch that shares its device.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, IsIconic};
use windows::core::Interface;

use crate::frames::NativeSyncInfo;
use crate::geometry::LogicalRect;
use crate::surface::SurfaceError;
use crate::wgpu;

/// The `DirectComposition` visual has no window procedure, so it can never receive input.
#[must_use]
pub const fn layer_events() -> u64 {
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
    /// Binds a visual to a non-topmost target on GPUI's window.
    ///
    /// # Errors
    ///
    /// Returns [`SurfaceError::Platform`] when the handle is not Win32 or a `DirectComposition` call fails.
    #[allow(
        unsafe_code,
        reason = "COM object creation on the UI thread for GPUI's live HWND"
    )]
    pub fn create(window: &(impl HasWindowHandle + HasDisplayHandle)) -> Result<Self, SurfaceError> {
        let handle = window
            .window_handle()
            .map_err(|error| SurfaceError::Platform(format!("window handle: {error}")))?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err(SurfaceError::Platform("expected a Win32 window handle".into()));
        };
        let hwnd = HWND(handle.hwnd.get() as *mut core::ffi::c_void);
        let platform =
            |step: &str, error: windows::core::Error| SurfaceError::Platform(format!("{step}: {error}"));
        // SAFETY: plain COM creation calls; the HWND is GPUI's live window, which outlives the layer.
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice2(None)
                .map_err(|error| platform("DCompositionCreateDevice2", error))?;
            // `false` = non-topmost: composed beneath GPUI's topmost target on the same HWND.
            let target = device
                .CreateTargetForHwnd(hwnd, false)
                .map_err(|error| platform("CreateTargetForHwnd (non-topmost)", error))?;
            let visual = device
                .CreateVisual()
                .map_err(|error| platform("CreateVisual", error))?;
            target
                .SetRoot(&visual)
                .map_err(|error| platform("SetRoot", error))?;
            device.Commit().map_err(|error| platform("Commit", error))?;
            Ok(Self {
                visual,
                _target: target,
                device,
                hwnd,
                offset: (f32::NAN, f32::NAN),
            })
        }
    }

    /// The composition visual for wgpu.
    ///
    /// # Errors
    ///
    /// Never on Windows; the signature matches the platforms that can fail.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the same signature as the platforms that can fail here"
    )]
    pub fn surface_target(&self) -> Result<wgpu::SurfaceTargetUnsafe, SurfaceError> {
        Ok(wgpu::SurfaceTargetUnsafe::CompositionVisual(self.visual.as_raw()))
    }

    #[allow(
        unsafe_code,
        reason = "COM calls on this layer's own visual and Win32 reads of GPUI's HWND"
    )]
    pub fn sync_frame(&mut self, rect: LogicalRect, scale: f32) -> NativeSyncInfo {
        // DComp visual offsets are in client-area physical pixels.
        let offset = ((rect.x * scale).round(), (rect.y * scale).round());
        if offset != self.offset {
            // SAFETY: COM calls on our own visual.
            let moved = unsafe {
                self.visual
                    .SetOffsetX2(offset.0)
                    .and_then(|()| self.visual.SetOffsetY2(offset.1))
            };
            if let Err(error) = moved {
                tracing::warn!(%error, "cannot move the viewport visual");
            }
            self.offset = offset;
        }
        let mut client = RECT::default();
        // SAFETY: GPUI's HWND outlives the layer.
        let _ = unsafe { GetClientRect(self.hwnd, &raw mut client) };
        NativeSyncInfo {
            host_presents_with_transaction: None,
            in_live_resize: false,
            host_device_size: [
                u32::try_from(client.right - client.left).unwrap_or(0),
                u32::try_from(client.bottom - client.top).unwrap_or(0),
            ],
            host_transaction_requested: false,
        }
    }

    /// Flushes offset changes and the swap-chain binding wgpu set on the visual.
    #[allow(unsafe_code, reason = "COM call on this layer's own device")]
    pub fn after_present(&mut self) {
        // SAFETY: COM call on our own device.
        if let Err(error) = unsafe { self.device.Commit() } {
            tracing::warn!(%error, "DirectComposition commit failed");
        }
    }

    /// `DirectComposition` has no shared transaction with GPUI's device; see the module documentation.
    #[allow(
        clippy::unused_self,
        reason = "the same API as the platforms that switch modes here"
    )]
    pub const fn set_transactional(&self, _on: bool) {}

    #[must_use]
    #[allow(unsafe_code, reason = "Win32 read of GPUI's HWND")]
    pub fn describe(&self) -> serde_json::Value {
        // SAFETY: GPUI's HWND outlives the layer.
        let iconic = unsafe { IsIconic(self.hwnd) }.as_bool();
        serde_json::json!({
            "mechanism": "DirectComposition non-topmost target on GPUI's HWND",
            "hwnd_is_iconic": iconic,
        })
    }

    /// A handle for the automation driver.
    ///
    /// # Errors
    ///
    /// Never on Windows; the signature matches macOS, where it can fail.
    #[cfg(feature = "autotest")]
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the same signature as macOS, where it can fail"
    )]
    pub const fn driver(&self) -> Result<Driver, SurfaceError> {
        Ok(Driver { hwnd: self.hwnd })
    }
}

#[cfg(feature = "autotest")]
pub use driver::Driver;

#[cfg(feature = "autotest")]
mod driver {
    #![allow(
        unsafe_code,
        reason = "Win32 automation calls on GPUI's HWND, scripted autotest only"
    )]

    use std::time::Duration;

    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetForegroundWindow, GetWindowRect, HWND_TOPMOST, IsIconic, PostMessageW, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WindowFromPoint,
    };

    use crate::geometry::LogicalRect;
    use crate::platform::HitTestGrid;

    #[derive(Clone)]
    pub struct Driver {
        pub(super) hwnd: HWND,
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "window message parameters pack 16-bit client coordinates and signed wheel deltas"
    )]
    const fn lparam_point(x: i32, y: i32) -> LPARAM {
        LPARAM((((y as u16) as isize) << 16) | ((x as u16) as isize))
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "logical coordinates scaled to client pixels fit in i32"
    )]
    fn to_client(value: f32, scale: f32) -> i32 {
        (value * scale).round() as i32
    }

    impl Driver {
        #[must_use]
        pub const fn can_post_events() -> bool {
            true
        }

        /// Posts window messages to GPUI's HWND at `point`. The layer has no HWND, so it cannot receive any.
        #[must_use]
        #[allow(
            clippy::cast_sign_loss,
            reason = "the wheel delta is packed as its two's-complement 16-bit value"
        )]
        pub fn send_synthetic_input(&self, point: (f32, f32)) -> u64 {
            let scale = scale(self.hwnd);
            let (x, y) = (to_client(point.0, scale), to_client(point.1, scale));
            let mut screen = POINT { x, y };
            // SAFETY: plain Win32 calls on GPUI's HWND.
            unsafe {
                let _ = ClientToScreen(self.hwnd, &raw mut screen);
            }
            let wheel = |delta: i16| WPARAM(usize::from(delta as u16) << 16);
            let messages = [
                (WM_MOUSEMOVE, WPARAM(0), lparam_point(x, y)),
                (WM_LBUTTONDOWN, WPARAM(1), lparam_point(x, y)),
                (WM_LBUTTONUP, WPARAM(0), lparam_point(x, y)),
                (WM_RBUTTONDOWN, WPARAM(2), lparam_point(x, y)),
                (WM_RBUTTONUP, WPARAM(0), lparam_point(x, y)),
                // Wheel messages carry screen coordinates and the delta in the high word.
                (WM_MOUSEWHEEL, wheel(-120), lparam_point(screen.x, screen.y)),
                (WM_MOUSEWHEEL, wheel(120), lparam_point(screen.x, screen.y)),
                (WM_KEYDOWN, WPARAM(0x4A), LPARAM(1)),
                (WM_KEYUP, WPARAM(0x4A), LPARAM(0xC000_0001)),
            ];
            let mut sent = 0;
            for (message, wparam, lparam) in messages {
                // SAFETY: posting a message to GPUI's live HWND.
                if unsafe { PostMessageW(Some(self.hwnd), message, wparam, lparam) }.is_ok() {
                    sent += 1;
                }
            }
            sent
        }

        /// Which top-level window owns each grid point. The layer adds no HWND, so `layer` is zero by construction.
        #[must_use]
        pub fn hit_test_grid(&self, rect: LogicalRect) -> HitTestGrid {
            let scale = scale(self.hwnd);
            let mut grid = HitTestGrid::default();
            for row in 0..20u8 {
                for column in 0..20u8 {
                    let mut point = POINT {
                        x: to_client(rect.x + rect.width * (f32::from(column) + 0.5) / 20.0, scale),
                        y: to_client(rect.y + rect.height * (f32::from(row) + 0.5) / 20.0, scale),
                    };
                    // SAFETY: plain Win32 calls.
                    let hit = unsafe {
                        let _ = ClientToScreen(self.hwnd, &raw mut point);
                        WindowFromPoint(point)
                    };
                    if hit == self.hwnd {
                        grid.gpui += 1;
                    } else {
                        grid.other += 1;
                    }
                }
            }
            grid
        }

        #[allow(
            clippy::cast_possible_truncation,
            reason = "window sizes in pixels fit in i32"
        )]
        pub fn set_window_content_size(&self, width: f64, height: f64) {
            let scale = f64::from(scale(self.hwnd));
            let (mut window, mut client) = (RECT::default(), RECT::default());
            // SAFETY: plain Win32 calls on GPUI's HWND.
            unsafe {
                let _ = GetWindowRect(self.hwnd, &raw mut window);
                let _ = GetClientRect(self.hwnd, &raw mut client);
                let extra_width = (window.right - window.left) - (client.right - client.left);
                let extra_height = (window.bottom - window.top) - (client.bottom - client.top);
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    (width * scale).round() as i32 + extra_width,
                    (height * scale).round() as i32 + extra_height,
                    SWP_NOMOVE | SWP_NOZORDER,
                );
            }
        }

        #[must_use]
        pub fn window_content_size(&self) -> (f64, f64) {
            let scale = f64::from(scale(self.hwnd));
            let mut client = RECT::default();
            // SAFETY: plain Win32 call on GPUI's HWND.
            let _ = unsafe { GetClientRect(self.hwnd, &raw mut client) };
            (
                f64::from(client.right - client.left) / scale,
                f64::from(client.bottom - client.top) / scale,
            )
        }

        /// A modal `WM_ENTERSIZEMOVE` loop needs real input: covered by manual check W2.
        #[allow(
            clippy::unused_self,
            reason = "the same API as macOS, which drives a real drag"
        )]
        pub const fn live_resize_drag(
            &self,
            _corner: (f64, f64),
            _delta: (f64, f64),
            _steps: u32,
            _interval: Duration,
        ) {
        }

        /// Minimising is covered by the manual checks here; the macOS driver refuses it during the scripted run.
        #[allow(clippy::unused_self, reason = "the same API as macOS")]
        pub const fn refuse_minimise(&self) {}

        pub fn float_above_others(&self) {
            // SAFETY: plain Win32 call on GPUI's HWND.
            let _ =
                unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE) };
        }

        #[must_use]
        pub fn is_key(&self) -> bool {
            // SAFETY: plain Win32 call.
            (unsafe { GetForegroundWindow() }) == self.hwnd
        }

        #[must_use]
        pub fn occlusion_visible(&self) -> bool {
            // SAFETY: plain Win32 call on GPUI's HWND.
            !unsafe { IsIconic(self.hwnd) }.as_bool()
        }
    }

    #[allow(clippy::cast_precision_loss, reason = "DPI values are small integers")]
    fn scale(hwnd: HWND) -> f32 {
        // SAFETY: plain Win32 call on GPUI's HWND.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }
}
