//! The HDR viewport inside Rune's window: an `NSView` in the slot Rune lays out (`El::native_view`).
//!
//! Rune commits the slot's frame in the Core Animation transaction of its own drawable. The host view is resized by
//! that commit and draws at once, in the same transaction. Pan and zoom stay here: they never go through Rune's view.

#![allow(
    unsafe_code,
    reason = "AppKit subclass and raw view handles, on the main thread only"
)]

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::{DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSView};
use objc2_foundation::{NSRect, NSSize};
use raw_window_handle::{
    AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    WindowHandle,
};
use rune::{NativeView, Waker};
use viewport_engine::{PhotoView, PhotoViewCommand};
use viewport_renderer::{ImagePass, ImageUploader, Limits, UploadedImage};
use viewport_surface::{LogicalRect, Snapshot, SurfaceReport, ViewportSurface};

/// Quiet Gallery's dark background, in linear light.
const BACKGROUND: [f32; 3] = [0.0116, 0.0116, 0.0110];

/// What a decode needs to put its pixels on the GPU, off the UI thread.
#[derive(Clone)]
pub struct Gpu {
    pub uploader: ImageUploader,
    pub limits: Limits,
    pub headroom: f32,
}

struct Scene {
    surface: ViewportSurface,
    pass: ImagePass,
    view: PhotoView,
}

impl Scene {
    fn draw(&mut self, size: NSSize, scale: f32, transactional: bool) {
        let logical = [size.width as f32, size.height as f32];
        if logical[0] < 2.0 || logical[1] < 2.0 {
            return;
        }
        let pixels = logical.map(|side| (side * scale).round().max(1.0));
        self.view.set_viewport(pixels, scale);
        self.pass.set_placement(self.view.photo_rect_px());
        let pass = &mut self.pass;
        let draw = |device: &_, queue: &_, encoder: &mut _, view: &_, target| {
            pass.draw(device, queue, encoder, view, target);
        };
        let rect = LogicalRect::new(0.0, 0.0, logical[0], logical[1]);
        if transactional || self.surface.geometry() != Some((rect, scale)) {
            self.surface.present_transactional(rect, scale, true, draw);
        } else {
            self.surface.present_async(draw);
        }
    }
}

struct Ivars {
    scene: RefCell<Option<Scene>>,
    zoom: Cell<Option<u32>>,
    waker: Waker,
}

define_class!(
    // SAFETY: NSView has no subclassing requirement, and the class does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "InfiniteViewerRuneViewportHost"]
    #[ivars = Ivars]
    struct Host;

    impl Host {
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.draw(true);
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            self.draw(true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let position = self.point(event);
            self.command(if event.clickCount() >= 2 {
                PhotoViewCommand::ToggleFit { anchor: Some(position) }
            } else {
                PhotoViewCommand::DragStart { position }
            });
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.command(PhotoViewCommand::DragTo { position: self.point(event) });
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.command(PhotoViewCommand::DragEnd);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let precise = event.hasPreciseScrollingDeltas();
            let (dx, dy) = (event.scrollingDeltaX() as f32, event.scrollingDeltaY() as f32);
            let zooms = event
                .modifierFlags()
                .intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
            self.command(if precise && !zooms {
                PhotoViewCommand::PanBy { delta: [dx, dy] }
            } else {
                PhotoViewCommand::ZoomBy {
                    anchor: Some(self.point(event)),
                    delta_log2: f64::from(dy) * if precise { 0.01 } else { 0.15 },
                }
            });
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            self.command(PhotoViewCommand::ZoomBy {
                anchor: Some(self.point(event)),
                delta_log2: event.magnification() * 1.4,
            });
        }
    }
);

