use nsh_core::prelude::*;
use nsh_platform_macos as platform;
use platform::{
    objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained},
    objc2_app_kit::NSView,
    objc2_foundation::{NSRect, NSSize},
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    ptr::NonNull,
    rc::Rc,
    sync::OnceLock,
    time::{Duration, Instant},
};
use viewport_surface::{
    CalibrationPattern, Driver, FrameRecord, LogicalRect, ViewportSurface,
    raw_window_handle::{
        AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    },
};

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
        // The main-thread anchor retains this live NSView for the borrow.
        Ok(unsafe { WindowHandle::borrow_raw(raw.into()) })
    }
}
impl HasDisplayHandle for Anchor {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

define_class!(
    // AppKit owns the frame of the registered NSH child. Update the drawable in
    // the same main-thread layout call, after inheriting the new bounds.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "N2ViewportProbeView"]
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
    frames: Vec<FrameRecord>,
    first_ms: Option<f64>,
    focused: Vec<Value>,
    resize_checks: Vec<Value>,
}
thread_local! { static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) }; }
static START: OnceLock<Instant> = OnceLock::new();

fn update_surface() {
    PROBE.with(|slot| {
        let Ok(mut guard) = slot.try_borrow_mut() else {
            return;
        };
        let Some(p) = guard.as_mut() else { return };
        let Some(window) = p.host.window() else { return };
        let size = p.host.bounds().size;
        if size.width < 2. || size.height < 2. {
            return;
        }
        let (surface, pattern) = p.renderer.get_or_insert_with(|| {
            let surface = ViewportSurface::create(&p.anchor).expect("create the actual viewport surface");
            let pattern = CalibrationPattern::new(surface.device());
            (surface, pattern)
        });
        let rect = LogicalRect::new(0., 0., size.width as f32, size.height as f32);
        let scale = window.backingScaleFactor() as f32;
        if surface.geometry() == Some((rect, scale)) {
            return;
        }
        let frame =
            surface.present_transactional(rect, scale, true, |d, q, e, v, t| pattern.draw(d, q, e, v, t));
        if frame.presented && p.first_ms.is_none() {
            println!("N2_READY");
            p.first_ms = Some(START.get().unwrap().elapsed().as_secs_f64() * 1000.);
        }
        p.frames.push(frame);
    });
}

fn mount(_: platform::ComponentContext) -> Box<dyn platform::NativeComponent> {
    let mtm = MainThreadMarker::new().unwrap();
    let host: Retained<Host> = unsafe { msg_send![Host::alloc(mtm), initWithFrame: NSRect::ZERO] };
    let anchor = NSView::new(mtm);
    host.addSubview(&anchor);
    PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Probe {
            host: host.clone(),
            anchor: Anchor(anchor),
            renderer: None,
            frames: Vec::new(),
            first_ms: None,
            focused: Vec::new(),
            resize_checks: Vec::new(),
        })
    });
    Box::new(ComponentView(host))
}

fn driver() -> Option<Driver> {
    PROBE.with(|s| s.borrow().as_ref()?.renderer.as_ref()?.0.native().driver().ok())
}
fn tick() {
    let Some(driver) = driver() else {
        if START.get().unwrap().elapsed() > Duration::from_secs(30) {
            eprintln!("NSH did not mount the viewport");
            std::process::exit(2)
        }
        return;
    };
    thread_local! { static STEP: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    let step = STEP.with(|v| {
        let step = v.get();
        v.set(step + 1);
        step
    });
    match step {
        20 => {
            driver.float_above_others();
            let _ = driver.accessibility_tree(2, 8);
        }
        21..=28 => {
            let focus = driver.accessibility_focus();
            PROBE.with(|s| s.borrow_mut().as_mut().unwrap().focused.push(json!(focus)));
            driver.press_key(48, "\t", step >= 26);
        }
        29..=60 => {
            let delta = f64::from(step - 29) * 4.;
            let before = driver.window_content_size();
            let child_size = || PROBE.with(|slot| slot.borrow().as_ref().unwrap().host.bounds().size);
            let before_child = child_size();
            driver.set_window_content_size(620. + delta, 420. + delta);
            let after = driver.window_content_size();
            let after_child = child_size();
            PROBE.with(|s| {
                s.borrow_mut().as_mut().unwrap().resize_checks.push(json!({
                    "window_before":before,"window_after":after,
                    "child_before":[before_child.width,before_child.height],
                    "child_after":[after_child.width,after_child.height]
                }))
            });
        }
        61 => driver.live_resize_drag((-2., 2.), (-140., -90.), 56, Duration::from_millis(16)),
        75 => {
            let tree = driver.accessibility_tree(32, 128);
            let bytes = std::fs::metadata(std::env::current_exe().unwrap()).unwrap().len();
            PROBE.with(|slot| {
                let mut cell = slot.borrow_mut();
                let p = cell.as_mut().unwrap();
                let (surface, pattern) = p.renderer.as_mut().unwrap();
                let snapshot = surface
                    .present_and_read_back(|d, q, e, v, t| pattern.draw(d, q, e, v, t))
                    .map(|s| viewport_surface::analyse(&s, "CAMetalLayer"));
                let desc = surface.native().describe();
                let screen = p.host.window().and_then(|w| w.screen()).map(|s| {
                    json!({"current":s.maximumExtendedDynamicRangeColorComponentValue(),
                           "potential":s.maximumPotentialExtendedDynamicRangeColorComponentValue()})
                });
                println!(
                    "{}",
                    json!({"first_present_ms":p.first_ms,"binary_bytes":bytes,
                    "frames":p.frames,"resize_checks":p.resize_checks,"headroom":surface.headroom(),"surface":surface.report(),
                    "screen_edr":screen,"layer_wants_edr":desc["layer_wants_edr"],"readback":snapshot,
                    "focus":p.focused,"tree":tree})
                );
            });
            platform::quit_app();
        }
        _ => {}
    }
}

fn main() -> std::process::ExitCode {
    START.set(Instant::now()).unwrap();
    platform::set_components(|c| c.register("viewer.viewport", Rc::new(mount)));
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_millis(100));
            dispatch2::DispatchQueue::main().exec_async(tick);
        }
    });
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<Gallery>()),
        platform::AppOptions {
            title: "N2".into(),
            size: (640, 480),
            ..Default::default()
        },
    )
}
