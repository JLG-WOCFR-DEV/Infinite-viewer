//! The main window (lot P1.6): toolbar, sidebar of sources, the viewport region over the native layer, and the
//! status bar, all built with `ui-kit`.
//!
//! The viewport region paints nothing, so GPUI leaves alpha 0 there and the native layer shows through; every
//! chrome surface paints its own background. When the layer is refused (X11, a driver failure), the region paints
//! the window background and says so. Phase 1 draws the calibration pattern in the layer, driven by the
//! calibration commands (manual checks M1–M7).
//!
//! The shell asks the image service for a decode and shows its semantic state in the status bar (lot A1). It never
//! names a pixel type: the pixels stay in the service.

mod canvas;
mod spatial;
use crate::canvas_store::Operation;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use ui_kit::TestSupportExt as _;
use ui_kit::prelude::*;
use ui_kit::theme::{self, Mode};
use ui_kit::{
    AnyWindowHandle, App, Bounds, ButtonStyle, Context, Entity, FocusHandle, IntoElement, KeyDownEvent,
    KeyUpEvent, MenuBar, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels,
    Render, Role, ScrollEvent, SharedString, Subscription, Table, TableColumn, TableEvent, TableSource,
    TextFieldEvent, TextFieldState, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions,
    button, canvas, decorative_text, div, point, px, relative, rgb, rgba, size, text, text_field,
    text_with_id, toggle_button,
};

use crate::catalog::{CatalogSummary, SourceSummary, counted, group_digits};
use crate::commands::{self, COMMANDS};
use crate::error::ViewerError;
use crate::identity::{APP_NAME, Paths};
use crate::image_service::{self, ImageService, ImageState};
use crate::keymap::{
    self, About, CloseOverlay, FocusSearch, OpenPalette, PANE_CONTEXT, ReadBack, ShowDiagnostics,
    ShowShortcutHelp, ToggleAnimation, ToggleCalibration, ToggleFullscreen, TogglePopover, ToggleSidebar,
    ToggleTheme, VIEWER_CONTEXT, WriteReport,
};
use crate::keymap::{ActualSize, FitPhoto, NextPhoto, OpenImage, PreviousPhoto, ToggleFit, ZoomIn, ZoomOut};
use crate::photo_session::PhotoSession;
use crate::viewport_host::{Fallback, ViewportHost};
use viewer_session::NavigateCommand;
use viewport_engine::{LAYOUT_PAGE_SIZE, LayoutMode, PHOTO_ZOOM_STEP_LOG2, PhotoMotion, PhotoViewCommand};

pub const SIDEBAR_WIDTH: f32 = 240.0;
/// Interval of the engine-owned present loop while the pattern animates.
const ANIMATION_INTERVAL: Duration = Duration::from_millis(16);
const HEADROOM_POLL: Duration = Duration::from_millis(500);
/// Interval of the engine-owned present loop while the camera flies (M1): one frame at 120 Hz.
const FLIGHT_INTERVAL: Duration = Duration::from_micros(8_333);
/// A frame late by more than this advances the flight by this much only, so that a stall never jumps.
const MAX_FLIGHT_STEP: f32 = 0.05;

/// Input GPUI dispatched while the shell was open. The layer's own count must stay zero.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct InputCounters {
    pub mouse_down: u64,
    pub mouse_up: u64,
    pub mouse_move: u64,
    pub scroll: u64,
    pub pinch: u64,
    pub key_down: u64,
    pub key_up: u64,
    /// Pointer events whose position fell inside the viewport.
    pub pointer_in_viewport: u64,
}

/// What the status bar knows about the catalogue.
#[derive(Debug)]
pub enum CatalogState {
    Loading,
    Ready(CatalogSummary),
    Failed(ViewerError),
}

/// How the shell is built.
#[derive(Default)]
pub struct ShellOptions {
    /// Creates the native viewport layer. Headless tests leave it off.
    pub native_viewport: bool,
    pub paths: Option<Paths>,
    /// A problem found before the window opened (the log directory, for instance), shown in the status bar.
    pub startup_problem: Option<ViewerError>,
    /// Decodes images. Without one, the shell uses the worker beside its executable.
    pub images: Option<ImageService>,
}

/// Rows of the sources table, filtered by the toolbar field.
pub struct SourceRows {
    columns: Vec<TableColumn>,
    all: Vec<SourceSummary>,
    visible: Vec<usize>,
}

impl SourceRows {
    fn new() -> Self {
        Self {
            columns: vec![
                TableColumn::new("Source", 150.0),
                TableColumn::new("Photos", 70.0),
            ],
            all: Vec::new(),
            visible: Vec::new(),
        }
    }

    fn set_sources(&mut self, sources: Vec<SourceSummary>, query: &str) {
        self.all = sources;
        self.filter(query);
    }

    /// Keeps the sources whose name contains `query`, ignoring case and accents.
    fn filter(&mut self, query: &str) {
        let query = ui_kit::palette::fold(query.trim());
        self.visible = self
            .all
            .iter()
            .enumerate()
            .filter(|(_, source)| ui_kit::palette::fold(&source.name).contains(&query))
            .map(|(index, _)| index)
            .collect();
    }

    /// The source on the visible row `row`.
    #[must_use]
    pub fn visible_source(&self, row: usize) -> Option<&SourceSummary> {
        self.visible.get(row).and_then(|&index| self.all.get(index))
    }

    /// Names of the visible sources, in order.
    #[must_use]
    pub fn visible_names(&self) -> Vec<String> {
        self.visible
            .iter()
            .map(|&index| self.all[index].name.clone())
            .collect()
    }
}

impl TableSource for SourceRows {
    fn columns(&self) -> &[TableColumn] {
        &self.columns
    }

    fn row_count(&self) -> usize {
        self.visible.len()
    }

    fn cell_text(&self, row: usize, column: usize) -> SharedString {
        let source = &self.all[self.visible[row]];
        if column == 0 {
            source.name.clone().into()
        } else {
            group_digits(source.photos).into()
        }
    }

    fn row_label(&self, row: usize) -> SharedString {
        let source = &self.all[self.visible[row]];
        format!("{}, {}", source.name, counted(source.photos, "photo")).into()
    }
}

/// Rows of the shortcut help table.
struct ShortcutRows {
    columns: Vec<TableColumn>,
    rows: Vec<(String, String)>,
}

impl TableSource for ShortcutRows {
    fn columns(&self) -> &[TableColumn] {
        &self.columns
    }

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn cell_text(&self, row: usize, column: usize) -> SharedString {
        let (label, keys) = &self.rows[row];
        if column == 0 { label } else { keys }.clone().into()
    }
}

/// Every bound shortcut with its command label and its keys on this platform.
#[must_use]
pub fn help_rows(mac: bool) -> Vec<(String, String)> {
    keymap::all_shortcuts()
        .filter(|shortcut| keymap::is_bound(shortcut.help_id))
        .map(|shortcut| {
            let label = COMMANDS
                .iter()
                .find(|command| command.shortcut_id == Some(shortcut.help_id))
                .map_or(shortcut.label, |command| command.label);
            let keys = shortcut
                .platform_keys(mac)
                .iter()
                .map(|key| keymap::display_keys(key, mac))
                .collect::<Vec<_>>()
                .join(" ou ");
            (label.to_owned(), keys)
        })
        .collect()
}