impl Host {
    fn new(mtm: MainThreadMarker, frame: NSRect, waker: Waker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            scene: RefCell::new(None),
            zoom: Cell::new(None),
            waker,
        });
        // SAFETY: `initWithFrame:` is NSView's designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn scale(&self) -> f32 {
        self.window()
            .map_or(1.0, |window| window.backingScaleFactor() as f32)
    }

    /// The event's place in points from the top left, as `PhotoView` takes it.
    fn point(&self, event: &NSEvent) -> [f32; 2] {
        let local = self.convertPoint_fromView(event.locationInWindow(), None);
        let height = self.bounds().size.height;
        [local.x as f32, (height - local.y) as f32]
    }

    fn draw(&self, transactional: bool) {
        // A frame set while the scene is being drawn or created is drawn by the call in progress.
        if let Ok(mut scene) = self.ivars().scene.try_borrow_mut()
            && let Some(scene) = scene.as_mut()
        {
            scene.draw(self.bounds().size, self.scale(), transactional);
            let zoom = scene.view.zoom_percent().map(|percent| percent.round() as u32);
            if self.ivars().zoom.replace(zoom) != zoom {
                (self.ivars().waker)();
            }
        }
    }

    fn command(&self, command: PhotoViewCommand) {
        let changed = self
            .ivars()
            .scene
            .borrow_mut()
            .as_mut()
            .is_some_and(|scene| scene.view.apply(command));
        if changed {
            self.draw(false);
        }
    }
}

struct Anchor<'a>(&'a Host);

impl HasWindowHandle for Anchor<'_> {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = AppKitWindowHandle::new(NonNull::from(self.0).cast());
        // SAFETY: the borrowed view outlives the handle.
        Ok(unsafe { WindowHandle::borrow_raw(raw.into()) })
    }
}

impl HasDisplayHandle for Anchor<'_> {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

pub struct Viewport(Retained<Host>);

impl Viewport {
    /// Puts the viewport in `slot`, which must be in a window. `waker` runs when the zoom changes.
    ///
    /// # Errors
    ///
    /// Returns what prevents it: no `AppKit` container, or no GPU surface.
    pub fn attach(slot: &NativeView, waker: Waker) -> Result<(Self, Gpu), String> {
        let mtm = MainThreadMarker::new().ok_or("the viewport must be created on the main thread")?;
        let handle = slot.window_handle().map_err(|error| error.to_string())?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err("Rune gave no AppKit view".to_owned());
        };
        // SAFETY: Rune's live container, borrowed on the main thread while `slot` keeps it.
        let container: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let host = Host::new(mtm, container.bounds(), waker);
        container.addSubview(&host);
        let surface = ViewportSurface::create(&Anchor(&host)).map_err(|error| error.to_string())?;
        let mut pass = ImagePass::new(surface.device(), surface.queue());
        pass.set_background(BACKGROUND);
        let gpu = Gpu {
            uploader: pass.uploader(surface.device(), surface.queue()),
            limits: Limits::of_device(surface.device()),
            headroom: surface.headroom().effective(),
        };
        host.ivars().scene.replace(Some(Scene {
            surface,
            pass,
            view: PhotoView::new(),
        }));
        host.draw(true);
        Ok((Self(host), gpu))
    }

    /// Shows an uploaded photo, fitted.
    pub fn show(&self, photo: UploadedImage, size: [u32; 2]) {
        if let Some(scene) = self.0.ivars().scene.borrow_mut().as_mut()
            && scene.pass.show(photo)
        {
            scene.view.set_photo(Some(size), false);
        }
        self.0.draw(false);
    }

    pub fn command(&self, command: PhotoViewCommand) {
        self.0.command(command);
    }

    /// Resizes the slot as a layout does, draws the photo and reads the pixels back.
    #[must_use]
    pub fn check(&self, size: NSSize) -> Option<(Snapshot, SurfaceReport)> {
        self.0.setFrameSize(size);
        let mut scene = self.0.ivars().scene.borrow_mut();
        let Scene { surface, pass, .. } = scene.as_mut()?;
        let snapshot =
            surface.present_and_read_back(|device: &_, queue: &_, encoder: &mut _, view: &_, target| {
                pass.draw(device, queue, encoder, view, target);
            })?;
        Some((snapshot, surface.report().clone()))
    }

    /// The zoom in whole percents, once a photo is shown.
    #[must_use]
    pub fn zoom(&self) -> Option<u32> {
        self.0.ivars().zoom.get()
    }
}
