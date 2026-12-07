//! Phase 2 probe: Native Shell 0.8.1 (Rust-only, no JS) hosting the real WebGPU HDR `viewport-surface`.

use std::cell::RefCell;
use std::process::ExitCode;
use std::ptr::NonNull;
use std::rc::Rc;

use nsh_core::prelude::*;
use nsh_platform_macos as platform;
use platform::objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use platform::objc2_app_kit::NSView;
use platform::objc2_foundation::{NSRect, NSSize};
use serde_json::Value;
use viewport_surface::raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use viewport_surface::{CalibrationPattern, LogicalRect, ViewportSurface};

#[component]
fn Gallery() -> impl IntoElement {
    view()
        .flex_1()
        .child(
            text("Bibliothèque")
                .label("Bibliothèque")
                .role(AccessibilityRole::Button)
                .focusable(true),
        )
        .child(
            text("Recherche")
                .label("Recherche")
                .role(AccessibilityRole::Button)
                .focusable(true),
        )
        .child(
            text("Réglages")
                .label("Réglages")
                .role(AccessibilityRole::Button)
                .focusable(true),
        )
        .child(nsh_core::element::native("viewer.viewport").flex_1())
}

struct Anchor(Retained<NSView>);

impl HasWindowHandle for Anchor {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = AppKitWindowHandle::new(NonNull::from(&*self.0).cast());
        // The main-thread anchor retains this live NSView for the duration of the borrow.
        Ok(unsafe { WindowHandle::borrow_raw(raw.into()) })
    }
}

impl HasDisplayHandle for Anchor {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "InfiniteViewerNshViewportHost"]
    struct Host;

    impl Host {
        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            update_surface();
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn did_move(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            update_surface();
        }
    }
);

struct ComponentView(Retained<Host>);

impl platform::NativeComponent for ComponentView {
    fn view(&self) -> Retained<NSView> {
        Retained::into_super(self.0.clone())
    }

    fn set_prop(&mut self, _: &str, _: Option<&Value>) {}
}

struct Probe {
    host: Retained<Host>,
    anchor: Anchor,
    renderer: Option<(ViewportSurface, CalibrationPattern)>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

fn update_surface() {
    PROBE.with(|slot| {
        let Ok(mut guard) = slot.try_borrow_mut() else {
            return;
        };
        let Some(probe) = guard.as_mut() else { return };
        let Some(window) = probe.host.window() else { return };
        let size = probe.host.bounds().size;
        if size.width < 2.0 || size.height < 2.0 {
            return;
        }
        let (surface, pattern) = probe.renderer.get_or_insert_with(|| {
            let surface = ViewportSurface::create(&probe.anchor)
                .expect("create native WebGPU HDR viewport surface inside NSH 0.7.2");
            let pattern = CalibrationPattern::new(surface.device());
            (surface, pattern)
        });
        let rect = LogicalRect::new(0.0, 0.0, size.width as f32, size.height as f32);
        let scale = window.backingScaleFactor() as f32;
        let _ = surface.present_transactional(rect, scale, true, |device, queue, encoder, view, target| {
            pattern.draw(device, queue, encoder, view, target);
        });
    });
}

fn register_components(components: &platform::Components) {
    components.register(
        "viewer.viewport",
        Rc::new(|_ctx| {
            let mtm = MainThreadMarker::new().expect("NSH NativeComponent runs on main thread");
            let host: Retained<Host> = unsafe {
                msg_send![mtm.alloc::<Host>(), initWithFrame: NSRect::ZERO]
            };
            let anchor = Anchor(Retained::into_super(host.clone()));
            PROBE.with(|slot| {
                *slot.borrow_mut() = Some(Probe {
                    host: host.clone(),
                    anchor,
                    renderer: None,
                });
            });
            Box::new(ComponentView(host))
        }),
    );
}

fn main() -> ExitCode {
    platform::set_components(register_components);
    let mut options = platform::AppOptions::default();
    options.app_id = "com.infiniteviewer.nsh-probe".to_owned();
    options.title = "Infinite Viewer · NSH 0.8.1 + WebGPU HDR".to_owned();
    options.size = (1200, 780);
    platform::run_app(platform::AppSource::Rust(platform::Root::of::<Gallery>()), options)
}
