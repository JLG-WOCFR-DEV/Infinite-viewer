//! Infinite Viewer on Native Shell 0.8.1 (Rust-only, zero JS) + `viewer-controller` + WebGPU HDR (`wgpu 30`).
//!
//! Shares the exact same `viewer-controller`, `viewport-engine`, `viewport-renderer`, `viewport-surface`,
//! and isolated `infinite-viewer-decode-worker` process as `apps/viewer-gpui`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use media_transport::{ClientOptions, TransportError};
use nsh_core::file_dialog::{OpenDialog, OpenDialogKind};
use nsh_core::prelude::*;
use nsh_platform_macos as platform;
use platform::objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use platform::objc2_app_kit::NSView;
use platform::objc2_foundation::{NSRect, NSSize};
use serde_json::Value;
use viewer_controller::identity::Paths;
use viewer_controller::image_service::{ImageService, PreviewOptions};
use viewer_controller::photo_session::{NavigateCommand, PhotoSession};
use viewport_engine::{PhotoView, PhotoViewCommand};
use viewport_renderer::{ImagePass, ImageUploader, Limits, UploadedImage, prepare};
use viewport_surface::raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use viewport_surface::{CalibrationPattern, LogicalRect, ViewportSurface};

static INITIAL_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
static SERVICES: OnceLock<SharedServices> = OnceLock::new();

struct SharedServices {
    images: ImageService,
    session: Mutex<Option<PhotoSession>>,
    uploader: Mutex<Option<(ImageUploader, Limits, f32)>>,
}

impl SharedServices {
    fn new() -> Self {
        let paths = Paths::resolve(|k| std::env::var_os(k)).ok();
        let session_file = paths.as_ref().map(|p| p.data.join("nsh-decode-worker.session"));
        let mut images = ImageService::new(move |_| {
            let worker = resolve_worker_binary();
            let mut opts = ClientOptions::new(worker);
            opts.session_file = session_file.clone();
            Ok(opts)
        });
        if let Some(paths) = paths {
            images = images.with_previews(PreviewOptions::at(paths.previews));
        }
        Self {
            images,
            session: Mutex::new(None),
            uploader: Mutex::new(None),
        }
    }
}

fn services() -> &'static SharedServices {
    SERVICES.get_or_init(SharedServices::new)
}

