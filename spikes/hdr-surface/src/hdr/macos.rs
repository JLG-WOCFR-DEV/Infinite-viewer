//! macOS: an input-less, layer-hosting NSView inserted *below* GPUI's view inside the window's
//! content view. GPUI's CAMetalLayer is made non-opaque (transparent window background) and
//! clears to alpha 0, so its untouched viewport region shows our EDR `CAMetalLayer` through it.
//!
//! Synchronisation: our layer uses `presentsWithTransaction = YES` and is moved/presented from
//! GPUI's paint phase on the main thread. Whenever GPUI itself presents inside the CA transaction
//! (it does during live resize and `displayLayer:`), both layers land in one compositor commit.

use std::sync::atomic::{AtomicU64, Ordering};

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSView, NSWindow, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CAMetalLayer, CATransaction};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{LogicalRect, NativeSyncInfo};

/// Every event-handling selector of the passive view bumps this. It must stay at zero.
pub static EVENTS_RECEIVED_BY_LAYER: AtomicU64 = AtomicU64::new(0);

fn bump() {
    EVENTS_RECEIVED_BY_LAYER.fetch_add(1, Ordering::Relaxed);
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "HdrSpikePassiveView"]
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
    // Keep `layer` first so it is released before the views it is hosted in.
    layer: Retained<CAMetalLayer>,
    view: Retained<PassiveView>,
    host_view: Retained<NSView>,
    content_view: Retained<NSView>,
    mtm: MainThreadMarker,
}