pub struct Shell {
    pub host: ViewportHost,
    focus: FocusHandle,
    /// Focus of the viewport region, where plain-key shortcuts apply.
    pane_focus: FocusHandle,
    search: TextFieldState,
    frame_title: TextFieldState,
    sources: Entity<Table<SourceRows>>,
    catalog: CatalogState,
    menu_bar: Option<MenuBar>,
    pub sidebar_width: f32,
    pub popup: Option<WindowHandle<Popup>>,
    pub popup_frames: Rc<RefCell<u64>>,
    pub input: Rc<RefCell<InputCounters>>,
    /// Hit test of a 20 × 20 grid over the viewport, for the autotest report.
    #[cfg(feature = "autotest")]
    pub hit_test: Option<viewport_surface::HitTestGrid>,
    /// Whether the window was visible and key when the scenario started: a locked session shows neither.
    #[cfg(feature = "autotest")]
    pub window_visible_and_key: Option<(bool, bool)>,
    /// Whether the window was visible on screen as each autotest phase began. An occluded window presents nothing.
    #[cfg(feature = "autotest")]
    /// With `AppKit`'s view of the window and the app on macOS (null elsewhere).
    pub visibility_by_phase: Vec<(&'static str, bool, serde_json::Value)>,
    /// Every change of that view during the scenario, polled every 100 ms: milliseconds, phase, new state.
    #[cfg(feature = "autotest")]
    pub window_changes: Vec<(u64, &'static str, serde_json::Value)>,
    notes: Vec<String>,
    last_command: SharedString,
    canvas: canvas::Board,
    paths: Option<Paths>,
    startup_problem: Option<ViewerError>,
    images: ImageService,
    image: ImageState,
    /// The opened photo and its folder's photos (lot A5).
    photos: Option<Arc<PhotoSession>>,
    reference: Option<usize>,
    #[cfg(feature = "autotest")]
    pub(crate) layout_checks: Vec<(&'static str, usize)>,
    /// Counts the openings, so that a folder listed late never replaces a later opening.
    openings: u64,
    /// The request being opened and when it was asked, until its first pixels are on the GPU.
    opening: Option<(image_service::Ticket, Instant)>,
    /// Milliseconds from each opening to its first pixels on the GPU, preview or full image.
    open_timings: Vec<f64>,
    /// The window title as last set, so that it is set only when it changes.
    title: SharedString,
    /// Camera and photo effects share one presentation loop.
    view_motion_loop: bool,
    _subscriptions: Vec<Subscription>,
}

/// Opens the main window with the viewport layer below it, and returns the window with its shell.
pub fn open(cx: &mut App, options: ShellOptions) -> Option<(AnyWindowHandle, Entity<Shell>)> {
    let bounds = Bounds::centered(None, size(px(1200.0), px(780.0)), cx);
    let window_options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(12.0), px(12.0))),
        }),
        ..WindowOptions::default()
    };
    match ui_kit::open_viewport_window(window_options, cx, |window, cx| {
        cx.new(|cx| Shell::new(window, cx, options))
    }) {
        Ok(opened) => {
            cx.activate(true);
            Some(opened)
        }
        Err(error) => {
            tracing::error!(%error, "cannot open the main window");
            cx.quit();
            None
        }
    }
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>, options: ShellOptions) -> Self {
        let focus = cx.focus_handle();
        let pane_focus = cx.focus_handle().tab_stop(true);
        let search = TextFieldState::new("Filtrer les sources…", window, cx);
        let frame_title = TextFieldState::new("Titre du cadre", window, cx);
        let sources = cx.new(|cx| Table::new("sources", "Sources", SourceRows::new(), cx));
        let subscriptions = vec![
            frame_title.subscribe(window, cx, |shell, event, _, cx| match event {
                TextFieldEvent::Submitted => shell.save_frame(cx),
                TextFieldEvent::Changed => cx.notify(),
                _ => {}
            }),
            search.subscribe(window, cx, |shell, event, _, cx| {
                if event == TextFieldEvent::Changed {
                    let query = shell.search.value(cx);
                    shell
                        .sources
                        .update(cx, |table, cx| table.source_mut(cx).filter(&query));
                }
            }),
            // Lot A6: choosing a source walks its photos.
            cx.subscribe(&sources, |shell, _, event: &TableEvent, cx| {
                let TableEvent::Selected(row) = event;
                shell.open_source_row(*row, cx);
            }),
        ];
        if options.native_viewport {
            // The display headroom moves with brightness, ambient light and display changes, without any layout
            // change: poll it, and retry presents the compositor refused.
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(HEADROOM_POLL).await;
                    let alive = this.update(cx, |this, cx| {
                        // Reduced motion changed in System Settings during the session.
                        let reduce = viewport_surface::reduce_motion();
                        if reduce != cx.reduce_motion() {
                            cx.set_reduce_motion(reduce);
                            this.host.set_reduced_motion(reduce);
                        }
                        if this.host.poll() {
                            this.host.request_repaint();
                            cx.notify();
                        }
                        // A gain map follows the headroom; and an image that arrived before the layer existed
                        // is picked up here.
                        this.sync_viewport(cx);
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        #[cfg(feature = "autotest")]
        if options.native_viewport && std::env::var_os("VIEWPORT_SURFACE_AUTOTEST").is_some() {
            crate::autotest::spawn(window, cx);
        }
        window.focus(&pane_focus, cx);
        let images = options
            .images
            .unwrap_or_else(|| ImageService::beside_executable(None));
        let mut host = if options.native_viewport {
            ViewportHost::new()
        } else {
            ViewportHost::headless()
        };
        host.set_images(images.clone());
        if options.native_viewport {
            // The system's setting; tests set GPUI's own and keep it.
            cx.set_reduce_motion(viewport_surface::reduce_motion());
        }
        host.set_reduced_motion(cx.reduce_motion());
        Self {
            host,
            focus,
            pane_focus,
            search,
            frame_title,
            sources,
            catalog: CatalogState::Loading,
            menu_bar: ui_kit::menu_bar(cx),
            sidebar_width: SIDEBAR_WIDTH,
            popup: None,
            popup_frames: Rc::default(),
            input: Rc::default(),
            #[cfg(feature = "autotest")]
            hit_test: None,
            #[cfg(feature = "autotest")]
            window_visible_and_key: None,
            #[cfg(feature = "autotest")]
            visibility_by_phase: Vec::new(),
            #[cfg(feature = "autotest")]
            window_changes: Vec::new(),
            notes: Vec::new(),
            last_command: SharedString::default(),
            canvas: canvas::Board::new(options.paths.as_ref().map(|p| p.data.clone())),
            paths: options.paths,
            startup_problem: options.startup_problem,
            images,
            image: ImageState::Idle,
            photos: None,
            reference: None,
            #[cfg(feature = "autotest")]
            layout_checks: Vec::new(),
            openings: 0,
            opening: None,
            open_timings: Vec::new(),
            title: SharedString::from(APP_NAME),
            view_motion_loop: false,
            _subscriptions: subscriptions,
        }
    }

    /// Shows the catalogue summary, or why it could not be read.
    pub fn set_catalog(&mut self, result: Result<CatalogSummary, ViewerError>, cx: &mut Context<'_, Self>) {
        match result {
            Ok(summary) => {
                tracing::info!(
                    photos = summary.photos,
                    sources = summary.sources,
                    "catalogue opened read-only"
                );
                let query = self.search.value(cx);
                let recent = summary.recent_sources.clone();
                self.sources
                    .update(cx, |table, cx| table.source_mut(cx).set_sources(recent, &query));
                self.catalog = CatalogState::Ready(summary);
            }
            Err(error) => {
                let causes = crate::error::causes(&error);
                tracing::warn!(%error, %causes, "catalogue unavailable");
                self.catalog = CatalogState::Failed(error);
            }
        }
        cx.notify();
    }

    #[must_use]
    pub const fn catalog(&self) -> &CatalogState {
        &self.catalog
    }

    /// The status bar sentence about the catalogue.
    #[must_use]
    pub fn catalog_status(&self) -> String {
        match &self.catalog {
            CatalogState::Loading => "Lecture du catalogue…".to_owned(),
            CatalogState::Ready(summary) => summary.status_line(),
            CatalogState::Failed(error) => error.user_message().to_owned(),
        }
    }

    /// Asks the image service to decode `path`, off the UI thread; the status bar follows the request. The first
    /// request starts the worker. A later request supersedes this one. The cached preview, when there is one, is
    /// looked up beside the decode and shown until the full image arrives (lot A2).
    pub fn open_image(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        let ticket = self.images.begin();
        self.host.gallery_request(ticket);
        self.configure_gallery();
        self.opening = Some((ticket, Instant::now()));
        let file_name = image_service::file_name(&path);
        self.image = ImageState::Decoding {
            file_name: file_name.clone(),
        };
        let images = self.images.clone();
        let preview_path = path.clone();
        let preview = cx
            .background_executor()
            .spawn(async move { images.preview(ticket, &preview_path) });
        cx.spawn(async move |this, cx| {
            let Some(info) = preview.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // The full image may have arrived first: its state stays.
                if this.images.is_latest(ticket) && matches!(this.image, ImageState::Decoding { .. }) {
                    this.set_image(ImageState::Preview(info), cx);
                }
            });
        })
        .detach();
        let images = self.images.clone();
        let decode = cx
            .background_executor()
            .spawn(async move { images.decode(ticket, &path) });
        let images = self.images.clone();
        cx.spawn(async move |this, cx| {
            let result = decode.await;
            // The window may have closed meanwhile: nothing is left to show then.
            let _ = this.update(cx, |this, cx| {
                if this.images.is_latest(ticket) {
                    let state = match result {
                        Ok(info) => ImageState::Ready(info),
                        Err(error) => ImageState::Failed { file_name, error },
                    };
                    this.set_image(state, cx);
                }
            });
            // The preview is written once the state is shown, so the cache never delays it.
            cx.background_executor()
                .spawn(async move {
                    images.store_previews();
                })
                .await;
        })
        .detach();
        cx.notify();
    }

    /// Decodes ahead the photo the session will show next, off the UI thread, once the current one is ready and on
    /// the screen: decoding takes every core, and started earlier it delayed the current photo's first pixels. A
    /// move to the photo ahead is then answered from memory. The service refuses what would not help: a photo already kept, or
    /// neighbours of a photo too large to keep. Its preview is written to the cache afterwards.
    fn prefetch_neighbour(&self, cx: &Context<'_, Self>) {
        if !matches!(self.image, ImageState::Ready(_)) {
            return;
        }
        let Some(path) = self.photos.as_deref().and_then(PhotoSession::prefetch_path) else {
            return;
        };
        let Some(prefetch) = self.images.plan_prefetch(&path) else {
            return;
        };
        let images = self.images.clone();
        cx.background_executor()
            .spawn(async move {
                if prefetch.run() {
                    images.store_previews();
                }
            })
            .detach();
    }

    /// Shows `state` in the status bar, and brings the viewport in line with the image service.
    pub fn set_image(&mut self, state: ImageState, cx: &mut Context<'_, Self>) {
        self.image = state;
        self.sync_viewport(cx);
        cx.notify();
    }

    /// Shows the image service's current image in the viewport layer (lot A3). The host reads the pixels itself;
    /// their preparation for the GPU runs off the UI thread, and the layer keeps what it shows meanwhile.
    fn sync_viewport(&mut self, cx: &Context<'_, Self>) {
        let palette = theme::palette(cx);
        let background = palette.background.to_rgb();
        let focus = palette.focus_ring.to_rgb();
        self.host.set_theme(
            [background.r, background.g, background.b],
            [focus.r, focus.g, focus.b],
            theme::mode(cx) == theme::Mode::Dark,
        );
        let fallback = match self.image {
            ImageState::Idle => Fallback::Calibration,
            ImageState::Decoding { .. } | ImageState::Preview(_) | ImageState::Ready(_) => Fallback::Keep,
            ImageState::Failed { .. } => Fallback::Blank,
        };
        self.load_thumbnail(cx);
        let Some(job) = self.host.sync_image(fallback) else {
            // Nothing new goes to the GPU, as in a window without a layer: unless a frame is still on its way, the
            // photo ahead has nothing to wait for.
            if !self.host.is_preparing() {
                self.prefetch_neighbour(cx);
            }
            return;
        };
        let prepare = cx.background_executor().spawn(async move { job.run() });
        cx.spawn(async move |this, cx| {
            let frame = prepare.await;
            let _ = this.update(cx, |this, cx| {
                if this.host.accept(frame) {
                    this.drive_view_motion(cx);
                    this.note_first_pixels();
                    // The photo is on the screen: the one ahead can be decoded without delaying it.
                    this.prefetch_neighbour(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Records the time from the opening to its first pixels on the GPU, once per opening: the cached preview
    /// when there is one, the full image otherwise.
    fn note_first_pixels(&mut self) {
        let Some((request, started)) = self.opening else {
            return;
        };
        if self.host.shown_request() != Some(request) {
            return;
        }
        self.opening = None;
        let milliseconds = started.elapsed().as_secs_f64() * 1000.0;
        tracing::info!(target: "images", milliseconds, "first pixels on the GPU");
        self.open_timings.push(milliseconds);
    }

    /// Milliseconds from each opening to its first pixels on the GPU, in the order they were opened.
    #[must_use]
    pub fn open_timings(&self) -> &[f64] {
        &self.open_timings
    }

    /// Opens a photo and, behind it, its folder (lot A5): the photo is decoded at once, and its folder is listed
    /// off the UI thread so that previous and next know where to go. A folder opens on its first photo.
    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        self.reference = None;
        self.openings += 1;
        let opening = self.openings;
        if path.is_dir() {
            self.open_folder(path, opening, cx);
            return;
        }
        self.canvas.open(path.parent(), None);
        self.photos = PhotoSession::open(&path).map(Arc::new);
        self.open_image(path.clone(), cx);
        if self.photos.is_none() {
            return;
        }
        let listing = cx
            .background_executor()
            .spawn(async move { PhotoSession::list(&path) });
        cx.spawn(async move |this, cx| {
            let listing = listing.await;
            let _ = this.update(cx, |this, cx| {
                if this.openings != opening {
                    return;
                }
                let moved = match (listing, this.photos.as_mut()) {
                    (Ok(listing), Some(photos)) => Arc::make_mut(photos).apply_listing(listing),
                    (Err(error), _) => {
                        tracing::warn!(target: "images", %error, "the folder cannot be listed");
                        None
                    }
                    (Ok(_), None) => None,
                };
                // Previous or next was asked before the folder was known.
                if let Some(next) = moved {
                    this.open_image(next, cx);
                } else {
                    this.configure_gallery();
                    this.load_thumbnail(cx);
                    // The photo may have been ready before its folder was known.
                    this.prefetch_neighbour(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_folder(&mut self, folder: PathBuf, opening: u64, cx: &mut Context<'_, Self>) {
        self.photos = None;
        self.configure_gallery();
        let file_name = image_service::file_name(&folder);
        self.set_image(
            ImageState::Decoding {
                file_name: file_name.clone(),
            },
            cx,
        );
        let first = cx
            .background_executor()
            .spawn(async move { PhotoSession::first_in_folder(&folder) });
        cx.spawn(async move |this, cx| {
            let first = first.await;
            let _ = this.update(cx, |this, cx| {
                if this.openings != opening {
                    return;
                }
                let error = match first {
                    Ok(Some(photo)) => {
                        this.open_path(photo, cx);
                        return;
                    }
                    Ok(None) => ViewerError::NoPhotoInFolder,
                    Err(error) => ViewerError::FolderUnreadable(error),
                };
                this.fail_opening(file_name, error, cx);
            });
        })
        .detach();
    }

    /// An opening that found nothing to show says why where the photo would be.
    fn fail_opening(&mut self, file_name: String, error: ViewerError, cx: &mut Context<'_, Self>) {
        let causes = crate::error::causes(&error);
        tracing::warn!(target: "images", %error, %causes, "nothing can be opened");
        // Nothing of this opening will reach the screen: supersede what the service holds.
        let _ = self.images.begin();
        self.set_image(ImageState::Failed { file_name, error }, cx);
    }

    /// Opens the source on the sidebar's visible row `row` (lot A6): its photos are read from the catalogue, off
    /// the UI thread and without writing, in the order the V1's grid shows them, and the first one is opened.
    /// Navigation and the gallery use this same ordering.
    pub fn open_source_row(&mut self, row: usize, cx: &mut Context<'_, Self>) {
        let Some(source) = self.sources.read(cx).source().visible_source(row).cloned() else {
            return;
        };
        let Some(catalog) = self.paths.as_ref().map(|paths| paths.catalog.clone()) else {
            return;
        };
        self.canvas.open(Some(&catalog), Some(source.id));
        self.reference = None;
        self.openings += 1;
        let opening = self.openings;
        self.photos = None;
        self.configure_gallery();
        self.set_image(
            ImageState::Decoding {
                file_name: source.name.clone(),
            },
            cx,
        );
        let photos = cx
            .background_executor()
            .spawn(async move { crate::catalog::read_source_photos(&catalog, source.id) });
        cx.spawn(async move |this, cx| {
            let photos = photos.await;
            let _ = this.update(cx, |this, cx| {
                if this.openings != opening {
                    return;
                }
                let session = match photos.map(PhotoSession::of_list) {
                    Ok(Some(session)) => session,
                    Ok(None) => return this.fail_opening(source.name, ViewerError::NoPhotoInFolder, cx),
                    Err(error) => return this.fail_opening(source.name, error, cx),
                };
                let first = session.requested_path();
                this.photos = Some(Arc::new(session));
                if let Some(first) = first {
                    this.open_image(first, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Goes to another photo of the opened one's folder. At an end of the folder, nothing happens.
    pub fn go(&mut self, command: NavigateCommand, cx: &mut Context<'_, Self>) {
        let next = self
            .photos
            .as_mut()
            .and_then(|photos| Arc::make_mut(photos).navigate(command));
        if let Some(path) = next {
            self.open_image(path, cx);
        }
        cx.notify();
    }

    fn configure_gallery(&mut self) {
        let mut entries = Vec::new();
        let mut active = 0;
        let mut reference = None;
        if let Some(photos) = &self.photos {
            let pos = photos.position();
            active = pos.and_then(|p| usize::try_from(p.index - 1).ok()).unwrap_or(0);
            let total = pos.and_then(|p| usize::try_from(p.total).ok()).unwrap_or(1);
            let start = active / LAYOUT_PAGE_SIZE * LAYOUT_PAGE_SIZE;
            let end = (start + LAYOUT_PAGE_SIZE).min(total);
            reference = self
                .reference
                .filter(|r| *r != active)
                .or_else(|| active.checked_add(1).filter(|i| *i < total))
                .or_else(|| active.checked_sub(1));
            if self.host.layout_mode() == LayoutMode::Canvas && total > LAYOUT_PAGE_SIZE {
                entries = self
                    .canvas
                    .spatial
                    .visible
                    .boxes
                    .keys()
                    .filter_map(|&i| Some((i, photos.path_at(i)?)))
                    .collect();
            } else {
                entries = (start..end)
                    .chain(reference.filter(|i| !(start..end).contains(i)))
                    .filter_map(|i| Some((i, photos.path_at(i)?)))
                    .collect();
            }
        }
        let placements = entries
            .iter()
            .filter_map(|(i, p)| Some((*i, self.canvas.placement(p)?)))
            .collect();
        self.host
            .configure_gallery(self.openings, entries, active, reference);
        self.host.canvas_layouts_mut().set_canvas_placements(placements);
    }

    fn load_thumbnail(&mut self, cx: &Context<'_, Self>) {
        while let Some(job) = self.host.next_thumbnail() {
            let work = cx.background_executor().spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.host.accept_thumbnail(result);
                    this.load_thumbnail(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(crate) fn switch_layout(&mut self, mode: LayoutMode, window: &Window, cx: &mut Context<'_, Self>) {
        self.canvas.draft = None;
        self.configure_gallery();
        self.host
            .switch_layout(mode, cx.reduce_motion() || window.last_input_was_keyboard());
        self.configure_gallery();
        self.canvas.spatial.failed = false;
        self.query_canvas(cx);
        if mode == LayoutMode::Canvas && self.canvas.state.is_none() {
            self.canvas_request(Operation::Read, cx);
        }
        self.load_thumbnail(cx);
        self.drive_view_motion(cx);
        cx.notify();
    }

    fn select_photo(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        if let Some(path) = self
            .photos
            .as_mut()
            .and_then(|p| Arc::make_mut(p).select_index(index))
        {
            self.open_image(path, cx);
        }
    }

    /// Asks for an image or a folder with the system's panel, and opens the answer.
    pub fn prompt_open(cx: &Context<'_, Self>) {
        let chosen = cx.prompt_for_paths(ui_kit::gpui::PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Ouvrir".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = this.update(cx, |this, cx| this.open_path(path, cx));
            }
        })
        .detach();
    }

    /// Where the shown photo stands in its folder: `3 / 57`. `None` until the folder is listed.
    #[must_use]
    pub fn position_label(&self) -> Option<String> {
        self.photos
            .as_deref()
            .and_then(PhotoSession::position)
            .map(crate::photo_session::Position::label)
    }

    /// What assistive technology calls the viewport: the photo it shows, or why it shows none.
    fn viewport_label(&self, unavailable: bool) -> SharedString {
        match &self.image {
            _ if unavailable => SharedString::from("Viewport : couche HDR indisponible"),
            ImageState::Preview(info) | ImageState::Ready(info) => {
                let label = match self.host.layout_mode() {
                    LayoutMode::Grid => "Grille",
                    LayoutMode::Canvas => "Canvas",
                    LayoutMode::Compare => "Compare",
                    LayoutMode::Focus => "Photo",
                };
                SharedString::from(format!("{label} : {}", info.file_name))
            }
            ImageState::Failed { file_name, .. } => {
                SharedString::from(format!("Photo illisible : {file_name}"))
            }
            ImageState::Idle | ImageState::Decoding { .. } => {
                SharedString::from("Viewport : mire de calibration HDR")
            }
        }
    }

    /// The window title: the photo's name before the app's.
    fn window_title(&self) -> SharedString {
        let name = match &self.image {
            ImageState::Idle => return SharedString::from(APP_NAME),
            ImageState::Decoding { file_name } | ImageState::Failed { file_name, .. } => file_name,
            ImageState::Preview(info) | ImageState::Ready(info) => &info.file_name,
        };
        SharedString::from(format!("{name} — {APP_NAME}"))
    }

    fn on_open_image(&mut self, _: &OpenImage, _: &mut Window, cx: &mut Context<'_, Self>) {
        Self::prompt_open(cx);
        self.ran("Ouvrir", cx);
    }

    fn on_next_photo(&mut self, _: &NextPhoto, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.go(NavigateCommand::Next, cx);
    }

    fn on_previous_photo(&mut self, _: &PreviousPhoto, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.go(NavigateCommand::Previous, cx);
    }

    /// Files dropped on the window: the first one is opened.
    fn on_drop_paths(
        &mut self,
        paths: &ui_kit::gpui::ExternalPaths,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(path) = paths.paths().first() {
            self.open_path(path.clone(), cx);
        }
    }

    #[must_use]
    pub const fn image(&self) -> &ImageState {
        &self.image
    }

    /// The image service, which the viewport host will read pixels from (lot A3).
    #[must_use]
    pub const fn images(&self) -> &ImageService {
        &self.images
    }

    /// Names of the sources the sidebar lists, after filtering.
    #[must_use]
    pub fn visible_sources(&self, cx: &App) -> Vec<String> {
        self.sources.read(cx).source().visible_names()
    }

    #[must_use]
    pub fn search_value(&self, cx: &App) -> SharedString {
        self.search.value(cx)
    }

    /// The last command run, shown in the status bar.
    #[must_use]
    pub fn last_command(&self) -> &str {
        &self.last_command
    }

    #[must_use]
    pub fn sidebar_open(&self) -> bool {
        self.sidebar_width > 0.0
    }

    /// Records a diagnostic line for the status bar and the autotest report.
    pub fn note(&mut self, note: String) {
        tracing::info!(target: "viewport", "{note}");
        self.notes.push(note);
    }

    #[cfg(feature = "autotest")]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    fn ran(&mut self, command: &str, cx: &mut Context<'_, Self>) {
        self.last_command = SharedString::from(command.to_owned());
        cx.notify();
    }

    /// Answers whether the camera's view changed with the viewport, so that the chrome renders its zoom again.
    fn paint_viewport(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> bool {
        self.host.set_photo_focus(self.pane_focus.is_focused(window));
        let view_changed = self.host.paint(bounds, window);
        // Window-level taps: every pointer event GPUI dispatches during this frame.
        let inside = move |position: ui_kit::Point<Pixels>| bounds.contains(&position);
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.mouse_down += 1;
                input.pointer_in_viewport += u64::from(inside(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.mouse_up += 1;
                input.pointer_in_viewport += u64::from(inside(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.mouse_move += 1;
                input.pointer_in_viewport += u64::from(inside(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.scroll += 1;
                input.pointer_in_viewport += u64::from(inside(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &PinchEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.pinch += 1;
                input.pointer_in_viewport += u64::from(inside(event.position));
            }
        });
        view_changed
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<'_, Self>) {
        self.sidebar_width = if self.sidebar_open() { 0.0 } else { SIDEBAR_WIDTH };
        self.ran("Barre latérale", cx);
    }

    /// Starts or stops the animation. Frames are presented asynchronously by an engine-owned loop, without GPUI
    /// frames, as content changes will be.
    pub fn toggle_animation(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let on = !self.host.animating();
        self.host.set_animating(on);
        if on {
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(ANIMATION_INTERVAL).await;
                    let running =
                        this.update(cx, |this, _| this.host.animating() && this.host.present_async());
                    if !matches!(running, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        } else {
            self.host.request_repaint();
        }
        self.ran("Mire : animation", cx);
    }

    /// Opens or closes a popover window over the viewport (check M5).
    pub fn toggle_popup(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if let Some(popup) = self.popup.take() {
            let _closed = popup.update(cx, |_, window, _| window.remove_window());
            cx.notify();
            return;
        }
        let Some(viewport) = self.host.bounds() else {
            return;
        };
        let origin = ui_kit::anchored_origin(window, viewport, point(px(40.0), px(30.0)));
        let options = ui_kit::popover_options(origin, size(px(300.0), px(190.0)), false);
        let frames = self.popup_frames.clone();
        match ui_kit::open_popover(cx, options, |_, cx| cx.new(|_| Popup { frames })) {
            Ok(handle) => self.popup = Some(handle),
            Err(error) => self.note(format!("popup failed: {error}")),
        }
        self.ran("Mire : popover", cx);
    }

    fn read_back(&mut self, cx: &mut Context<'_, Self>) {
        self.host.read_back();
        self.ran("Mire : relecture", cx);
    }

    /// Runs command `index` of [`COMMANDS`] as if its shortcut was pressed in the viewport. The palette calls it:
    /// its dialog is outside the shell in the dispatch tree.
    pub fn run_command(&self, index: usize, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(command) = COMMANDS.get(index) else {
            return;
        };
        window.focus(&self.pane_focus, cx);
        window.dispatch_action((command.action)(), cx);
    }

    fn on_open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<'_, Self>) {
        let shell = cx.entity();
        let entries: Rc<[ui_kit::PaletteEntry]> = commands::palette_entries(cfg!(target_os = "macos")).into();
        ui_kit::open_command_palette(window, cx, entries, move |index, window, cx| {
            shell.update(cx, |shell, cx| shell.run_command(index, window, cx));
        });
        self.ran("Palette de commandes", cx);
    }

    fn on_help(&mut self, _: &ShowShortcutHelp, window: &mut Window, cx: &mut Context<'_, Self>) {
        let rows = ShortcutRows {
            columns: vec![
                TableColumn::new("Commande", 320.0),
                TableColumn::new("Raccourci", 160.0),
            ],
            rows: help_rows(cfg!(target_os = "macos")),
        };
        let table = cx.new(|cx| Table::new("shortcut-help", "Raccourcis clavier", rows, cx));
        ui_kit::open_message_dialog(window, cx, "Raccourcis clavier", 540.0, move |_, _| {
            div().h(px(360.0)).child(table.clone()).into_any_element()
        });
        self.ran("Aide des raccourcis", cx);
    }

    fn on_about(&mut self, _: &About, window: &mut Window, cx: &mut Context<'_, Self>) {
        ui_kit::open_message_dialog(window, cx, APP_NAME, 460.0, |_, _| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(
                    commands::about_lines()
                        .into_iter()
                        .enumerate()
                        .map(|(index, line)| text_with_id(("about-line", index), line)),
                )
                .into_any_element()
        });
        self.ran("À propos", cx);
    }

    fn on_diagnostics(&mut self, _: &ShowDiagnostics, window: &mut Window, cx: &mut Context<'_, Self>) {
        let mut lines = vec![self.catalog_status()];
        lines.extend(self.image.status_line());
        if let Some(paths) = &self.paths {
            // Shown to the person on screen, never written to the log.
            lines.push(format!("Journal : {}", paths.logs.display()));
            lines.push(format!("Catalogue (lecture seule) : {}", paths.catalog.display()));
        }
        if let Some(problem) = &self.startup_problem {
            lines.push(problem.user_message().to_owned());
        }
        ui_kit::open_message_dialog(window, cx, "Journal de diagnostic", 560.0, move |_, _| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(
                    lines
                        .iter()
                        .enumerate()
                        .map(|(index, line)| text_with_id(("diagnostics-line", index), line.clone())),
                )
                .into_any_element()
        });
        self.ran("Journal de diagnostic", cx);
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.search.focus(window, cx);
        self.ran("Filtrer les sources", cx);
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.toggle_sidebar(cx);
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<'_, Self>) {
        theme::toggle(cx);
        self.sync_viewport(cx);
        self.ran("Thème", cx);
    }

    fn on_toggle_calibration(&mut self, _: &ToggleCalibration, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.host.toggle_calibration();
        self.ran("Mire", cx);
    }

    /// Sends the camera a command (lot A4). The camera lives in the viewport host, which presents the new view
    /// at once; the chrome only shows the zoom the host reports.
    pub fn view_command(&mut self, command: PhotoViewCommand, cx: &mut Context<'_, Self>) {
        if self.host.apply_view(command) {
            cx.notify();
        }
    }

    /// Sends the camera a command that travels on the spring (M1) when given with the pointer. From the keyboard,
    /// or with reduced motion, it arrives at once: a frequent or keyboard action is never animated.
    pub fn view_command_travelling(
        &mut self,
        command: PhotoViewCommand,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let motion = if window.last_input_was_keyboard() || cx.reduce_motion() {
            PhotoMotion::Instant
        } else {
            PhotoMotion::Travel
        };
        if self.host.apply_view_with(command, motion) {
            cx.notify();
        }
        self.drive_view_motion(cx);
    }

    /// Presents the camera, reveal and hover together until they settle.
    fn drive_view_motion(&mut self, cx: &Context<'_, Self>) {
        if self.view_motion_loop || !self.host.view_in_motion() {
            return;
        }
        self.view_motion_loop = true;
        cx.spawn(async move |this, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor().timer(FLIGHT_INTERVAL).await;
                let now = Instant::now();
                let dt = now.duration_since(last).as_secs_f32().min(MAX_FLIGHT_STEP);
                last = now;
                let running = this.update(cx, |this, cx| {
                    this.host.advance_view(dt);
                    let moving = this.host.view_in_motion();
                    if !moving {
                        this.view_motion_loop = false;
                        cx.notify();
                    }
                    moving
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// A window position in logical pixels from the viewport's top-left corner.
    fn viewport_point(&self, position: ui_kit::Point<Pixels>) -> Option<[f32; 2]> {
        let origin = self.host.bounds()?.origin;
        Some([f32::from(position.x - origin.x), f32::from(position.y - origin.y)])
    }

    fn on_fit_photo(&mut self, _: &FitPhoto, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.view_command_travelling(PhotoViewCommand::Fit, window, cx);
    }

    fn on_actual_size(&mut self, _: &ActualSize, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.view_command_travelling(PhotoViewCommand::ActualSize { anchor: None }, window, cx);
    }

    fn on_toggle_fit(&mut self, _: &ToggleFit, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.view_command_travelling(PhotoViewCommand::ToggleFit { anchor: None }, window, cx);
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<'_, Self>) {
        let command = PhotoViewCommand::ZoomBy {
            anchor: None,
            delta_log2: PHOTO_ZOOM_STEP_LOG2,
        };
        self.view_command_travelling(command, window, cx);
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<'_, Self>) {
        let command = PhotoViewCommand::ZoomBy {
            anchor: None,
            delta_log2: -PHOTO_ZOOM_STEP_LOG2,
        };
        self.view_command_travelling(command, window, cx);
    }

    /// A press in the viewport: a double-click goes from the fit to 100 % about the pointer and back, and any
    /// other press starts a drag of the photo.
    fn on_viewport_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<'_, Self>) {
        window.focus(&self.pane_focus, cx);
        let Some(position) = self.viewport_point(event.position) else {
            return;
        };
        if self.host.canvas_layouts().canvas_overview() {
            if event.click_count >= 2
                && let Some(cell) = self
                    .host
                    .hit_photo(position)
                    .and_then(|i| self.host.canvas_layouts().canvas_cell(i))
            {
                self.host.canvas_layouts_mut().frame_canvas(cell);
                self.query_canvas(cx);
                self.host.present_async();
                cx.notify();
            } else {
                self.view_command(PhotoViewCommand::DragStart { position }, cx);
            }
            return;
        }
        if self.host.layout_mode() == LayoutMode::Canvas && event.click_count == 1 {
            let hit = self.host.hit_photo(position);
            if self.canvas.ready()
                && self
                    .host
                    .canvas_layouts_mut()
                    .canvas_press(position, event.modifiers.shift)
            {
                if !event.modifiers.shift
                    && let Some(i) = hit.filter(|i| self.host.canvas_layouts().canvas_selected(*i))
                {
                    self.select_photo(i, cx);
                }
                self.host.present_async();
            } else if hit.is_none() && !event.modifiers.shift {
                self.view_command(PhotoViewCommand::DragStart { position }, cx);
            }
            cx.notify();
            return;
        }
        if self.host.layout_mode() != LayoutMode::Focus {
            if let Some(index) = self.host.hit_photo(position) {
                if event.modifiers.shift {
                    self.reference = Some(index);
                    self.configure_gallery();
                    self.load_thumbnail(cx);
                    cx.notify();
                    return;
                }
                if self.host.layout_mode() == LayoutMode::Compare
                    && let Some(old) = self
                        .photos
                        .as_deref()
                        .and_then(PhotoSession::position)
                        .and_then(|p| usize::try_from(p.index - 1).ok())
                    && index != old
                {
                    self.reference = Some(old);
                }
                self.select_photo(index, cx);
                if event.click_count >= 2 {
                    self.switch_layout(LayoutMode::Focus, window, cx);
                    return;
                }
            }
            self.view_command(PhotoViewCommand::DragStart { position }, cx);
            return;
        }
        if event.click_count >= 2 {
            let command = PhotoViewCommand::ToggleFit {
                anchor: Some(position),
            };
            self.view_command_travelling(command, window, cx);
        } else {
            self.view_command(PhotoViewCommand::DragStart { position }, cx);
        }
    }

    fn on_viewport_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.host.set_pointer(self.viewport_point(event.position));
        self.drive_view_motion(cx);
        if !self.host.is_dragging_view() {
            return;
        }
        if let Some(position) = self.viewport_point(event.position) {
            self.view_command(PhotoViewCommand::DragTo { position }, cx);
        }
    }

    fn on_viewport_release(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.host.canvas_layouts().canvas_editing() {
            if let Some(position) = self.viewport_point(event.position) {
                self.view_command(PhotoViewCommand::DragTo { position }, cx);
            }
            self.commit_canvas(cx);
            cx.notify();
        }
        self.view_command(PhotoViewCommand::DragEnd, cx);
    }

    /// A trackpad scroll moves the photo; a wheel, or a scroll with ⌘ or Ctrl held, zooms about the pointer.
    fn on_viewport_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(position) = self.viewport_point(event.position) else {
            return;
        };
        let (delta, precise) = match event.delta {
            ui_kit::gpui::ScrollDelta::Pixels(delta) => ([f32::from(delta.x), f32::from(delta.y)], true),
            ui_kit::gpui::ScrollDelta::Lines(delta) => ([delta.x, delta.y], false),
        };
        let command = if precise && !event.modifiers.platform && !event.modifiers.control {
            PhotoViewCommand::PanBy { delta }
        } else {
            // A wheel notch is a quarter of a stop; 200 px of trackpad travel is one stop.
            let stops = if precise {
                delta[1] / 200.0
            } else {
                delta[1] * 0.25
            };
            PhotoViewCommand::ZoomBy {
                anchor: Some(position),
                delta_log2: f64::from(stops),
            }
        };
        self.view_command(command, cx);
    }

    /// A pinch zooms about its centre. GPUI gives the change as a ratio: 0.1 is 10 % larger.
    fn on_viewport_pinch(&mut self, event: &PinchEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(position) = self.viewport_point(event.position) else {
            return;
        };
        let ratio = f64::from(1.0 + event.delta);
        if ratio > 0.0 {
            let command = PhotoViewCommand::ZoomBy {
                anchor: Some(position),
                delta_log2: ratio.log2(),
            };
            self.view_command(command, cx);
        }
    }

    fn on_toggle_fullscreen(
        &mut self,
        _: &ToggleFullscreen,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        window.toggle_fullscreen();
        self.ran("Plein écran", cx);
    }

    fn on_close_overlay(&mut self, _: &CloseOverlay, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.popup.is_some() {
            self.toggle_popup(window, cx);
        } else if self.host.canvas_layouts_mut().cancel_canvas_gesture() {
            self.host.present_async();
            cx.notify();
        }
    }

    fn on_toggle_animation(&mut self, _: &ToggleAnimation, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.toggle_animation(window, cx);
    }

    fn on_toggle_popover(&mut self, _: &TogglePopover, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.toggle_popup(window, cx);
    }

    fn on_read_back(&mut self, _: &ReadBack, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.read_back(cx);
    }

    #[cfg_attr(
        not(feature = "autotest"),
        allow(clippy::unused_self, reason = "the report exists in autotest builds only")
    )]
    fn on_write_report(&mut self, _: &WriteReport, _: &mut Window, cx: &mut Context<'_, Self>) {
        #[cfg(feature = "autotest")]
        {
            let file = crate::autotest::write_report(self, "manual");
            self.note(format!("wrote {file}"));
        }
        cx.notify();
    }

    fn calibration_status(&self) -> String {
        let input = *self.input.borrow();
        let last_sync = self.host.frames().last().map_or(0, |frame| frame.record.sync_us);
        format!(
            "{} · entrée GPUI {} (viewport {}) · couche {} · frames {} · sync {} µs{}",
            self.host.status(),
            input.mouse_down + input.mouse_up + input.scroll + input.pinch + input.key_down,
            input.pointer_in_viewport,
            viewport_surface::layer_events(),
            self.host.frames().len(),
            last_sync,
            self.notes.last().map_or_default(|note| format!(" · {note}")),
        )
    }

    fn toolbar(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let palette = theme::palette(cx);
        let dark = theme::mode(cx) == Mode::Dark;
        let calibration = self.host.is_native();
        let mac = cfg!(target_os = "macos");
        let hint = |id: &str| {
            keymap::shortcut(id)
                .and_then(|shortcut| shortcut.platform_keys(mac).first())
                .map_or_default(|key| keymap::display_keys(key, mac))
        };
        div()
            .id("toolbar")
            .role(Role::Toolbar)
            .aria_label("Barre d’outils")
            .h(px(40.0))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .when(mac, |this| this.pl(px(80.0)))
            .when(!mac, Styled::pl_2)
            .pr_2()
            .bg(palette.panel)
            .border_b_1()
            .border_color(palette.border)
            .child(
                toggle_button("toolbar-sidebar", "Barre latérale", self.sidebar_open())
                    .style(ButtonStyle::Quiet)
                    .compact()
                    .shortcut_hint(hint("sidebar"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .child(
                div().w(px(240.0)).child(
                    text_field("toolbar-search", "Filtrer les sources", &self.search)
                        .compact()
                        .clearable(),
                ),
            )
            .child(div().flex_1())
            .when(calibration, |this| {
                this.child(
                    toggle_button("toolbar-animation", "Animation", self.host.animating())
                        .style(ButtonStyle::Quiet)
                        .compact()
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_animation(window, cx))),
                )
                .child(
                    toggle_button("toolbar-popover", "Popover", self.popup.is_some())
                        .style(ButtonStyle::Quiet)
                        .compact()
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_popup(window, cx))),
                )
                .child(
                    button("toolbar-readback", "Relecture")
                        .style(ButtonStyle::Quiet)
                        .compact()
                        .on_click(cx.listener(|this, _, _, cx| this.read_back(cx))),
                )
                // Pure UI white: the SDR reference the HDR patches are compared against (check M7).
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(0x00ff_ffff))
                        .text_color(rgb(0x0000_0000))
                        .text_xs()
                        .child(text("Blanc UI")),
                )
            })
            .child(
                button("toolbar-palette", "Commandes")
                    .style(ButtonStyle::Quiet)
                    .compact()
                    .shortcut_hint(hint("palette"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.on_open_palette(&OpenPalette, window, cx)),
                    ),
            )
            .child(
                toggle_button("toolbar-theme", "Thème sombre", dark)
                    .style(ButtonStyle::Quiet)
                    .compact()
                    .shortcut_hint(hint("theme"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.on_toggle_theme(&ToggleTheme, window, cx)),
                    ),
            )
            // Containers are queryable by tests once registered: their IDs are test contracts.
            .test_support()
    }

    fn layout_bar(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let mut bar = div()
            .id("layout-bar")
            .role(Role::Toolbar)
            .aria_label("Vues photo")
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .bg(theme::palette(cx).panel);
        for (id, title, mode) in [
            ("layout-grid", "Grille", LayoutMode::Grid),
            ("layout-canvas", "Canvas", LayoutMode::Canvas),
            ("layout-focus", "Focus", LayoutMode::Focus),
            ("layout-compare", "Compare", LayoutMode::Compare),
        ] {
            bar = bar.child(
                toggle_button(id, title, self.host.layout_mode() == mode)
                    .compact()
                    .on_click(cx.listener(move |this, _, window, cx| this.switch_layout(mode, window, cx))),
            );
        }
        if self.host.layout_mode() == LayoutMode::Canvas {
            let state = self.canvas.state.as_ref();
            bar = bar
                .child(
                    button("canvas-frame-new", "Nouveau cadre")
                        .compact()
                        .disabled(!self.canvas.ready() || self.host.canvas_layouts().moving())
                        .on_click(cx.listener(|this, _, window, cx| this.edit_frame(None, window, cx))),
                )
                .child(
                    button("canvas-undo", "Annuler")
                        .compact()
                        .disabled(self.canvas.busy || !state.is_some_and(|s| s.can_undo))
                        .on_click(cx.listener(|this, _, _, cx| this.canvas_request(Operation::Undo, cx))),
                )
                .child(
                    button("canvas-redo", "Rétablir")
                        .compact()
                        .disabled(self.canvas.busy || !state.is_some_and(|s| s.can_redo))
                        .on_click(cx.listener(|this, _, _, cx| this.canvas_request(Operation::Redo, cx))),
                );
        }
        if self.host.canvas_layouts().canvas_overview() {
            bar = bar.child(text(format!(
                "Vue d’ensemble · {} photos",
                group_digits(self.canvas.spatial.visible.count as u64)
            )));
        }
        let pos = self.photos.as_deref().and_then(PhotoSession::position);
        if let Some((active, total)) =
            pos.and_then(|p| Some((usize::try_from(p.index - 1).ok()?, usize::try_from(p.total).ok()?)))
        {
            if self.host.layout_mode() == LayoutMode::Compare && total > 1 {
                bar = bar.child(
                    toggle_button("layout-reference", "Fixer la référence", self.reference.is_some())
                        .compact()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.reference = if this.reference.is_some() {
                                None
                            } else {
                                Some(if active + 1 < total {
                                    active + 1
                                } else {
                                    active - 1
                                })
                            };
                            this.configure_gallery();
                            this.load_thumbnail(cx);
                            cx.notify();
                        })),
                );
            }
            if total > LAYOUT_PAGE_SIZE && self.host.layout_mode() == LayoutMode::Grid {
                let page = active / LAYOUT_PAGE_SIZE;
                if page > 0 {
                    bar = bar.child(button("layout-prev", "Page précédente").compact().on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.select_photo((page - 1) * LAYOUT_PAGE_SIZE, cx);
                        }),
                    ));
                }
                if (page + 1) * LAYOUT_PAGE_SIZE < total {
                    bar = bar.child(
                        button("layout-next", "Page suivante")
                            .compact()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_photo((page + 1) * LAYOUT_PAGE_SIZE, cx);
                            })),
                    );
                }
            }
        }
        if self.host.layout_mode() != LayoutMode::Focus && self.host.missing_thumbnails() > 0 {
            bar = bar.child(text(format!(
                "Vignettes indisponibles : {}",
                self.host.missing_thumbnails()
            )));
        }
        bar
    }

    fn sidebar(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let palette = theme::palette(cx);
        let empty = match &self.catalog {
            CatalogState::Loading => Some("Lecture du catalogue…"),
            CatalogState::Ready(summary) if summary.recent_sources.is_empty() => {
                Some("Aucune source récente.")
            }
            CatalogState::Ready(_) => None,
            CatalogState::Failed(_) => Some("Catalogue indisponible."),
        };
        div()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label("Sources")
            .w(px(self.sidebar_width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(palette.panel)
            .border_r_1()
            .border_color(palette.border)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(palette.muted_foreground)
                    .child(text("SOURCES")),
            )
            .child(empty.map_or_else(
                || {
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.sources.clone())
                        .into_any_element()
                },
                |message| {
                    div()
                        .px_3()
                        .text_xs()
                        .text_color(palette.muted_foreground)
                        .child(text(message))
                        .into_any_element()
                },
            ))
            .test_support()
    }

    fn viewport(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let entity = cx.entity();
        let readback = self.host.readback().and_then(|readback| {
            readback
                .surface
                .as_ref()
                .or(readback.offscreen.as_ref())
                .map(|report| {
                    format!(
                        "relecture ({}) : rampe max {:.2}, vert P3 {:?}, paliers 8 bits {} contre f16 {}",
                        report.source,
                        report.ramp_max_value,
                        report.p3_green_wide,
                        report.banding_unique_8bit,
                        report.banding_unique_f16
                    )
                })
        });
        let unavailable = self.host.is_unavailable();
        let failure = match &self.image {
            ImageState::Failed { error, .. } => Some(error.user_message()),
            _ => None,
        };
        let palette = theme::palette(cx);
        // The viewport region paints nothing, so GPUI leaves alpha 0 here and the layer shows. Without a layer it
        // paints the window background instead: a transparent region would show the desktop (X11) or garbage.
        div()
            .id("viewport")
            .role(Role::Image)
            .aria_label(self.viewport_label(unavailable))
            .when(self.host.layout_mode() == LayoutMode::Canvas, |el| el.key_context(keymap::CANVAS_CONTEXT))
            .track_focus(&self.pane_focus)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_viewport_press))
            .on_mouse_move(cx.listener(Self::on_viewport_move))
            .on_hover(cx.listener(|this, inside: &bool, window, cx| {
                let point = if *inside { this.viewport_point(window.mouse_position()) } else { None };
                this.host.set_pointer(point);
                this.drive_view_motion(cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_viewport_release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_viewport_release))
            .on_scroll(cx.listener(Self::on_viewport_scroll))
            .on_pinch(cx.listener(Self::on_viewport_pinch))
            .flex_1()
            .h_full()
            .relative()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        let view_changed = entity.update(cx, |this, cx| {
                            let changed = this.paint_viewport(bounds, window);
                            this.drive_view_motion(cx);
                            this.query_canvas(cx);
                            changed
                        });
                        if view_changed {
                            // The chrome rendered its zoom before this paint. Ask for another frame once this
                            // one is done, rather than from inside the paint.
                            let entity = entity.clone();
                            cx.defer(move |cx| entity.update(cx, |_, cx| cx.notify()));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .overflow_hidden()
            .children(self.canvas_overlays(cx))
            .when(unavailable, |this| {
                this.bg(palette.background)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(palette.muted_foreground)
                    .child(text_with_id(
                        "viewport-unavailable",
                        "Couche HDR indisponible : la mire n’est pas affichée. La raison est dans la barre d’état.",
                    ))
            })
            .when_some(failure, |this, message| this.child(failure_notice(message, palette)))
            .when(self.host.is_native() && self.host.shows_calibration() && !unavailable, |this| {
                this.child(div().absolute().top(px(6.0)).left(px(6.0)).child(overlay_label(
                    "label-ramp",
                    "rampe de luminance 0 → max (repère noir = 1,0, rouge = marge)",
                )))
                .child(
                    div()
                        .absolute()
                        .top(relative(0.25))
                        .left(px(6.0))
                        .child(overlay_label("label-steps", "paliers 0,5 1 1,5 2 3 4 6 8 12 16")),
                )
                .child(
                    div()
                        .absolute()
                        .top(relative(0.35))
                        .left(px(6.0))
                        .child(overlay_label(
                            "label-p3",
                            "Display P3 R V B (gauche étendu | droite écrêté sRGB)",
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .top(relative(0.53))
                        .left(px(6.0))
                        .child(overlay_label(
                            "label-rec2020",
                            "Rec.2020 R V B (gauche étendu | droite écrêté sRGB)",
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .top(relative(0.71))
                        .left(px(6.0))
                        .child(overlay_label(
                            "label-banding",
                            "dégradé 0..0,08 linéaire : haut sRGB 8 bits, bas f16",
                        )),
                )
            })
            .when_some(readback, |this, line| {
                this.child(
                    div()
                        .absolute()
                        .bottom(px(30.0))
                        .left(px(6.0))
                        .child(overlay_label("label-readback", line)),
                )
            })
            .test_support()
    }

    fn status_bar(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let palette = theme::palette(cx);
        let catalog = self.catalog_status();
        let problem = match (&self.catalog, &self.startup_problem) {
            (CatalogState::Failed(_), _) | (_, None) => None,
            (_, Some(problem)) => Some(problem.user_message()),
        };
        div()
            .id("status-bar")
            .role(Role::Status)
            .aria_label("Barre d’état")
            .h(px(24.0))
            .flex_none()
            .flex()
            .items_center()
            .gap_4()
            .px_3()
            .bg(palette.panel)
            .border_t_1()
            .border_color(palette.border)
            .text_xs()
            .text_color(palette.muted_foreground)
            .child(status_item("status-catalog", catalog.into()))
            .when_some(self.image.status_line(), |this, image| {
                this.child(status_item("status-image", image.into()))
            })
            .when_some(self.position_label(), |this, position| {
                this.child(status_item("status-position", position.into()))
            })
            .when_some(self.host.reduction_note(), |this, note| {
                this.child(status_item("status-image-scale", note.into()))
            })
            .when_some(self.host.zoom_label(), |this, zoom| {
                this.child(status_item("status-zoom", zoom.into()))
            })
            .when_some(problem, |this, problem| {
                this.child(status_item("status-problem", problem.into()))
            })
            .child(div().flex_1())
            .when(self.host.is_native(), |this| {
                this.child(text_with_id("status-calibration", self.calibration_status()))
            })
            .when(!self.last_command.is_empty(), |this| {
                this.child(status_item("status-command", self.last_command.clone()))
            })
            .test_support()
    }
}

/// Why no photo is shown, where the photo would be, in a box that reads over any background.
fn failure_notice(message: &'static str, palette: theme::Palette) -> impl IntoElement {
    div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .px_4()
                .py_3()
                .rounded_md()
                .border_1()
                .border_color(palette.border)
                .bg(palette.panel)
                .text_sm()
                .text_color(palette.foreground)
                // One `Label` node named by the sentence, as in the status bar.
                .child(status_item("viewport-error", message.into())),
        )
}

/// One status bar item: a single `Label` node named by its text, so assistive technology reads it once.
fn status_item(id: &'static str, content: SharedString) -> impl IntoElement {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(content.clone())
        .child(decorative_text(content))
        .test_support()
}

/// A label over the calibration pattern: white on translucent black, legible over any patch.
fn overlay_label(id: &'static str, content: impl Into<SharedString>) -> impl IntoElement {
    div()
        .px_1()
        .text_xs()
        .text_color(rgb(0x00ff_ffff))
        .bg(rgba(0x0000_0088))
        .child(text_with_id(id, content))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let title = self.window_title();
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
        let palette = theme::palette(cx);
        div()
            .id("shell")
            .key_context(VIEWER_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_open_palette))
            .on_action(cx.listener(Self::on_help))
            .on_action(cx.listener(Self::on_about))
            .on_action(cx.listener(Self::on_diagnostics))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_toggle_fullscreen))
            .on_action(cx.listener(Self::on_close_overlay))
            .on_action(
                cx.listener(|this, _: &keymap::CanvasUndo, _, cx| this.canvas_request(Operation::Undo, cx)),
            )
            .on_action(
                cx.listener(|this, _: &keymap::CanvasRedo, _, cx| this.canvas_request(Operation::Redo, cx)),
            )
            .on_action(cx.listener(Self::on_toggle_calibration))
            .on_action(cx.listener(Self::on_open_image))
            .on_action(cx.listener(Self::on_next_photo))
            .on_action(cx.listener(Self::on_previous_photo))
            .on_drop(cx.listener(Self::on_drop_paths))
            .on_action(cx.listener(Self::on_fit_photo))
            .on_action(cx.listener(Self::on_actual_size))
            .on_action(cx.listener(Self::on_toggle_fit))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_toggle_animation))
            .on_action(cx.listener(Self::on_toggle_popover))
            .on_action(cx.listener(Self::on_read_back))
            .on_action(cx.listener(Self::on_write_report))
            .on_key_down(cx.listener(|this, _: &KeyDownEvent, _, _| this.input.borrow_mut().key_down += 1))
            .on_key_up(cx.listener(|this, _: &KeyUpEvent, _, _| this.input.borrow_mut().key_up += 1))
            .size_full()
            .flex()
            .flex_col()
            .text_sm()
            .text_color(palette.foreground)
            .when_some(self.menu_bar.clone(), ParentElement::child)
            .child(self.toolbar(cx))
            .when(self.photos.is_some(), |el| el.child(self.layout_bar(cx)))
            .when_some(self.canvas.draft, |el, (id, _)| {
                el.child(self.frame_editor(id, cx))
            })
            .child(
                div()
                    .id("main")
                    .key_context(PANE_CONTEXT)
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(cx))
                    .child(self.viewport(cx)),
            )
            .child(self.status_bar(cx))
    }
}

/// A popover window over the viewport (check M5).
pub struct Popup {
    frames: Rc<RefCell<u64>>,
}

impl Render for Popup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        *self.frames.borrow_mut() += 1;
        let palette = theme::palette(cx);
        div()
            .id("viewport-popup")
            .size_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .text_color(palette.foreground)
            .text_sm()
            .child(text("Popover GPUI au-dessus du viewport"))
            .child(
                div()
                    .h(px(28.0))
                    .rounded_sm()
                    .bg(rgb(0x00ff_ffff))
                    .text_color(rgb(0x0000_0000))
                    .px_2()
                    .child(text("Blanc UI #FFFFFF")),
            )
            .child(
                div()
                    .h(px(28.0))
                    .rounded_sm()
                    .bg(rgba(0xffff_ff80))
                    .text_color(rgb(0x0000_0000))
                    .px_2()
                    .child(text("Blanc à 50 % au-dessus du HDR")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.muted_foreground)
                    .child(text("Échap ou p pour fermer")),
            )
    }
}
