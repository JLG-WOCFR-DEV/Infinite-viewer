//! macOS: an input-less, layer-hosting `NSView` inserted below GPUI's view inside the window's content view.
//!
//! GPUI's `CAMetalLayer` is non-opaque (transparent window background) and clears to alpha 0, so its untouched
//! viewport region shows our EDR `CAMetalLayer` through it. A transactional present sets
//! `presentsWithTransaction` and is driven from GPUI's paint on the main thread: whenever GPUI presents inside the
//! Core Animation transaction (live resize, `displayLayer:`), both layers land in one compositor commit.

use std::sync::atomic::{AtomicU64, Ordering};

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSView, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CAMetalLayer, CATransaction};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};

use crate::frames::NativeSyncInfo;
use crate::geometry::{LogicalRect, device_px};
use crate::surface::SurfaceError;
use crate::wgpu;

/// Every event-handling selector of the passive view bumps this. It must stay at zero.
static EVENTS_RECEIVED_BY_LAYER: AtomicU64 = AtomicU64::new(0);

fn bump() {
    EVENTS_RECEIVED_BY_LAYER.fetch_add(1, Ordering::Relaxed);
}

/// Input events the layer's view received since launch. Must stay at zero.
#[must_use]
pub fn layer_events() -> u64 {
    EVENTS_RECEIVED_BY_LAYER.load(Ordering::Relaxed)
}

define_class!(
    // SAFETY: NSView may be subclassed; the class adds no ivars and only overrides event and hit-test methods.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "InfiniteViewerViewportLayerView"]
    struct PassiveView;

    impl PassiveView {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            false
        }
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            false
        }
        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> bool {
            true
        }
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(rotateWithEvent:))]
        fn rotate(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {
            bump();
        }
        #[unsafe(method(keyUp:))]
        fn key_up(&self, _event: &NSEvent) {
            bump();
        }
    }
);

pub struct NativeLayer {
    // `layer` first, so it is released before the views it is hosted in.
    layer: Retained<CAMetalLayer>,
    view: Retained<PassiveView>,
    host_view: Retained<NSView>,
    content_view: Retained<NSView>,
    #[cfg_attr(
        not(any(feature = "autotest", feature = "transactional-host")),
        allow(
            dead_code,
            reason = "the main-thread marker is used by the driver and the host transaction request"
        )
    )]
    mtm: MainThreadMarker,
}

/// Autotest builds can switch the D5 request off (`VIEWPORT_SURFACE_HOST_TRANSACTION=off`) to measure the same binary
/// with and without it: with the request off, the patched GPUI behaves as upstream.
#[cfg(feature = "transactional-host")]
fn host_transaction_enabled() -> bool {
    #[cfg(feature = "autotest")]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| std::env::var("VIEWPORT_SURFACE_HOST_TRANSACTION").as_deref() != Ok("off"))
    }
    #[cfg(not(feature = "autotest"))]
    {
        true
    }
}

