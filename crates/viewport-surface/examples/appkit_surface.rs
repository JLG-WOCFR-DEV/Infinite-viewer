//! C boundary of the `AppKit` shell experiment. All calls are on the main thread.
#![cfg(target_os = "macos")]
use std::ffi::c_void;
use std::ptr::NonNull;
use viewport_surface::raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use viewport_surface::{CalibrationPattern, DrawFrame, LogicalRect, ViewportSurface};

struct Host(NonNull<c_void>);

impl HasDisplayHandle for Host {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}
impl HasWindowHandle for Host {
    #[allow(
        unsafe_code,
        reason = "Swift retains the NSView while creating the surface, which retains its host"
    )]
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Ok(unsafe { WindowHandle::borrow_raw(AppKitWindowHandle::new(self.0).into()) })
    }
}

struct Probe {
    surface: ViewportSurface,
    pattern: CalibrationPattern,
}

fn calibration(pattern: &mut CalibrationPattern) -> impl DrawFrame + '_ {
    |device, queue, encoder, view, target| pattern.draw(device, queue, encoder, view, target)
}

// SAFETY: private C symbols linked into the probe. Swift owns the returned pointer,
// calls on the main thread and destroys it exactly once before releasing the host view.
#[allow(
    unsafe_code,
    reason = "private AppKit bridge with one owner on the main thread"
)]
mod ffi {
    use super::{
        CalibrationPattern, Host, LogicalRect, NonNull, Probe, ViewportSurface, c_void, calibration,
    };
    #[unsafe(no_mangle)]
    extern "C" fn iv_probe_create(view: *mut c_void) -> *mut Probe {
        let Some(view) = NonNull::new(view) else {
            return std::ptr::null_mut();
        };
        ViewportSurface::create(&Host(view)).map_or(std::ptr::null_mut(), |surface| {
            let pattern = CalibrationPattern::new(surface.device());
            Box::into_raw(Box::new(Probe { surface, pattern }))
        })
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn iv_probe_present(probe: *mut Probe, width: f32, height: f32, scale: f32) -> bool {
        let Some(probe) = (unsafe { probe.as_mut() }) else {
            return false;
        };
        probe.surface.refresh_headroom();
        probe
            .surface
            .present_transactional(
                LogicalRect::new(0.0, 0.0, width, height),
                scale,
                true,
                calibration(&mut probe.pattern),
            )
            .presented
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn iv_probe_verify(probe: *mut Probe) -> bool {
        let Some(probe) = (unsafe { probe.as_mut() }) else {
            return false;
        };
        let Some(snapshot) = probe
            .surface
            .present_and_read_back(calibration(&mut probe.pattern))
        else {
            return false;
        };
        let report = viewport_surface::analyse(&snapshot, "appkit-drawable");
        report.ramp_max_value > 1.0 && report.banding_unique_f16 > report.banding_unique_8bit
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn iv_probe_drop(probe: *mut Probe) {
        if !probe.is_null() {
            drop(unsafe { Box::from_raw(probe) });
        }
    }
}