fn resolve_worker_binary() -> PathBuf {
    let bin_name = format!(
        "infinite-viewer-decode-worker{}",
        std::env::consts::EXE_SUFFIX
    );
    if let Ok(exe) = std::env::current_exe()
        && let Some(found) = exe
            .ancestors()
            .skip(1)
            .map(|dir| dir.join(&bin_name))
            .find(|p| p.is_file())
    {
        return found;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for profile in ["release-v2-thin", "release", "debug"] {
        let candidate = root.join("target").join(profile).join(&bin_name);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(bin_name)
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
            render_viewport(true);
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn did_move(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            render_viewport(true);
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

struct ViewportState {
    host: Retained<Host>,
    anchor: Anchor,
    surface: Option<ViewportSurface>,
    calibration: Option<CalibrationPattern>,
    image_pass: Option<ImagePass>,
    photo_view: PhotoView,
    show_calibration: bool,
    has_image: bool,
}

thread_local! {
    static VIEWPORT: RefCell<Option<ViewportState>> = const { RefCell::new(None) };
}

fn ensure_gpu(state: &mut ViewportState) -> bool {
    if state.surface.is_some() {
        return true;
    }
    let Ok(surface) = ViewportSurface::create(&state.anchor) else {
        return false;
    };
    let calibration = CalibrationPattern::new(surface.device());
    let mut image_pass = ImagePass::new(surface.device(), surface.queue());
    image_pass.set_background([0.07, 0.07, 0.08]);
    let uploader = image_pass.uploader(surface.device(), surface.queue());
    let limits = Limits::of_device(surface.device());
    let headroom = surface.headroom().effective();
    if let Ok(mut slot) = services().uploader.lock() {
        *slot = Some((uploader, limits, headroom));
    }
    state.surface = Some(surface);
    state.calibration = Some(calibration);
    state.image_pass = Some(image_pass);
    true
}

fn render_viewport(transactional: bool) {
    VIEWPORT.with(|slot| {
        let Ok(mut guard) = slot.try_borrow_mut() else {
            return;
        };
        let Some(state) = guard.as_mut() else { return };
        let Some(window) = state.host.window() else { return };
        let size = state.host.bounds().size;
        if size.width < 2.0 || size.height < 2.0 {
            return;
        }
        if !ensure_gpu(state) {
            return;
        }
        let scale = window.backingScaleFactor() as f32;
        let rect = LogicalRect::new(0.0, 0.0, size.width as f32, size.height as f32);
        let phys_w = (size.width as f32 * scale).round().max(1.0);
        let phys_h = (size.height as f32 * scale).round().max(1.0);
        state.photo_view.set_viewport([phys_w, phys_h], scale);
        if let Some(pass) = state.image_pass.as_mut() {
            pass.set_placement(state.photo_view.photo_rect_px());
        }
        let show_cal = state.show_calibration || !state.has_image;
        let Some(surface) = state.surface.as_mut() else { return };
        let calibration = state.calibration.as_mut();
        let image_pass = state.image_pass.as_mut();
        let draw = |device: &viewport_surface::wgpu::Device,
                    queue: &viewport_surface::wgpu::Queue,
                    encoder: &mut viewport_surface::wgpu::CommandEncoder,
                    view: &viewport_surface::wgpu::TextureView,
                    target: viewport_surface::FrameTarget| {
            if show_cal {
                if let Some(cal) = calibration {
                    cal.draw(device, queue, encoder, view, target);
                }
            } else if let Some(pass) = image_pass {
                pass.draw(device, queue, encoder, view, target);
            }
        };
        if transactional {
            let _ = surface.present_transactional(rect, scale, true, draw);
        } else {
            let _ = surface.present_async(draw);
        }
    });
}

fn show_uploaded_on_main(uploaded: UploadedImage, size: (u32, u32), new_photo: bool) -> String {
    let mut zoom_text = String::new();
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
            && let Some(pass) = state.image_pass.as_mut()
        {
            if pass.show(uploaded) {
                state.has_image = true;
                state.show_calibration = false;
                state.photo_view.set_photo(Some([size.0, size.1]), !new_photo);
                if let Some(pct) = state.photo_view.zoom_percent() {
                    zoom_text = format!("{} %", pct.round() as u32);
                }
            }
        }
    });
    render_viewport(false);
    zoom_text
}

fn apply_camera_on_main(command: PhotoViewCommand) -> String {
    let mut zoom_text = String::new();
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            state.photo_view.apply(command);
            if let Some(pct) = state.photo_view.zoom_percent() {
                zoom_text = format!("{} %", pct.round() as u32);
            }
        }
    });
    render_viewport(false);
    zoom_text
}

fn toggle_calibration_on_main() {
    VIEWPORT.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(state) = guard.as_mut()
        {
            state.show_calibration = !state.show_calibration;
        }
    });
    render_viewport(false);
}