impl NativeLayer {
    /// Inserts the layer's view below GPUI's view in the window's content view.
    ///
    /// # Errors
    ///
    /// Returns [`SurfaceError::Platform`] off the main thread, or when the handle is not GPUI's live `NSView`.
    #[allow(
        unsafe_code,
        reason = "retain GPUI's NSView from its raw handle and ask AppKit for its superview, on the main thread"
    )]
    pub fn create(window: &(impl HasWindowHandle + HasDisplayHandle)) -> Result<Self, SurfaceError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            SurfaceError::Platform("the viewport layer must be created on the main thread".into())
        })?;
        let handle = window
            .window_handle()
            .map_err(|error| SurfaceError::Platform(format!("window handle: {error}")))?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err(SurfaceError::Platform("expected an AppKit window handle".into()));
        };
        // SAFETY: GPUI hands out its live NSView; retaining it keeps it alive for this layer's lifetime.
        let host_view: Retained<NSView> = unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }
            .ok_or_else(|| SurfaceError::Platform("GPUI returned a null NSView".into()))?;
        // SAFETY: `superview` is a plain property read on the main thread.
        let content_view = unsafe { host_view.superview() }
            .ok_or_else(|| SurfaceError::Platform("GPUI's view has no superview".into()))?;
        // SAFETY: `initWithFrame:` is NSView's designated initialiser.
        let view: Retained<PassiveView> =
            unsafe { msg_send![PassiveView::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let layer = CAMetalLayer::new();
        layer.setOpaque(true);
        layer.setPresentsWithTransaction(true);
        layer.setName(Some(&NSString::from_str("infinite-viewer-viewport")));
        // Layer-hosting view: set the layer before `wantsLayer`. AppKit then makes the view the layer's delegate,
        // which is how wgpu-hal finds the hosting window and screen for `display_hdr_info`.
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        content_view.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(&host_view));
        Ok(Self {
            layer,
            view,
            host_view,
            content_view,
            mtm,
        })
    }

    /// The `CAMetalLayer` for wgpu.
    ///
    /// # Errors
    ///
    /// Never on macOS; the signature matches the platforms that can fail.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the same signature as the platforms that can fail here"
    )]
    pub fn surface_target(&self) -> Result<wgpu::SurfaceTargetUnsafe, SurfaceError> {
        Ok(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
            Retained::as_ptr(&self.layer).cast_mut().cast(),
        ))
    }

    fn host_layer(&self) -> Option<Retained<CAMetalLayer>> {
        self.host_view.layer()?.downcast::<CAMetalLayer>().ok()
    }

    #[allow(
        clippy::needless_pass_by_ref_mut,
        reason = "the same API as the platforms that keep state here"
    )]
    pub fn sync_frame(&mut self, rect: LogicalRect, scale: f32) -> NativeSyncInfo {
        let content_height = self.content_view.bounds().size.height;
        let frame = NSRect::new(
            NSPoint::new(
                f64::from(rect.x),
                content_height - f64::from(rect.y) - f64::from(rect.height),
            ),
            NSSize::new(f64::from(rect.width), f64::from(rect.height)),
        );
        // A nested explicit transaction only flushes with the outermost implicit one, that is together with what
        // GPUI commits during this run-loop pass.
        let moved = self.view.frame() != frame;
        let rescaled = (self.layer.contentsScale() - f64::from(scale)).abs() > f64::EPSILON;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if moved {
            self.view.setFrame(frame);
        }
        if rescaled {
            self.layer.setContentsScale(f64::from(scale));
        }
        CATransaction::commit();
        let host = self.host_layer();
        #[cfg(feature = "transactional-host")]
        let host_transaction_requested = (moved || rescaled)
            && host
                .as_ref()
                .is_some_and(|host| self.request_host_transaction(host));
        #[cfg(not(feature = "transactional-host"))]
        let host_transaction_requested = false;
        NativeSyncInfo {
            host_transaction_requested,
            host_presents_with_transaction: host.as_ref().map(|layer| layer.presentsWithTransaction()),
            in_live_resize: self.host_view.inLiveResize(),
            host_device_size: host.map_or([0, 0], |layer| {
                let size = layer.drawableSize();
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "drawable sizes are small positive pixel counts"
                )]
                let (width, height) = (size.width as f32, size.height as f32);
                [device_px(width, 1.0), device_px(height, 1.0)]
            }),
        }
    }

    /// Asks GPUI to present this frame inside the Core Animation transaction, as this layer does when its geometry
    /// changes (D5). GPUI does so for `displayLayer:` frames only; for display-link frames (a layout change) the
    /// patched renderer honours its layer's flag (`third_party/gpui-pre-apple/PATCH.md`). The flag is cleared once
    /// the current main-queue pass ends: GPUI has presented by then, and a later `displayLayer:` frame sets and clears
    /// the flag itself. Returns false when GPUI already presents in the transaction.
    #[cfg(feature = "transactional-host")]
    fn request_host_transaction(&self, host: &Retained<CAMetalLayer>) -> bool {
        if host.presentsWithTransaction() || !host_transaction_enabled() {
            return false;
        }
        host.setPresentsWithTransaction(true);
        let pending = dispatch2::MainThreadBound::new(host.clone(), self.mtm);
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                pending.get(mtm).setPresentsWithTransaction(false);
            }
        });
        true
    }

    /// Nothing to flush: Core Animation commits with the run loop.
    #[allow(
        clippy::unused_self,
        clippy::needless_pass_by_ref_mut,
        reason = "the same API as the platforms that flush here"
    )]
    pub const fn after_present(&mut self) {}

    /// Transactional presents tie the drawable to the Core Animation commit of the current main-thread pass. They
    /// are wanted while GPUI changes geometry, and are an unnecessary main-thread stall otherwise.
    pub fn set_transactional(&self, on: bool) {
        if self.layer.presentsWithTransaction() != on {
            self.layer.setPresentsWithTransaction(on);
        }
    }

    /// Sibling order and layer flags, for evidence.
    #[must_use]
    pub fn describe(&self) -> serde_json::Value {
        let order: Vec<String> = self
            .content_view
            .subviews()
            .iter()
            .map(|view| {
                let class = view.class().name().to_string_lossy().into_owned();
                if std::ptr::eq(Retained::as_ptr(&view), Retained::as_ptr(&self.host_view)) {
                    format!("{class} (GPUI)")
                } else if std::ptr::eq(
                    Retained::as_ptr(&view),
                    Retained::as_ptr(&self.view).cast::<NSView>(),
                ) {
                    format!("{class} (viewport layer)")
                } else {
                    class
                }
            })
            .collect();
        let host = self.host_layer();
        serde_json::json!({
            "mechanism": "sibling NSView with a CAMetalLayer below GPUI's view",
            "content_view_subviews_back_to_front": order,
            "gpui_layer_opaque": host.as_ref().map(|layer| layer.isOpaque()),
            "gpui_layer_pixel_format": host.as_ref().map(|layer| layer.pixelFormat().0),
            "layer_opaque": self.layer.isOpaque(),
            "layer_wants_edr": self.layer.wantsExtendedDynamicRangeContent(),
            "layer_pixel_format": self.layer.pixelFormat().0,
            "layer_colorspace": self.layer.colorspace().map(|space| format!("{space:?}")),
            "layer_presents_with_transaction": self.layer.presentsWithTransaction(),
            "window_opaque": self.view.window().map(|window| window.isOpaque()),
        })
    }

    /// A handle for the automation driver, usable outside GPUI updates: resizing the window or dispatching events
    /// re-enters GPUI, which must not already be borrowed.
    ///
    /// # Errors
    ///
    /// Returns an error when the layer's view is not in a window.
    #[cfg(feature = "autotest")]
    pub fn driver(&self) -> Result<Driver, SurfaceError> {
        Ok(Driver {
            window: self
                .view
                .window()
                .ok_or_else(|| SurfaceError::Platform("the viewport layer is not in a window".into()))?,
            content_view: self.content_view.clone(),
            host_view: self.host_view.clone(),
            layer_view: Retained::into_super(self.view.clone()),
            mtm: self.mtm,
        })
    }
}

