//! Linux / Wayland: a `wl_subsurface` of GPUI's `wl_surface`, placed below its parent, with an empty input region.
//!
//! - Layering: GPUI clears its surface to alpha 0 over the viewport; the compositor blends the parent over the child.
//! - Input: with an empty input region the compositor never gives the child pointer or touch focus; keyboard focus
//!   is per toplevel and stays GPUI's.
//! - Sync: the subsurface position is parent-committed state. In sync mode, our buffer commits are cached until
//!   GPUI's next parent commit, so geometry and content land atomically with the chrome: the transactional present.
//!   Outside geometry changes the subsurface is desynchronised, so engine frames show without a GPUI commit.
//! - Fractional scale: buffers are in device pixels; `wp_viewport.set_destination` maps them onto the logical rect.
//! - HDR: Vulkan advertises HDR colour spaces only when the driver exposes `VK_EXT_swapchain_colorspace` for Wayland
//!   (compositor with `wp_color_management_v1`, recent Mesa or NVIDIA). Otherwise negotiation falls back to SDR.
//! - X11 has no child-below-parent primitive: `create` returns [`SurfaceError::Unsupported`] and the viewport
//!   renders inside GPUI in SDR.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::NonNull;

use raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle,
    WaylandWindowHandle,
};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::protocol::{
    wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry, wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface, wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};

use crate::frames::NativeSyncInfo;
use crate::geometry::LogicalRect;
use crate::surface::SurfaceError;
use crate::wgpu;

/// The child surface has an empty input region and binds no seat: it receives nothing.
#[must_use]
pub const fn layer_events() -> u64 {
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
        queue: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), queue, ())),
                "wl_subcompositor" => state.subcompositor = Some(registry.bind(name, 1, queue, ())),
                "wp_viewporter" => state.viewporter = Some(registry.bind(name, 1, queue, ())),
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
    display: NonNull<c_void>,
    last: Option<(LogicalRect, f32)>,
    sync_mode: Cell<bool>,
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "logical window coordinates fit in i32 after rounding"
)]
const fn whole(value: f32) -> i32 {
    value.round() as i32
}

