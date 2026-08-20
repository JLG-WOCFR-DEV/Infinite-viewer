//! Windows suspend/resume notification bridge for the viewport.

#![allow(
    clippy::cast_possible_wrap,
    unsafe_code,
    reason = "PowerRegisterSuspendResumeNotification is the narrow Win32 FFI boundary for desktop resume notifications"
)]

use std::ffi::c_void;
use std::num::NonZeroIsize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use tauri::AppHandle;
use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
    PowerUnregisterSuspendResumeNotification,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMECRITICAL, PBT_APMRESUMESTANDBY,
    PBT_APMRESUMESUSPEND,
};

use crate::emit_viewport_resume;

struct PowerResumeContext {
    app: AppHandle,
}

pub struct WindowsPowerResumeRegistration {
    registration_handle: NonZeroIsize,
    _context: Box<PowerResumeContext>,
}

impl WindowsPowerResumeRegistration {
    pub fn register(app: AppHandle) -> Result<Self, String> {
        let mut context = Box::new(PowerResumeContext { app });
        let parameters = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(power_notification_callback),
            Context: (&raw mut *context).cast::<c_void>(),
        };
        let mut registration = ptr::null_mut();
        // SAFETY: parameters and its boxed context remain alive for the registration lifetime;
        // Drop unregisters before the context is released.
        let result = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&raw const parameters).cast_mut().cast::<c_void>() as HANDLE,
                &raw mut registration,
            )
        };
        if result != ERROR_SUCCESS {
            return Err(format!(
                "failed to register Windows suspend/resume notifications: Win32 error {result}"
            ));
        }
        let Some(registration_handle) = NonZeroIsize::new(registration as isize) else {
            return Err("Windows suspend/resume registration returned a null handle".to_owned());
        };
        Ok(Self {
            registration_handle,
            _context: context,
        })
    }
}

impl Drop for WindowsPowerResumeRegistration {
    fn drop(&mut self) {
        // SAFETY: this is the non-null handle returned by the matching registration call.
        let result = unsafe { PowerUnregisterSuspendResumeNotification(self.registration_handle.get()) };
        if result != ERROR_SUCCESS {
            eprintln!("failed to unregister Windows suspend/resume notifications: Win32 error {result}");
        }
    }
}

unsafe extern "system" fn power_notification_callback(
    context: *const c_void,
    event_type: u32,
    _setting: *const c_void,
) -> u32 {
    if context.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let emitted = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the boxed context remains alive until the registration has been unregistered.
        let context = unsafe { &*context.cast::<PowerResumeContext>() };
        if is_resume_notification(event_type) {
            emit_viewport_resume(&context.app);
        }
    }));
    if emitted.is_ok() {
        ERROR_SUCCESS
    } else {
        ERROR_INVALID_PARAMETER
    }
}

const fn is_resume_notification(event_type: u32) -> bool {
    matches!(
        event_type,
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL | PBT_APMRESUMESTANDBY
    )
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMECRITICAL, PBT_APMRESUMESTANDBY, PBT_APMRESUMESUSPEND,
        PBT_APMSUSPEND,
    };

    use super::is_resume_notification;

    #[test]
    fn filters_windows_power_events_to_resume_variants() {
        for event_type in [
            PBT_APMRESUMEAUTOMATIC,
            PBT_APMRESUMESUSPEND,
            PBT_APMRESUMECRITICAL,
            PBT_APMRESUMESTANDBY,
        ] {
            assert!(is_resume_notification(event_type));
        }
        assert!(!is_resume_notification(PBT_APMSUSPEND));
    }
}