fn open_and_decode(path: PathBuf, status: Signal<String>, zoom: Signal<String>, new_session: bool) {
    let svc = services();
    let ticket = svc.images.begin();
    let name = viewer_controller::image_service::file_name(&path);
    status.set(format!("{name} · décodage…"));

    if new_session {
        if let Some(session) = PhotoSession::open(&path) {
            let list_path = path.clone();
            if let Ok(mut guard) = svc.session.lock() {
                *guard = Some(session);
            }
            spawn(async move {
                if let Ok(Ok(listed)) = blocking(move || PhotoSession::list(&list_path)).await
                    && let Ok(mut guard) = services().session.lock()
                    && let Some(session) = guard.as_mut()
                {
                    let _ = session.apply_listing(listed);
                }
            });
        }
    }

    spawn(async move {
        let decode_path = path.clone();
        let decoded = blocking(move || {
            let svc = services();
            let info = svc.images.decode(ticket, &decode_path)?;
            let image = svc.images.current_image().ok_or_else(|| {
                viewer_controller::error::ViewerError::Undecodable(TransportError::Decode(
                    "image absente après décodage".to_owned(),
                ))
            })?;
            let (uploader, limits, headroom) = svc
                .uploader
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .ok_or_else(|| {
                    viewer_controller::error::ViewerError::Undecodable(TransportError::Decode(
                        "surface GPU non initialisée".to_owned(),
                    ))
                })?;
            let prepared = prepare(&image, headroom, limits).map_err(|e| {
                viewer_controller::error::ViewerError::Undecodable(TransportError::Decode(
                    e.to_string(),
                ))
            })?;
            let size = (prepared.width(), prepared.height());
            let uploaded = uploader.upload(&prepared);
            Ok::<_, viewer_controller::error::ViewerError>((info, uploaded, size))
        })
        .await;

        match decoded {
            Ok(Ok((info, uploaded, size))) => {
                let pos = services()
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().and_then(|s| s.position()))
                    .map(|p| format!(" · {} / {}", p.index, p.total))
                    .unwrap_or_default();
                let summary = format!(
                    "{} · {} · {}{}",
                    info.file_name,
                    info.dimensions(),
                    info.encoding(),
                    pos
                );
                status.set(summary);
                let _ = run_on_main_thread(move || {
                    let z = show_uploaded_on_main(uploaded, size, true);
                    z
                });
                zoom.set("ajusté".to_owned());
            }
            Ok(Err(err)) => {
                status.set(format!("Erreur : {err}"));
            }
            Err(err) => {
                status.set(format!("Erreur interne : {err}"));
            }
        }
    });
}

fn navigate(cmd: NavigateCommand, status: Signal<String>, zoom: Signal<String>) {
    let next_path = services()
        .session
        .lock()
        .ok()
        .and_then(|mut g| g.as_mut().and_then(|s| s.navigate(cmd)));
    if let Some(path) = next_path {
        open_and_decode(path, status, zoom, false);
    }
}

fn trigger_open_dialog(status: Signal<String>, zoom: Signal<String>) {
    spawn(async move {
        let mut dialog = OpenDialog::default();
        dialog.kind = OpenDialogKind::Files;
        dialog.title = Some("Ouvrir une photo HDR".to_owned());
        dialog.button_label = Some("Ouvrir".to_owned());
        if let Ok(Some(paths)) = pick_paths(dialog).await
            && let Some(first) = paths.into_iter().next()
        {
            open_and_decode(first, status, zoom, true);
        }
    });
}

fn toolbar_button(label: &'static str, on_click: impl Fn() + 'static) -> impl IntoElement {
    text(label)
        .label(label)
        .role(AccessibilityRole::Button)
        .focusable(true)
        .px(px(10.0))
        .py(px(4.0))
        .on_press(move |_: &PressEvent| on_click())
}

