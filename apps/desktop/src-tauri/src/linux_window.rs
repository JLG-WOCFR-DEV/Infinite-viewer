//! Keep the GTK window large enough in CSS pixels for sidebar, viewport and inspector.

#![allow(
    unsafe_code,
    reason = "GDK and WebKit environment must be set before GTK initialization; run() does this on the process main thread before any other threads start"
)]

use tauri::{AppHandle, Manager, PhysicalSize, Size, WebviewWindow, WindowEvent};

/// Matches `apps/desktop/src-tauri/tauri.conf.json` window `width` / `height`.
const DESIRED_LOGICAL_INNER: (f64, f64) = (1_440.0, 900.0);
/// Matches `apps/desktop/src-tauri/tauri.conf.json` window `minWidth` / `minHeight`.
const MIN_LOGICAL_INNER: (f64, f64) = (1_024.0, 700.0);

#[derive(Debug, Clone, PartialEq, Eq)]
struct DisplayEnvironment {
    gdk_backend: Option<String>,
    display: Option<String>,
    webkit_disable_dmabuf: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DisplayEnvironmentPatch {
    gdk_backend: Option<&'static str>,
    webkit_disable_dmabuf: Option<&'static str>,
}

/// Prefer X11 when `DISPLAY` is set, and set `WEBKIT_DISABLE_DMABUF_RENDERER=1` unless already chosen.
///
/// The viewport overlay needs a native child window; that path is proven on X11. NVIDIA plus
/// `WebKitGTK` also fails without the dmabuf disable. Existing variables are left untouched.
pub fn prepare_display_env() {
    let patch = display_environment_patch(&current_display_environment());
    apply_display_environment_patch(&patch);
}

/// Apply the logical inner extent now and whenever GTK reports a new scale or allocation.
pub fn install(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    log_extent_error(apply_logical_inner_extent(&window));
    let extent_window = window.clone();
    window.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
        ) {
            log_extent_error(apply_logical_inner_extent(&extent_window));
        }
    });
}

fn current_display_environment() -> DisplayEnvironment {
    DisplayEnvironment {
        gdk_backend: std::env::var("GDK_BACKEND").ok(),
        display: std::env::var("DISPLAY").ok(),
        webkit_disable_dmabuf: std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").ok(),
    }
}

fn display_environment_patch(env: &DisplayEnvironment) -> DisplayEnvironmentPatch {
    let gdk_backend =
        if env.gdk_backend.is_none() && env.display.as_deref().is_some_and(|value| !value.is_empty()) {
            Some("x11")
        } else {
            None
        };
    let webkit_disable_dmabuf = if env.webkit_disable_dmabuf.is_none() {
        Some("1")
    } else {
        None
    };
    DisplayEnvironmentPatch {
        gdk_backend,
        webkit_disable_dmabuf,
    }
}

fn apply_display_environment_patch(patch: &DisplayEnvironmentPatch) {
    // SAFETY: `run()` calls this on the process main thread before Tauri, GTK, or worker threads start.
    unsafe {
        if let Some(value) = patch.gdk_backend {
            std::env::set_var("GDK_BACKEND", value);
        }
        if let Some(value) = patch.webkit_disable_dmabuf {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", value);
        }
    }
}

fn log_extent_error(result: Result<(), String>) {
    if let Err(error) = result {
        eprintln!("{error}");
    }
}

/// Grow the physical inner size when `inner_size / scale_factor` is below the configured CSS
/// minimum. Otherwise sidebar (232) plus inspector (280) consume the viewport.
pub fn apply_logical_inner_extent(window: &WebviewWindow) -> Result<(), String> {
    let scale = window
        .scale_factor()
        .map_err(|error| format!("failed to read the Infinite Viewer Linux window scale: {error}"))?;
    let inner = window
        .inner_size()
        .map_err(|error| format!("failed to read the Infinite Viewer Linux window size: {error}"))?;
    let Some((width, height)) = required_physical_inner_size(
        (inner.width, inner.height),
        scale,
        MIN_LOGICAL_INNER,
        DESIRED_LOGICAL_INNER,
    ) else {
        return Ok(());
    };
    let (min_width, min_height) = physical_from_logical(MIN_LOGICAL_INNER, scale);
    window
        .set_min_size(Some(Size::Physical(PhysicalSize::new(min_width, min_height))))
        .map_err(|error| format!("failed to set the Infinite Viewer Linux minimum window size: {error}"))?;
    window
        .set_size(Size::Physical(PhysicalSize::new(width, height)))
        .map_err(|error| format!("failed to set the Infinite Viewer Linux window size: {error}"))?;
    Ok(())
}