impl NativeLayer {
    pub fn create(window: &gpui::Window) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("NativeLayer::create must run on the main thread")?;
        let handle = HasWindowHandle::window_handle(window).map_err(|error| format!("window_handle: {error}"))?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err("expected an AppKit window handle".to_owned());
        };
        // SAFETY: GPUI hands out its live NSView; we retain it for our own lifetime.
        let host_view: Retained<NSView> =
            unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }.ok_or("null GPUI NSView")?;
        let content_view = unsafe { host_view.superview() }.ok_or("GPUI view has no superview")?;

        let view: Retained<PassiveView> =
            unsafe { msg_send![PassiveView::alloc(mtm), initWithFrame: NSRect::ZERO] };
        let layer = CAMetalLayer::new();
        layer.setOpaque(true);
        layer.setPresentsWithTransaction(true);
        layer.setName(Some(&NSString::from_str("hdr-surface-spike")));
        // Layer-hosting view: set the layer before turning on wantsLayer. AppKit makes the view the
        // layer's delegate, which is what wgpu-hal uses to find the hosting NSWindow/NSScreen
        // for `display_hdr_info`.
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        content_view.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(&host_view));
        Ok(Self { layer, view, host_view, content_view, mtm })
    }

    pub fn surface_target(&self) -> wgpu::SurfaceTargetUnsafe {
        wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(Retained::as_ptr(&self.layer).cast_mut().cast())
    }

    fn host_layer(&self) -> Option<Retained<CAMetalLayer>> {
        let layer = self.host_view.layer()?;
        layer.downcast::<CAMetalLayer>().ok()
    }

    pub fn sync_frame(&mut self, rect: LogicalRect, scale: f32) -> NativeSyncInfo {
        let content_height = self.content_view.bounds().size.height;
        let frame = NSRect::new(
            NSPoint::new(f64::from(rect.x), content_height - f64::from(rect.y) - f64::from(rect.height)),
            NSSize::new(f64::from(rect.width), f64::from(rect.height)),
        );
        // Nested explicit transaction: it only flushes with the outermost (implicit) transaction,
        // i.e. together with whatever GPUI commits during this run-loop pass.
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if self.view.frame() != frame {
            self.view.setFrame(frame);
        }
        if (self.layer.contentsScale() - f64::from(scale)).abs() > f64::EPSILON {
            self.layer.setContentsScale(f64::from(scale));
        }
        CATransaction::commit();
        let host = self.host_layer();
        NativeSyncInfo {
            host_presents_with_transaction: host.as_ref().map(|layer| layer.presentsWithTransaction()),
            in_live_resize: self.host_view.inLiveResize(),
            host_device_size: host.map_or([0, 0], |layer| {
                let size = layer.drawableSize();
                [size.width as u32, size.height as u32]
            }),
        }
    }

    /// Nothing to flush: CoreAnimation commits with the run loop.
    pub fn after_present(&mut self) {}

    /// Transactional presents tie our drawable to the CA commit of the current main-thread pass.
    /// Wanted while GPUI changes geometry; unnecessary (and a main-thread stall) otherwise.
    pub fn set_transactional(&self, on: bool) {
        self.layer.setPresentsWithTransaction(on);
    }

    /// Native diagnostics for the report: the sibling order and layer flags.
    pub fn describe(&self) -> serde_json::Value {
        let subviews = self.content_view.subviews();
        let order: Vec<String> = subviews
            .iter()
            .map(|view| {
                let class = view.class().name().to_string_lossy().into_owned();
                if std::ptr::eq(Retained::as_ptr(&view), Retained::as_ptr(&self.host_view)) {
                    format!("{class} (GPUI)")
                } else if std::ptr::eq(Retained::as_ptr(&view), Retained::as_ptr(&self.view).cast::<NSView>()) {
                    format!("{class} (HDR layer)")
                } else {
                    class
                }
            })
            .collect();
        let host = self.host_layer();
        serde_json::json!({
            "content_view_subviews_back_to_front": order,
            "gpui_layer_opaque": host.as_ref().map(|layer| layer.isOpaque()),
            "gpui_layer_pixel_format": host.as_ref().map(|layer| layer.pixelFormat().0),
            "hdr_layer_opaque": self.layer.isOpaque(),
            "hdr_layer_wants_edr": self.layer.wantsExtendedDynamicRangeContent(),
            "hdr_layer_pixel_format": self.layer.pixelFormat().0,
            "hdr_layer_colorspace": self.layer.colorspace().map(|cs| format!("{cs:?}")),
            "hdr_layer_presents_with_transaction": self.layer.presentsWithTransaction(),
            "window_opaque": self.view.window().map(|window| window.isOpaque()),
        })
    }

    /// A handle for the automation driver, usable outside GPUI `update` calls (resizing the
    /// window or dispatching events re-enters GPUI, which must not already be borrowed).
    pub fn driver(&self) -> Driver {
        Driver {
            window: self.view.window().expect("HDR view is in a window"),
            content_view: self.content_view.clone(),
            mtm: self.mtm,
        }
    }

}

#[derive(Clone)]
pub struct Driver {
    window: Retained<NSWindow>,
    content_view: Retained<NSView>,
    mtm: MainThreadMarker,
}