#[cfg(feature = "autotest")]
pub use driver::{Driver, display_inventory};

#[cfg(feature = "autotest")]
mod driver {
    use std::time::Duration;

    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, msg_send};
    use objc2_app_kit::{
        NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSScreen, NSView, NSWindow,
        NSWindowOcclusionState, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSSize, NSString};

    use crate::geometry::LogicalRect;
    use crate::platform::HitTestGrid;

    /// Scripted window and input control for the layer autotest. Never used by the product.
    #[derive(Clone)]
    pub struct Driver {
        pub(super) window: Retained<NSWindow>,
        pub(super) content_view: Retained<NSView>,
        pub(super) host_view: Retained<NSView>,
        pub(super) layer_view: Retained<NSView>,
        pub(super) mtm: MainThreadMarker,
    }

    impl Driver {
        /// Whether the process may post events to the window server (needed for real live-resize drags).
        #[must_use]
        pub fn can_post_events() -> bool {
            objc2_core_graphics::CGPreflightPostEventAccess()
        }

        /// Posts synthetic mouse, scroll and key events at `point` (GPUI logical coordinates, top-left origin)
        /// through the normal `NSApplication` and `NSWindow` dispatch, hit-testing included. Returns how many were
        /// sent. Pinch and rotate cannot be synthesised through public API.
        #[must_use]
        pub fn send_synthetic_input(&self, point: (f32, f32)) -> u64 {
            let content_height = self.content_view.bounds().size.height;
            let location = NSPoint::new(f64::from(point.0), content_height - f64::from(point.1));
            let number = self.window.windowNumber();
            let mut sent = 0;
            for kind in [
                NSEventType::MouseMoved,
                NSEventType::LeftMouseDown,
                NSEventType::LeftMouseDragged,
                NSEventType::LeftMouseUp,
                NSEventType::RightMouseDown,
                NSEventType::RightMouseUp,
                NSEventType::MouseMoved,
            ] {
                if let Some(event) = mouse_event(kind, location, number) {
                    self.window.sendEvent(&event);
                    sent += 1;
                }
            }
            // There is no public NSEvent constructor for scroll events, so build them from CGEvents.
            let main_height = NSScreen::screens(self.mtm)
                .firstObject()
                .map_or(0.0, |screen| screen.frame().size.height);
            for delta in [-3, 3, -1] {
                let Some(event) = objc2_core_graphics::CGEvent::new_scroll_wheel_event2(
                    None,
                    objc2_core_graphics::CGScrollEventUnit::Pixel,
                    1,
                    delta,
                    0,
                    0,
                ) else {
                    continue;
                };
                // A CGEvent-born NSEvent has no window, so AppKit reports its location flipped against the main
                // screen as `locationInWindow`. Encode the window point that way; NSWindow hit-tests it like a
                // real scroll.
                objc2_core_graphics::CGEvent::set_location(
                    Some(&event),
                    objc2_core_foundation::CGPoint::new(location.x, main_height - location.y),
                );
                if let Some(ns_event) = NSEvent::eventWithCGEvent(&event) {
                    self.window.sendEvent(&ns_event);
                    sent += 1;
                }
            }
            // Keys go to the first responder (GPUI's view). Codes 38 and 40 are `j` and `k` on both QWERTY and
            // AZERTY layouts, so no binding fires.
            let app = NSApplication::sharedApplication(self.mtm);
            for (kind, characters, code) in [
                (NSEventType::KeyDown, "j", 38u16),
                (NSEventType::KeyUp, "j", 38),
                (NSEventType::KeyDown, "k", 40),
                (NSEventType::KeyUp, "k", 40),
            ] {
                let characters = NSString::from_str(characters);
                if let Some(event) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    kind,
                    location,
                    NSEventModifierFlags::empty(),
                    0.0,
                    number,
                    None,
                    &characters,
                    &characters,
                    false,
                    code,
                ) {
                    app.sendEvent(&event);
                    sent += 1;
                }
            }
            sent
        }

        /// Asks `AppKit` which view it would deliver a mouse event to, for a 20×20 grid over `rect`.
        #[allow(unsafe_code, reason = "read the content view's superview on the main thread")]
        #[must_use]
        pub fn hit_test_grid(&self, rect: LogicalRect) -> HitTestGrid {
            // SAFETY: `superview` is a plain property read on the main thread.
            let Some(frame_view) = (unsafe { self.content_view.superview() }) else {
                return HitTestGrid::default();
            };
            let content_height = self.content_view.bounds().size.height;
            let mut grid = HitTestGrid::default();
            for row in 0..20u8 {
                for column in 0..20u8 {
                    let x = f64::from(rect.x) + f64::from(rect.width) * (f64::from(column) + 0.5) / 20.0;
                    let y = f64::from(rect.y) + f64::from(rect.height) * (f64::from(row) + 0.5) / 20.0;
                    let in_frame = self
                        .content_view
                        .convertPoint_toView(NSPoint::new(x, content_height - y), Some(&frame_view));
                    match frame_view.hitTest(in_frame) {
                        Some(view)
                            if std::ptr::eq(Retained::as_ptr(&view), Retained::as_ptr(&self.host_view)) =>
                        {
                            grid.gpui += 1;
                        }
                        Some(view)
                            if std::ptr::eq(Retained::as_ptr(&view), Retained::as_ptr(&self.layer_view)) =>
                        {
                            grid.layer += 1;
                        }
                        _ => grid.other += 1,
                    }
                }
            }
            grid
        }

        /// Programmatic resize of the content area (`setFrame:display:`), keeping the top edge in place.
        pub fn set_window_content_size(&self, width: f64, height: f64) {
            let mut frame = self.window.frame();
            let content = self.window.contentRectForFrameRect(frame);
            let chrome_height = frame.size.height - content.size.height;
            let top = frame.origin.y + frame.size.height;
            frame.size = NSSize::new(width, height + chrome_height);
            frame.origin.y = top - frame.size.height;
            self.window.setFrame_display(frame, true);
        }

        #[must_use]
        pub fn window_content_size(&self) -> (f64, f64) {
            let size = self.content_view.bounds().size;
            (size.width, size.height)
        }

        /// A real `AppKit` live resize: `mouseDown` on the bottom-right corner enters the window's own resize loop
        /// (`inLiveResize`), and a background thread paces `LeftMouseDragged` events into the queue that loop
        /// drains, out and back, then `LeftMouseUp`. Blocks inside that loop until the drag ends.
        #[allow(
            unsafe_code,
            reason = "-[NSApplication postEvent:atStart:] is documented as callable from secondary threads"
        )]
        pub fn live_resize_drag(
            &self,
            corner: (f64, f64),
            delta: (f64, f64),
            steps: u32,
            interval: Duration,
        ) {
            struct SendApplication(*const NSApplication);
            // SAFETY: only `postEvent:atStart:` is called through this pointer, which AppKit allows from any
            // thread; the shared application outlives the process.
            unsafe impl Send for SendApplication {}

            let frame = self.window.frame();
            let start = NSPoint::new(frame.size.width + corner.0, corner.1);
            let number = self.window.windowNumber();
            let application = SendApplication(Retained::as_ptr(&NSApplication::sharedApplication(self.mtm)));
            let steps = steps.max(1);
            let poster = std::thread::spawn(move || {
                let application = application;
                for step in 1..=steps {
                    std::thread::sleep(interval);
                    let t = f64::from(step) / f64::from(steps);
                    let k = 1.0 - 2.0f64.mul_add(t, -1.0).abs();
                    let at = NSPoint::new(delta.0.mul_add(k, start.x), delta.1.mul_add(-k, start.y));
                    if let Some(event) = mouse_event(NSEventType::LeftMouseDragged, at, number) {
                        // SAFETY: see the reason on this function.
                        let () = unsafe { msg_send![&*application.0, postEvent: &*event, atStart: false] };
                    }
                }
                std::thread::sleep(interval);
                if let Some(event) = mouse_event(NSEventType::LeftMouseUp, start, number) {
                    // SAFETY: see the reason on this function.
                    let () = unsafe { msg_send![&*application.0, postEvent: &*event, atStart: false] };
                }
            });
            if let Some(down) = mouse_event(NSEventType::LeftMouseDown, start, number) {
                self.window.sendEvent(&down);
            }
            if poster.join().is_err() {
                tracing::warn!("live-resize event poster panicked");
            }
        }

        /// Keeps the window key and visible above other apps: wgpu refuses drawables while the window is
        /// occluded, and GPUI throttles inactive windows.
        pub fn float_above_others(&self) {
            self.window.setLevel(objc2_app_kit::NSFloatingWindowLevel);
            self.window.orderFrontRegardless();
            #[allow(
                deprecated,
                reason = "the scripted run must take focus from the terminal that launched it"
            )]
            NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
            self.window.makeKeyAndOrderFront(None);
        }

        /// For the scripted run only: the window cannot be minimised. Another process that drives the desktop (an
        /// automation agent) minimised it mid-run in P1.9, and a minimised window gets no drawable, so the run
        /// measured nothing. The AX dump keeps the normal window, so its snapshot is unchanged.
        pub fn refuse_minimise(&self) {
            self.window
                .setStyleMask(self.window.styleMask() & !NSWindowStyleMask::Miniaturizable);
        }

        #[must_use]
        pub fn is_key(&self) -> bool {
            self.window.isKeyWindow()
        }

        #[must_use]
        pub fn occlusion_visible(&self) -> bool {
            self.window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible)
        }

        /// What `AppKit` says about the window and the app, to explain an occluded window: another Space, the
        /// window ordered out or minimised, the app hidden or deactivated.
        #[must_use]
        pub fn window_details(&self) -> serde_json::Value {
            let app = NSApplication::sharedApplication(self.mtm);
            // The bundle identifier of the app in front: which process took the foreground, not what it shows.
            let frontmost = objc2_app_kit::NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .and_then(|front| front.bundleIdentifier())
                .map(|identifier| identifier.to_string());
            serde_json::json!({
                "frontmost": frontmost,
                "on_active_space": self.window.isOnActiveSpace(),
                "ordered_in": self.window.isVisible(),
                "miniaturized": self.window.isMiniaturized(),
                "key": self.window.isKeyWindow(),
                "app_active": app.isActive(),
                "app_hidden": app.isHidden(),
            })
        }

        /// The window's `NSAccessibility` tree as `VoiceOver` reads it, `depth` levels deep and at most
        /// `max_children` children per node. The first query activates GPUI's `AccessKit` adapter, which builds
        /// the tree on its next frame: query once, wait for a frame, then query again.
        #[must_use]
        pub fn accessibility_tree(&self, depth: usize, max_children: usize) -> crate::platform::AxNode {
            crate::platform::macos_accessibility::node(&self.window, depth, max_children)
        }

        /// The element `VoiceOver` would announce as focused.
        #[must_use]
        pub fn accessibility_focus(&self) -> crate::platform::AxFocus {
            let application = NSApplication::sharedApplication(self.mtm);
            crate::platform::macos_accessibility::focus(&application)
        }

        /// Sends one key press (down and up) to the application, as the keyboard would: `code` is the virtual
        /// key code (48 is Tab), `characters` what it types.
        pub fn press_key(&self, code: u16, characters: &str, shift: bool) {
            let app = NSApplication::sharedApplication(self.mtm);
            let content_height = self.content_view.bounds().size.height;
            let location = NSPoint::new(1.0, content_height - 1.0);
            let modifiers = if shift {
                NSEventModifierFlags::Shift
            } else {
                NSEventModifierFlags::empty()
            };
            let characters = NSString::from_str(characters);
            for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
                if let Some(event) = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    kind,
                    location,
                    modifiers,
                    0.0,
                    self.window.windowNumber(),
                    None,
                    &characters,
                    &characters,
                    false,
                    code,
                ) {
                    app.sendEvent(&event);
                }
            }
        }
    }

    fn mouse_event(kind: NSEventType, location: NSPoint, window_number: isize) -> Option<Retained<NSEvent>> {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            location,
            NSEventModifierFlags::empty(),
            0.0,
            window_number,
            None,
            0,
            1,
            1.0,
        )
    }

    /// Names and EDR figures of every connected screen, for the machine identity of reports.
    #[must_use]
    pub fn display_inventory() -> serde_json::Value {
        let Some(mtm) = MainThreadMarker::new() else {
            return serde_json::Value::Null;
        };
        serde_json::Value::Array(
            NSScreen::screens(mtm)
                .iter()
                .map(|screen| {
                    let frame = screen.frame();
                    serde_json::json!({
                        "name": screen.localizedName().to_string(),
                        "points": [frame.size.width, frame.size.height],
                        "backing_scale": screen.backingScaleFactor(),
                        "edr_current": screen.maximumExtendedDynamicRangeColorComponentValue(),
                        "edr_potential": screen.maximumPotentialExtendedDynamicRangeColorComponentValue(),
                        "edr_reference": screen.maximumReferenceExtendedDynamicRangeColorComponentValue(),
                    })
                })
                .collect(),
        )
    }
}