fn required_physical_inner_size(
    current_physical: (u32, u32),
    scale: f64,
    min_logical: (f64, f64),
    desired_logical: (f64, f64),
) -> Option<(u32, u32)> {
    let scale = normalized_scale(scale);
    let logical_width = f64::from(current_physical.0) / scale;
    let logical_height = f64::from(current_physical.1) / scale;
    if logical_width + 0.5 >= min_logical.0 && logical_height + 0.5 >= min_logical.1 {
        return None;
    }
    Some(physical_from_logical(desired_logical, scale))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "physical inner size is a positive CSS extent times a finite scale, then ceiled"
)]
fn physical_from_logical(logical: (f64, f64), scale: f64) -> (u32, u32) {
    let scale = normalized_scale(scale);
    (
        (logical.0 * scale).ceil().clamp(1.0, f64::from(u32::MAX)) as u32,
        (logical.1 * scale).ceil().clamp(1.0, f64::from(u32::MAX)) as u32,
    )
}

fn normalized_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DisplayEnvironment, MIN_LOGICAL_INNER, display_environment_patch, required_physical_inner_size,
    };

    #[test]
    fn identity_scale_keeps_the_configured_window() {
        assert_eq!(
            required_physical_inner_size((1_440, 900), 1.0, MIN_LOGICAL_INNER, (1_440.0, 900.0)),
            None
        );
    }

    #[test]
    fn hidpi_physical_config_is_promoted_to_logical_minimum() {
        assert_eq!(
            required_physical_inner_size((1_440, 900), 2.0, MIN_LOGICAL_INNER, (1_440.0, 900.0)),
            Some((2_880, 1_800))
        );
        assert_eq!(
            required_physical_inner_size((1_092, 700), 2.0, MIN_LOGICAL_INNER, (1_440.0, 900.0)),
            Some((2_880, 1_800))
        );
    }

    #[test]
    fn hidpi_window_already_at_logical_minimum_is_left_alone() {
        assert_eq!(
            required_physical_inner_size((2_048, 1_400), 2.0, MIN_LOGICAL_INNER, (1_440.0, 900.0)),
            None
        );
    }

    #[test]
    fn invalid_scale_is_treated_as_identity() {
        assert_eq!(
            required_physical_inner_size((1_440, 900), f64::NAN, MIN_LOGICAL_INNER, (1_440.0, 900.0)),
            None
        );
    }

    #[test]
    fn display_env_prefers_x11_when_a_display_exists_and_backend_is_unset() {
        let patch = display_environment_patch(&DisplayEnvironment {
            gdk_backend: None,
            display: Some(":0".to_owned()),
            webkit_disable_dmabuf: None,
        });
        assert_eq!(patch.gdk_backend, Some("x11"));
        assert_eq!(patch.webkit_disable_dmabuf, Some("1"));
    }

    #[test]
    fn display_env_does_not_override_explicit_backend_or_dmabuf() {
        let patch = display_environment_patch(&DisplayEnvironment {
            gdk_backend: Some("wayland".to_owned()),
            display: Some(":0".to_owned()),
            webkit_disable_dmabuf: Some("0".to_owned()),
        });
        assert_eq!(patch.gdk_backend, None);
        assert_eq!(patch.webkit_disable_dmabuf, None);
    }

    #[test]
    fn display_env_skips_x11_without_a_display() {
        let patch = display_environment_patch(&DisplayEnvironment {
            gdk_backend: None,
            display: None,
            webkit_disable_dmabuf: None,
        });
        assert_eq!(patch.gdk_backend, None);
        assert_eq!(patch.webkit_disable_dmabuf, Some("1"));
        let empty = display_environment_patch(&DisplayEnvironment {
            gdk_backend: None,
            display: Some(String::new()),
            webkit_disable_dmabuf: None,
        });
        assert_eq!(empty.gdk_backend, None);
    }
}