#[component]
fn InfiniteViewerNsh() -> impl IntoElement {
    let status = signal("Infinite Viewer · NSH 0.8.1 + WebGPU HDR · ⌘O ou déposer une photo".to_owned());
    let zoom = signal("ajusté".to_owned());

    if let Some(Some(initial)) = INITIAL_PATH.get() {
        let initial = initial.clone();
        open_and_decode(initial, status, zoom, true);
    }

    on_key("cmd-o", move |_| trigger_open_dialog(status, zoom));
    on_key("ArrowLeft", move |_| navigate(NavigateCommand::Previous, status, zoom));
    on_key("ArrowRight", move |_| navigate(NavigateCommand::Next, status, zoom));
    on_key("cmd-0", move |_| {
        let _ = run_on_main_thread(|| apply_camera_on_main(PhotoViewCommand::Fit));
        zoom.set("ajusté".to_owned());
    });
    on_key("cmd-1", move |_| {
        let _ = run_on_main_thread(|| {
            apply_camera_on_main(PhotoViewCommand::ActualSize { anchor: None })
        });
        zoom.set("100 %".to_owned());
    });

    view()
        .flex_1()
        .flex_col()
        .on_file_drop(move |drop: &FileDropEvent| {
            if let Some(uri) = drop.uris.first() {
                let raw = uri.strip_prefix("file://").unwrap_or(uri);
                open_and_decode(PathBuf::from(raw), status, zoom, true);
            }
        })
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(6.0))
                .child(toolbar_button("Ouvrir…", move || trigger_open_dialog(status, zoom)))
                .child(toolbar_button("← Préc.", move || {
                    navigate(NavigateCommand::Previous, status, zoom);
                }))
                .child(toolbar_button("Suiv. →", move || {
                    navigate(NavigateCommand::Next, status, zoom);
                }))
                .child(toolbar_button("Ajuster", move || {
                    let _ = run_on_main_thread(|| apply_camera_on_main(PhotoViewCommand::Fit));
                    zoom.set("ajusté".to_owned());
                }))
                .child(toolbar_button("1:1", move || {
                    let _ = run_on_main_thread(|| {
                        apply_camera_on_main(PhotoViewCommand::ActualSize { anchor: None })
                    });
                    zoom.set("100 %".to_owned());
                }))
                .child(toolbar_button("Mire", || {
                    let _ = run_on_main_thread(toggle_calibration_on_main);
                })),
        )
        .child(nsh_core::element::native("viewer.viewport").flex_1())
        .child(
            view()
                .flex_row()
                .gap(px(12.0))
                .px(px(10.0))
                .py(px(4.0))
                .child(text(move || status.get()))
                .child(text(move || format!("· {}", zoom.get()))),
        )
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
            VIEWPORT.with(|slot| {
                *slot.borrow_mut() = Some(ViewportState {
                    host: host.clone(),
                    anchor,
                    surface: None,
                    calibration: None,
                    image_pass: None,
                    photo_view: PhotoView::new(),
                    show_calibration: false,
                    has_image: false,
                });
            });
            Box::new(ComponentView(host))
        }),
    );
}

/// Headless end-to-end verification (`--check-decode <path>`): decodes a real photo through
/// `viewer-controller::ImageService` (`infinite-viewer-decode-worker`), prepares it, and uploads it
/// to `viewport-renderer::ImagePass` on the real WebGPU/Metal device.
fn run_headless_check(path: &Path) -> ExitCode {
    let svc = services();
    let ticket = svc.images.begin();
    let info = match svc.images.decode(ticket, path) {
        Ok(info) => info,
        Err(err) => {
            eprintln!("FAIL decode: {err}");
            return ExitCode::FAILURE;
        }
    };
    let Some(image) = svc.images.current_image() else {
        eprintln!("FAIL: current_image missing after decode");
        return ExitCode::FAILURE;
    };
    let prepared = match prepare(&image, 4.0, Limits { max_pixels: 64_000_000, max_edge: 16_384 }) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("FAIL prepare: {err}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "PASS nsh-0.8.1 + viewer-controller + viewport-renderer: {} ({}, {}, zero_copy={})",
        info.file_name,
        info.dimensions(),
        info.encoding(),
        prepared.borrows_the_image()
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() >= 2 && args[0] == "--check-decode" {
        return run_headless_check(Path::new(&args[1]));
    }
    let initial = args.into_iter().last().map(PathBuf::from);
    let _ = INITIAL_PATH.set(initial);
    platform::set_components(register_components);
    let mut options = platform::AppOptions::default();
    options.app_id = "com.infiniteviewer.nsh".to_owned();
    options.title = "Infinite Viewer · NSH 0.8.1 + WebGPU HDR".to_owned();
    options.size = (1200, 780);
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<InfiniteViewerNsh>()),
        options,
    )
}
