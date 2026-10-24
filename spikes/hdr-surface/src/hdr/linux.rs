//! Linux / Wayland: a `wl_subsurface` of GPUI's `wl_surface`, placed *below* its parent
//! (`place_below(parent)` is allowed for the parent itself), with an empty input region.
//!
//! * Layering: GPUI clears its surface to alpha 0 where the viewport is (transparent window
//!   background), the compositor blends the parent over our child.
//! * Input: an empty input region means the compositor never targets the child with pointer or
//!   touch focus; keyboard focus is per toplevel, which stays GPUI's.
//! * Sync: subsurface position is parent-committed state, and in *sync* mode our buffer commits
//!   are cached until GPUI's next parent commit, i.e. geometry and content land atomically with the
//!   chrome (the Wayland counterpart of macOS `presentsWithTransaction`). Outside geometry
//!   changes we switch to *desync* so engine-owned frames show without a GPUI commit.
//! * Fractional scale: buffer size is device pixels; `wp_viewport.set_destination` maps it onto
//!   the logical rect.
//! * HDR: wgpu/Vulkan only advertises HDR colour spaces when the driver exposes
//!   `VK_EXT_swapchain_colorspace` for Wayland, which Mesa does when the compositor speaks
//!   `wp_color_management_v1`. Otherwise the negotiation in `mod.rs` falls back to SDR.
//! * X11: no below-parent child exists; `create` returns an error and the app stays SDR-only
//!   (the fallback is rendering into GPUI itself, see REPORT.md).

use std::ffi::c_void;

use raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::protocol::{
    wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry, wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface, wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};

use super::{LogicalRect, NativeSyncInfo};

/// The child surface has an empty input region and we bind no seat: it receives nothing.
pub fn layer_events() -> u64 {
    0
}