impl Driver {
    /// Posts synthetic AppKit events at `point` (GPUI logical coordinates, top-left origin) through
    /// the normal NSApplication/NSWindow dispatch (hit-testing included). Returns how many were
    /// sent. Pinch/rotate gestures cannot be synthesised through public API.
    pub fn send_synthetic_input(&self, point: (f32, f32)) -> u64 {
        let window = &self.window;
        let content_height = self.content_view.bounds().size.height;
        let location = NSPoint::new(f64::from(point.0), content_height - f64::from(point.1));
        let number = window.windowNumber();
        let app = NSApplication::sharedApplication(self.mtm);
        let mut sent = 0;
        let groups = std::env::var("SPIKE_INPUT").unwrap_or_else(|_| "mouse,scroll,keys".to_owned());
        let mouse = |kind: NSEventType| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                location,
                NSEventModifierFlags::empty(),
                0.0,
                number,
                None,
                0,
                1,
                1.0,
            )
        };
        for kind in if groups.contains("mouse") { &[
            NSEventType::MouseMoved,
            NSEventType::LeftMouseDown,
            NSEventType::LeftMouseDragged,
            NSEventType::LeftMouseUp,
            NSEventType::RightMouseDown,
            NSEventType::RightMouseUp,
            NSEventType::MouseMoved,
        ][..] } else { &[][..] } {
            let kind = *kind;
            if let Some(event) = mouse(kind) {
                window.sendEvent(&event);
                sent += 1;
            }
        }
        // Scroll: there is no public NSEvent constructor, so build it from a CGEvent.
        let main_height = objc2_app_kit::NSScreen::screens(self.mtm)
            .firstObject()
            .map_or(0.0, |screen| screen.frame().size.height);
        for delta in if groups.contains("scroll") { &[-3, 3, -1][..] } else { &[][..] } {
            let delta = *delta;
            let event = {
                objc2_core_graphics::CGEvent::new_scroll_wheel_event2(
                    None,
                    objc2_core_graphics::CGScrollEventUnit::Pixel,
                    1,
                    delta,
                    0,
                    0,
                )
            };
            if let Some(event) = event {
                // A CGEvent-born NSEvent has no window, so AppKit reports its CG location (flipped
                // against the main screen) as `locationInWindow`. Encode the window-relative point
                // that way, then hand it to the window: NSWindow hit-tests it like a real scroll.
                objc2_core_graphics::CGEvent::set_location(
                    Some(&event),
                    objc2_core_foundation::CGPoint::new(location.x, main_height - location.y),
                );
                if let Some(ns_event) = NSEvent::eventWithCGEvent(&event) {
                    window.sendEvent(&ns_event);
                    sent += 1;
                }
            }
        }
        // Keys go to the first responder (GPUI's view). GPUI derives the key from the key code
        // and the active layout, so only use codes that are `j`/`k` on both QWERTY and AZERTY
        // (code 0 is `q` on AZERTY, which would hit the quit binding).
        for &(kind, chars, code) in if groups.contains("keys") { &[
            (NSEventType::KeyDown, "j", 38u16),
            (NSEventType::KeyUp, "j", 38u16),
            (NSEventType::KeyDown, "k", 40u16),
            (NSEventType::KeyUp, "k", 40u16),
        ][..] } else { &[][..] } {
            let chars = NSString::from_str(chars);
            let event = {
                NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    kind,
                    location,
                    NSEventModifierFlags::empty(),
                    0.0,
                    number,
                    None,
                    &chars,
                    &chars,
                    false,
                    code,
                )
            };
            if let Some(event) = event {
                app.sendEvent(&event);
                sent += 1;
            }
        }
        sent
    }

    /// Programmatic window resize (setFrame:display:), used by the automated sweep.
    pub fn set_window_content_size(&self, width: f64, height: f64) {
        let window = &self.window;
        let mut frame = window.frame();
        let content = window.contentRectForFrameRect(frame);
        let chrome_height = frame.size.height - content.size.height;
        let top = frame.origin.y + frame.size.height;
        frame.size = NSSize::new(width, height + chrome_height);
        frame.origin.y = top - frame.size.height;
        window.setFrame_display(frame, true);
    }

    /// Asks AppKit which view it would deliver a mouse event to, for a grid of points across
    /// `rect` (GPUI logical coordinates). Returns (hits on GPUI's view, hits on the HDR view,
    /// hits elsewhere).
    pub fn hit_test_grid(&self, rect: LogicalRect, host: &NativeLayer) -> (u32, u32, u32) {
        let Some(frame_view) = (unsafe { self.content_view.superview() }) else { return (0, 0, 0) };
        let content_height = self.content_view.bounds().size.height;
        let (mut gpui, mut ours, mut other) = (0, 0, 0);
        for iy in 0..20 {
            for ix in 0..20 {
                let x = f64::from(rect.x) + f64::from(rect.width) * (f64::from(ix) + 0.5) / 20.0;
                let y = f64::from(rect.y) + f64::from(rect.height) * (f64::from(iy) + 0.5) / 20.0;
                let in_content = NSPoint::new(x, content_height - y);
                let in_frame = self.content_view.convertPoint_toView(in_content, Some(&frame_view));
                match frame_view.hitTest(in_frame) {
                    Some(view) if std::ptr::eq(Retained::as_ptr(&view), Retained::as_ptr(&host.host_view)) => gpui += 1,
                    Some(view) if std::ptr::eq(Retained::as_ptr(&view), Retained::as_ptr(&host.view).cast()) => ours += 1,
                    _ => other += 1,
                }
            }
        }
        (gpui, ours, other)
    }

    /// Event-posting permission (needed for CGEventPost / CGEventPostToPid to be delivered).
    pub fn can_post_events() -> bool {
        objc2_core_graphics::CGPreflightPostEventAccess()
    }

    /// A real AppKit live resize: `mouseDown` on the bottom-right resize corner is sent on the main
    /// thread, which enters AppKit's own resize tracking loop (`inLiveResize`); a background
    /// thread paces `LeftMouseDragged` events into the application queue that loop drains, then a
    /// `LeftMouseUp`. Blocks (inside AppKit's loop) until the drag ends.
    pub fn live_resize_drag(&self, corner: (f64, f64), dx: f64, dy: f64, steps: u32, interval: std::time::Duration) {
        struct SendPtr(*const NSApplication);
        unsafe impl Send for SendPtr {}
        let frame = self.window.frame();
        let start = NSPoint::new(frame.size.width + corner.0, corner.1);
        let number = self.window.windowNumber();
        let app = SendPtr(Retained::as_ptr(&NSApplication::sharedApplication(self.mtm)));
        let make = move |kind: NSEventType, at: NSPoint| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                at,
                NSEventModifierFlags::empty(),
                0.0,
                number,
                None,
                0,
                1,
                1.0,
            )
        };
        let poster = std::thread::spawn(move || {
            let app = app;
            for i in 1..=steps {
                std::thread::sleep(interval);
                let t = f64::from(i) / f64::from(steps);
                // Out and back, so the window ends where it started.
                let k = 1.0 - (2.0 * t - 1.0).abs();
                if let Some(event) = make(NSEventType::LeftMouseDragged, NSPoint::new(start.x + dx * k, start.y - dy * k)) {
                    // SAFETY: -[NSApplication postEvent:atStart:] is documented as callable from
                    // secondary threads; the application object outlives the process.
                    let _: () = unsafe { msg_send![&*app.0, postEvent: &*event, atStart: false] };
                }
            }
            std::thread::sleep(interval);
            if let Some(event) = make(NSEventType::LeftMouseUp, start) {
                let _: () = unsafe { msg_send![&*app.0, postEvent: &*event, atStart: false] };
            }
        });
        if let Some(down) = make(NSEventType::LeftMouseDown, start) {
            self.window.sendEvent(&down);
        }
        let _joined = poster.join();
    }

    /// Keeps the window visible above other apps for the scripted run: wgpu refuses to acquire
    /// drawables (`Occluded`) while `NSWindow.occlusionState` is not visible.
    pub fn float_above_others(&self) {
        self.window.setLevel(objc2_app_kit::NSFloatingWindowLevel);
        self.window.orderFrontRegardless();
        // Key + active, otherwise GPUI throttles the window to its inactive frame interval.
        #[allow(deprecated)]
        NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
        self.window.makeKeyAndOrderFront(None);
    }

    pub fn is_key(&self) -> bool {
        self.window.isKeyWindow()
    }

    pub fn occlusion_visible(&self) -> bool {
        self.window.occlusionState().contains(objc2_app_kit::NSWindowOcclusionState::Visible)
    }

    pub fn window_content_size(&self) -> (f64, f64) {
        let size = self.content_view.bounds().size;
        (size.width, size.height)
    }

}

pub fn layer_events() -> u64 {
    EVENTS_RECEIVED_BY_LAYER.load(Ordering::Relaxed)
}

/// Names and EDR figures of every connected screen (for the machine identity block).
pub fn display_inventory() -> serde_json::Value {
    let Some(mtm) = MainThreadMarker::new() else { return serde_json::Value::Null };
    let screens = objc2_app_kit::NSScreen::screens(mtm);
    serde_json::Value::Array(
        screens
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
