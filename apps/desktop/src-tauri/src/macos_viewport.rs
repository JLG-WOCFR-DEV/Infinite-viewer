use atlas_app::ViewportSyncPayload;
use objc2::MainThreadMarker;
use objc2_app_kit::NSView;
use tauri::WebviewWindow;

pub struct SurfaceGeometry {
    #[cfg(feature = "e2e")]
    physical_size: tauri::PhysicalSize<u32>,
    size: [f32; 2],
    origin: [f32; 2],
}

impl SurfaceGeometry {
    pub fn align(&self, payload: ViewportSyncPayload) -> ViewportSyncPayload {
        align_payload(payload, self.size, self.origin)
    }

    #[cfg(feature = "e2e")]
    pub const fn with_actual_extent(
        &self,
        mut snapshot: crate::viewport_host::ViewportE2eSurfaceSnapshot,
    ) -> crate::viewport_host::ViewportE2eSurfaceSnapshot {
        snapshot.actual_overlay_width = self.physical_size.width;
        snapshot.actual_overlay_height = self.physical_size.height;
        snapshot
    }
}

/// Align the Metal content-view surface with the `WebView`'s client rectangle.
/// Tauri's visible-titlebar workaround uses a full-size `NSView` for the window,
/// while `WKWebView`'s safe content starts below it. CSS `innerHeight` is not the size
/// of the native surface; using it stretches the drawable and clips the grid.
pub async fn sync_payload(
    window: &WebviewWindow,
    payload: ViewportSyncPayload,
) -> Result<ViewportSyncPayload, String> {
    let geometry = measure(window).await?;
    Ok(geometry.align(payload))
}

pub async fn measure(window: &WebviewWindow) -> Result<SurfaceGeometry, String> {
    let native_window = window.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    window
        .with_webview(move |webview| {
            let result = measure_on_main_thread(&native_window, webview.inner());
            let _sent = sender.send(result);
        })
        .map_err(|error| format!("failed to measure the macOS viewport: {error}"))?;
    receiver
        .await
        .map_err(|error| format!("macOS viewport measurement did not complete: {error}"))?
}

#[allow(
    unsafe_code,
    reason = "read Tauri's borrowed Metal-hosting NSView only on the main thread"
)]
fn measure_on_main_thread(
    window: &WebviewWindow,
    webview_pointer: *mut std::ffi::c_void,
) -> Result<SurfaceGeometry, String> {
    let _main_thread =
        MainThreadMarker::new().ok_or("native viewport measurement requires the main thread")?;
    let pointer = window
        .ns_view()
        .map_err(|error| error.to_string())?
        .cast::<NSView>();
    // SAFETY: Tauri owns this live NSView for the callback's duration. The pointer
    // is used synchronously on the main thread and never stored or transferred.
    let view = unsafe { pointer.as_ref() }.ok_or("Tauri returned a null native view")?;
    // SAFETY: with_webview lends this live WKWebView on the main thread. It is
    // an NSView subclass; this reference remains local to the callback.
    let webview =
        unsafe { webview_pointer.cast::<NSView>().as_ref() }.ok_or("Tauri returned a null webview")?;
    let bounds = view.bounds();
    let scale = window.scale_factor().map_err(|error| error.to_string())?;
    let physical_size =
        tauri::LogicalSize::new(bounds.size.width, bounds.size.height).to_physical::<u32>(scale);
    let size = physical_size.to_logical::<f32>(scale);
    // WKWebView can fill the titlebar area while insetting its CSS viewport.
    // Convert its unobscured content into the Metal host's coordinate system.
    let frame = webview.convertRect_toView(webview.safeAreaRect(), Some(view));
    let top = if view.isFlipped() {
        frame.origin.y - bounds.origin.y
    } else {
        bounds.origin.y + bounds.size.height - frame.origin.y - frame.size.height
    };
    let origin = tauri::LogicalPosition::new(frame.origin.x - bounds.origin.x, top).cast::<f32>();
    Ok(SurfaceGeometry {
        #[cfg(feature = "e2e")]
        physical_size,
        size: [size.width, size.height],
        origin: [origin.x, origin.y],
    })
}

fn align_payload(
    mut payload: ViewportSyncPayload,
    surface_size: [f32; 2],
    webview_origin: [f32; 2],
) -> ViewportSyncPayload {
    payload.window_width = surface_size[0];
    payload.window_height = surface_size[1];
    payload.viewport.x += webview_origin[0];
    payload.viewport.y += webview_origin[1];
    payload
}

#[cfg(test)]
mod tests {
    use super::align_payload;
    use atlas_app::{PhotoBackground, ThemeMode, ViewportRect, ViewportSyncPayload};
    use viewport_engine::LayoutMode;

    fn payload() -> ViewportSyncPayload {
        ViewportSyncPayload {
            window_width: 1_440.0,
            window_height: 868.0,
            viewport: ViewportRect {
                x: 216.0,
                y: 48.0,
                width: 944.0,
                height: 640.0,
            },
            dpi_scale: 1.0,
            layout_mode: LayoutMode::Focus,
            theme: ThemeMode::Dark,
            photo_background: PhotoBackground::Theme,
            instance_count: 1,
            reduced_motion: false,
        }
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "integer CSS coordinates and unchanged dimensions must be preserved exactly"
    )]
    fn titlebar_offsets_the_viewport_without_scaling_the_image() {
        let original = payload();
        let aligned = align_payload(original.clone(), [1_440.0, 900.0], [0.0, 32.0]);
        assert_eq!([aligned.window_width, aligned.window_height], [1_440.0, 900.0]);
        assert_eq!([aligned.viewport.x, aligned.viewport.y], [216.0, 80.0]);
        assert_eq!(aligned.viewport.width, original.viewport.width);
        assert_eq!(aligned.viewport.height, original.viewport.height);
        // The first grid row begins 16 CSS pixels below the visible image stage.
        assert_eq!(aligned.viewport.y + 16.0, 96.0);
    }

    #[test]
    fn fullscreen_does_not_retain_a_titlebar_inset() {
        let original = payload();
        let aligned = align_payload(original.clone(), [1_440.0, 900.0], [0.0, 0.0]);
        assert_eq!(aligned.viewport, original.viewport);
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "integer CSS coordinates and DPI must be preserved exactly, without rescaling"
    )]
    fn retina_and_inset_webviews_keep_css_camera_dimensions() {
        let mut original = payload();
        original.dpi_scale = 2.0;
        let aligned = align_payload(original.clone(), [1_440.0, 900.0], [10.0, 32.0]);
        assert_eq!([aligned.viewport.x, aligned.viewport.y], [226.0, 80.0]);
        assert_eq!(aligned.dpi_scale, 2.0);
        assert_eq!(aligned.viewport.width, original.viewport.width);
        assert_eq!(aligned.viewport.height, original.viewport.height);
    }
}