#[derive(Default)]
struct Globals {
    compositor: Option<WlCompositor>,
    subcompositor: Option<WlSubcompositor>,
    viewporter: Option<WpViewporter>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Globals {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_subcompositor" => state.subcompositor = Some(registry.bind(name, 1, qh, ())),
                "wp_viewporter" => state.viewporter = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

delegate_noop!(Globals: ignore WlCompositor);
delegate_noop!(Globals: ignore WlSubcompositor);
delegate_noop!(Globals: ignore WlSurface);
delegate_noop!(Globals: ignore WlSubsurface);
delegate_noop!(Globals: ignore WlRegion);
delegate_noop!(Globals: ignore WpViewporter);
delegate_noop!(Globals: ignore WpViewport);

pub struct NativeLayer {
    viewport: Option<WpViewport>,
    subsurface: WlSubsurface,
    surface: WlSurface,
    parent: WlSurface,
    connection: Connection,
    queue: EventQueue<Globals>,
    globals: Globals,
    display_ptr: *mut c_void,
    last: Option<(LogicalRect, f32)>,
    sync_mode: std::cell::Cell<bool>,
}

impl NativeLayer {
    pub fn create(window: &gpui::Window) -> Result<Self, String> {
        let display = HasDisplayHandle::display_handle(window).map_err(|error| format!("display_handle: {error}"))?;
        let handle = HasWindowHandle::window_handle(window).map_err(|error| format!("window_handle: {error}"))?;
        let (display_ptr, parent_ptr) = match (display.as_raw(), handle.as_raw()) {
            (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) => (d.display.as_ptr(), w.surface.as_ptr()),
            (RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_), _) => {
                return Err("X11 session: no below-parent native child exists; SDR fallback (render inside GPUI)".to_owned());
            }
            other => return Err(format!("unsupported Linux handles {other:?}")),
        };
        // SAFETY: GPUI's wl_display and wl_surface outlive this layer (the layer is dropped with
        // the GPUI view that owns it). We never close the foreign display.
        let backend = unsafe { Backend::from_foreign_display(display_ptr.cast()) };
        let connection = Connection::from_backend(backend);
        let mut queue = connection.new_event_queue();
        let qh = queue.handle();
        let _registry = connection.display().get_registry(&qh, ());
        let mut globals = Globals::default();
        queue.roundtrip(&mut globals).map_err(|error| format!("registry roundtrip: {error}"))?;
        let compositor = globals.compositor.clone().ok_or("no wl_compositor")?;
        let subcompositor = globals.subcompositor.clone().ok_or("no wl_subcompositor")?;

        let parent_id = unsafe { ObjectId::from_ptr(WlSurface::interface(), parent_ptr.cast()) }
            .map_err(|error| format!("GPUI wl_surface: {error}"))?;
        let parent = WlSurface::from_id(&connection, parent_id).map_err(|error| format!("GPUI wl_surface: {error}"))?;
        let surface = compositor.create_surface(&qh, ());
        let empty = compositor.create_region(&qh, ());
        surface.set_input_region(Some(&empty));
        empty.destroy();
        let subsurface = subcompositor.get_subsurface(&surface, &parent, &qh, ());
        subsurface.place_below(&parent);
        subsurface.set_desync();
        let viewport = globals.viewporter.as_ref().map(|viewporter| viewporter.get_viewport(&surface, &qh, ()));
        surface.commit();
        connection.flush().map_err(|error| format!("flush: {error}"))?;
        Ok(Self {
            viewport,
            subsurface,
            surface,
            parent,
            connection,
            queue,
            globals,
            display_ptr,
            last: None,
            sync_mode: std::cell::Cell::new(false),
        })
    }

    pub fn surface_target(&self) -> wgpu::SurfaceTargetUnsafe {
        let display = WaylandDisplayHandle::new(std::ptr::NonNull::new(self.display_ptr).expect("display"));
        let surface = WaylandWindowHandle::new(
            std::ptr::NonNull::new(self.surface.id().as_ptr().cast::<c_void>()).expect("surface"),
        );
        wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::Wayland(display)),
            raw_window_handle: RawWindowHandle::Wayland(surface),
        }
    }

    pub fn sync_frame(&mut self, rect: LogicalRect, scale: f32) -> NativeSyncInfo {
        let changed = self.last != Some((rect, scale));
        // Sync mode while geometry changes: our next present is held until GPUI commits the parent.
        if changed != self.sync_mode.get() {
            self.set_transactional(changed);
        }
        if changed {
            self.subsurface.set_position(rect.x.round() as i32, rect.y.round() as i32);
            if let Some(viewport) = &self.viewport {
                viewport.set_destination(rect.width.round().max(1.0) as i32, rect.height.round().max(1.0) as i32);
            } else {
                self.surface.set_buffer_scale(scale.round().max(1.0) as i32);
            }
            self.last = Some((rect, scale));
        }
        let _ = self.connection.flush();
        NativeSyncInfo {
            host_presents_with_transaction: Some(self.sync_mode.get()),
            in_live_resize: false,
            host_device_size: [0, 0],
        }
    }

    pub fn after_present(&mut self) {
        let _ = self.queue.dispatch_pending(&mut self.globals);
        let _ = self.connection.flush();
    }

    pub fn set_transactional(&self, on: bool) {
        if on {
            self.subsurface.set_sync();
        } else {
            self.subsurface.set_desync();
        }
        self.sync_mode.set(on);
    }

    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "mechanism": "wl_subsurface below GPUI's wl_surface, empty input region",
            "viewporter": self.viewport.is_some(),
            "parent_surface_id": self.parent.id().protocol_id(),
            "child_surface_id": self.surface.id().protocol_id(),
        })
    }

    pub fn driver(&self) -> Driver {
        Driver
    }
}

/// The scripted driver is macOS-only; on Linux the manual protocol in REPORT.md applies.
#[derive(Clone)]
pub struct Driver;

impl Driver {
    pub fn can_post_events() -> bool {
        false
    }

    pub fn send_synthetic_input(&self, _point: (f32, f32)) -> u64 {
        0
    }

    pub fn hit_test_grid(&self, _rect: LogicalRect, _host: &NativeLayer) -> (u32, u32, u32) {
        (0, 0, 0)
    }

    pub fn live_resize_drag(&self, _corner: (f64, f64), _dx: f64, _dy: f64, _steps: u32, _interval: std::time::Duration) {}

    pub fn float_above_others(&self) {}

    pub fn is_key(&self) -> bool {
        false
    }

    pub fn occlusion_visible(&self) -> bool {
        true
    }

    pub fn set_window_content_size(&self, _width: f64, _height: f64) {}

    pub fn window_content_size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
}