impl NativeLayer {
    /// Creates a child `wl_surface` below GPUI's surface, on GPUI's display connection.
    ///
    /// # Errors
    ///
    /// Returns [`SurfaceError::Unsupported`] in an X11 session, and [`SurfaceError::Platform`] when the compositor
    /// lacks a required global or the handles are not GPUI's.
    #[allow(
        unsafe_code,
        reason = "wrap GPUI's foreign wl_display and wl_surface, which outlive this layer"
    )]
    pub fn create(window: &(impl HasWindowHandle + HasDisplayHandle)) -> Result<Self, SurfaceError> {
        let platform =
            |what: &str, error: &dyn std::fmt::Display| SurfaceError::Platform(format!("{what}: {error}"));
        let display = window
            .display_handle()
            .map_err(|error| platform("display handle", &error))?;
        let handle = window
            .window_handle()
            .map_err(|error| platform("window handle", &error))?;
        let (display_ptr, parent_ptr) = match (display.as_raw(), handle.as_raw()) {
            (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) => {
                (display.display, window.surface)
            }
            (RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_), _) => {
                return Err(SurfaceError::Unsupported(
                    "X11 session: no below-parent native child exists".into(),
                ));
            }
            (display, window) => {
                return Err(SurfaceError::Platform(format!(
                    "unsupported Linux handles {display:?} / {window:?}"
                )));
            }
        };
        // SAFETY: GPUI's wl_display outlives this layer, which is dropped with the view that owns it. The foreign
        // display is never closed here.
        let backend = unsafe { Backend::from_foreign_display(display_ptr.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let mut queue = connection.new_event_queue();
        let queue_handle = queue.handle();
        let _registry = connection.display().get_registry(&queue_handle, ());
        let mut globals = Globals::default();
        queue
            .roundtrip(&mut globals)
            .map_err(|error| platform("registry roundtrip", &error))?;
        let compositor = globals
            .compositor
            .clone()
            .ok_or_else(|| SurfaceError::Platform("the compositor has no wl_compositor".into()))?;
        let subcompositor = globals
            .subcompositor
            .clone()
            .ok_or_else(|| SurfaceError::Platform("the compositor has no wl_subcompositor".into()))?;
        // SAFETY: `parent_ptr` is GPUI's live wl_surface proxy on this display.
        let parent_id = unsafe { ObjectId::from_ptr(WlSurface::interface(), parent_ptr.as_ptr().cast()) }
            .map_err(|error| platform("GPUI wl_surface", &error))?;
        let parent = WlSurface::from_id(&connection, parent_id)
            .map_err(|error| platform("GPUI wl_surface", &error))?;
        let surface = compositor.create_surface(&queue_handle, ());
        let empty = compositor.create_region(&queue_handle, ());
        surface.set_input_region(Some(&empty));
        empty.destroy();
        let subsurface = subcompositor.get_subsurface(&surface, &parent, &queue_handle, ());
        subsurface.place_below(&parent);
        subsurface.set_desync();
        let viewport = globals
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&surface, &queue_handle, ()));
        surface.commit();
        connection.flush().map_err(|error| platform("flush", &error))?;
        Ok(Self {
            viewport,
            subsurface,
            surface,
            parent,
            connection,
            queue,
            globals,
            display: display_ptr,
            last: None,
            sync_mode: Cell::new(false),
        })
    }

    /// Raw Wayland handles of the child surface for wgpu.
    ///
    /// # Errors
    ///
    /// Returns [`SurfaceError::Platform`] when the child surface has no proxy.
    pub fn surface_target(&self) -> Result<wgpu::SurfaceTargetUnsafe, SurfaceError> {
        let surface = NonNull::new(self.surface.id().as_ptr().cast::<c_void>())
            .ok_or_else(|| SurfaceError::Platform("the child wl_surface has no proxy".into()))?;
        Ok(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::Wayland(WaylandDisplayHandle::new(self.display))),
            raw_window_handle: RawWindowHandle::Wayland(WaylandWindowHandle::new(surface)),
        })
    }

    pub fn sync_frame(&mut self, rect: LogicalRect, scale: f32) -> NativeSyncInfo {
        let changed = self.last != Some((rect, scale));
        if changed {
            self.subsurface.set_position(whole(rect.x), whole(rect.y));
            if let Some(viewport) = &self.viewport {
                viewport.set_destination(whole(rect.width).max(1), whole(rect.height).max(1));
            } else {
                self.surface.set_buffer_scale(whole(scale).max(1));
            }
            self.last = Some((rect, scale));
        }
        if let Err(error) = self.connection.flush() {
            tracing::warn!(%error, "Wayland flush failed");
        }
        NativeSyncInfo {
            host_presents_with_transaction: Some(self.sync_mode.get()),
            in_live_resize: false,
            host_device_size: [0, 0],
            host_transaction_requested: false,
        }
    }

    pub fn after_present(&mut self) {
        if let Err(error) = self.queue.dispatch_pending(&mut self.globals) {
            tracing::warn!(%error, "Wayland dispatch failed");
        }
        if let Err(error) = self.connection.flush() {
            tracing::warn!(%error, "Wayland flush failed");
        }
    }

    /// Sync mode holds our next present until GPUI commits the parent; desync shows it immediately.
    pub fn set_transactional(&self, on: bool) {
        if self.sync_mode.get() == on {
            return;
        }
        if on {
            self.subsurface.set_sync();
        } else {
            self.subsurface.set_desync();
        }
        self.sync_mode.set(on);
    }

    #[must_use]
    pub fn describe(&self) -> serde_json::Value {
        serde_json::json!({
            "mechanism": "wl_subsurface below GPUI's wl_surface, empty input region",
            "viewporter": self.viewport.is_some(),
            "parent_surface_id": self.parent.id().protocol_id(),
            "child_surface_id": self.surface.id().protocol_id(),
        })
    }

    /// A stub driver: the scripted autotest is not implemented on Linux.
    ///
    /// # Errors
    ///
    /// Never; the signature matches macOS, where it can fail.
    #[cfg(feature = "autotest")]
    #[allow(
        clippy::unnecessary_wraps,
        clippy::unused_self,
        reason = "the same signature as macOS, where it can fail"
    )]
    pub const fn driver(&self) -> Result<Driver, SurfaceError> {
        Ok(Driver)
    }
}

/// The scripted driver is not implemented on Linux; manual checks L1–L7 apply.
#[cfg(feature = "autotest")]
#[derive(Clone)]
pub struct Driver;

#[cfg(feature = "autotest")]
#[allow(clippy::unused_self, reason = "the same API as the macOS driver")]
impl Driver {
    #[must_use]
    pub const fn can_post_events() -> bool {
        false
    }

    #[must_use]
    pub const fn send_synthetic_input(&self, _point: (f32, f32)) -> u64 {
        0
    }

    #[must_use]
    pub fn hit_test_grid(&self, _rect: LogicalRect) -> crate::platform::HitTestGrid {
        crate::platform::HitTestGrid::default()
    }

    pub const fn set_window_content_size(&self, _width: f64, _height: f64) {}

    #[must_use]
    pub const fn window_content_size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }

    pub const fn live_resize_drag(
        &self,
        _corner: (f64, f64),
        _delta: (f64, f64),
        _steps: u32,
        _interval: std::time::Duration,
    ) {
    }

    /// Minimising is covered by the manual checks here; the macOS driver refuses it during the scripted run.
    pub const fn refuse_minimise(&self) {}

    pub const fn float_above_others(&self) {}

    #[must_use]
    pub const fn is_key(&self) -> bool {
        false
    }

    #[must_use]
    pub const fn occlusion_visible(&self) -> bool {
        true
    }
}
