//! Infinite Viewer with a Rune chrome and its session in Blood: a vertical slice, macOS first.
//!
//! - Blood (`blood/session`): the order of the photos, and the moves among them.
//! - Rune: the window, the toolbar, the status line, the keyboard and accessibility.
//! - Rust, unchanged from the v2: the decode worker process, the colour pipeline and the HDR viewport layer.

mod session;
mod viewport;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use decoded_image::DecodedImage;
use media_transport::ClientOptions;
use rune::tok::type_;
use rune::{
    App, AppSpec, Color, Cx, El, FileDialogOptions, Key, KeyEvent, Latest, NativeView, Tx, Waker, col, el,
    row, text,
};
use session::{Move, Session};
use viewer_controller::image_service::{ImageInfo, ImageService, file_name};
use viewport::{Gpu, Viewport};
use viewport_engine::PhotoViewCommand;
use viewport_renderer::{UploadedImage, prepare};

struct Decoded {
    info: ImageInfo,
    /// `None` when the GPU was not there yet: see [`State::attach`].
    photo: Option<(UploadedImage, [u32; 2])>,
}

struct State {
    images: ImageService,
    session: Option<Session>,
    info: Option<ImageInfo>,
    error: Option<String>,
    decode: Latest<Result<Decoded, String>>,
    listing: Latest<(PathBuf, Vec<PathBuf>)>,
    slot: NativeView,
    viewport: Option<Viewport>,
    /// The viewport is tried once: a machine that refuses it would refuse it at every frame.
    viewport_tried: bool,
    gpu: Option<Gpu>,
    zoom: Option<u32>,
    waker: Option<Waker>,
}

impl State {
    fn new() -> Self {
        let mut state = Self {
            images: ImageService::new(|_| Ok(ClientOptions::new(worker_path()))),
            session: None,
            info: None,
            error: None,
            decode: Latest::default(),
            listing: Latest::default(),
            slot: NativeView::new(),
            viewport: None,
            viewport_tried: false,
            gpu: None,
            zoom: None,
            waker: None,
        };
        if let Some(path) = initial_path() {
            state.open(path);
        }
        state
    }

    /// Opens a photo and lists its folder behind it.
    fn open(&mut self, path: PathBuf) {
        self.session = Some(Session::open(path.clone()));
        self.listing.request_opt(path, |opened| {
            let photos = Session::siblings(&opened).ok()?;
            Some((opened, photos))
        });
        self.show();
    }

    /// Decodes the session's photo. The one on screen stays until the new one is ready.
    fn show(&mut self) {
        let Some(path) = self
            .session
            .as_ref()
            .and_then(Session::current)
            .map(Path::to_owned)
        else {
            return;
        };
        let (images, gpu, ticket) = (self.images.clone(), self.gpu.clone(), self.images.begin());
        self.error = None;
        self.decode.request(path, move |path| {
            let info = images
                .decode(ticket, &path)
                .map_err(|error| error.user_message().to_owned())?;
            let image = images.current_image().ok_or("La photo a été remplacée.")?;
            let photo = gpu.map(|gpu| upload(&image, &gpu)).transpose()?;
            Ok(Decoded { info, photo })
        });
    }

    fn go(&mut self, to: Move) {
        if self.session.as_mut().is_some_and(|session| session.go(to)) {
            self.show();
        }
    }

    /// Puts the viewport in Rune's slot once the window is there, and shows a photo decoded before it.
    fn attach(&mut self) -> bool {
        if self.viewport_tried || !self.slot.in_window() {
            return false;
        }
        let Some(waker) = self.waker.clone() else {
            return false;
        };
        self.viewport_tried = true;
        match Viewport::attach(&self.slot, waker) {
            Ok((viewport, gpu)) => {
                self.viewport = Some(viewport);
                self.gpu = Some(gpu);
                if self.info.is_some() {
                    self.show();
                }
            }
            Err(error) => self.error = Some(format!("Affichage indisponible : {error}")),
        }
        true
    }

    fn receive(&mut self, decoded: Result<Decoded, String>) {
        match decoded {
            Ok(Decoded { info, photo }) => {
                self.info = Some(info);
                match (photo, &self.viewport) {
                    (Some((photo, size)), Some(viewport)) => viewport.show(photo, size),
                    // Decoded before the GPU was known: decode again now that it is.
                    (None, Some(_)) => self.show(),
                    (_, None) => {}
                }
                self.decode_ahead();
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn decode_ahead(&self) {
        let ahead = self
            .session
            .as_ref()
            .and_then(|session| session.preload().get(1).copied())
            .and_then(|path| self.images.plan_prefetch(path));
        if let Some(ahead) = ahead {
            std::thread::spawn(move || ahead.run());
        }
    }

    fn name(&self) -> String {
        self.session
            .as_ref()
            .and_then(Session::current)
            .map_or_else(|| "Aucune photo".to_owned(), file_name)
    }

    fn status(&self) -> String {
        if let Some(error) = &self.error {
            return error.clone();
        }
        match (&self.info, &self.session) {
            (_, None) => "Ouvrez une photo pour parcourir son dossier.".to_owned(),
            (Some(info), _) if !self.decode.is_busy() => {
                format!("{} · {}", info.dimensions(), info.encoding())
            }
            _ => "Décodage…".to_owned(),
        }
    }
}

fn upload(image: &Arc<DecodedImage>, gpu: &Gpu) -> Result<(UploadedImage, [u32; 2]), String> {
    let prepared = prepare(image, gpu.headroom, gpu.limits).map_err(|error| error.to_string())?;
    Ok((
        gpu.uploader.upload(&prepared),
        [prepared.width(), prepared.height()],
    ))
}

/// The decode worker: beside the app once packaged, else from the v2 workspace's build.
fn worker_path() -> PathBuf {
    const NAME: &str = "infinite-viewer-decode-worker";
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    std::env::current_exe()
        .ok()
        .map(|app| app.with_file_name(NAME))
        .into_iter()
        .chain(
            ["release-v2-fat", "release-v2-thin", "release", "debug"]
                .map(|profile| root.join(profile).join(NAME)),
        )
        .find(|worker| worker.is_file())
        .unwrap_or_else(|| PathBuf::from(NAME))
}

/// The photo to open at launch. Rune reads the command line too, so a scripted run names it in the environment.
fn initial_path() -> Option<PathBuf> {
    std::env::var_os("INFINITE_VIEWER_OPEN")
        .or_else(|| {
            std::env::args_os()
                .nth(1)
                .filter(|first| !first.to_string_lossy().starts_with('-'))
        })
        .and_then(|path| direct_path(Path::new(&path)))
}

/// `path` with its folder resolved: a photo named through `..` would have no neighbours, since a path key takes no
/// `..`. The last name is kept, so that a link is still refused as one.
fn direct_path(path: &Path) -> Option<PathBuf> {
    let path = std::path::absolute(path).ok()?;
    let folder = path.parent()?.canonicalize().ok()?;
    Some(folder.join(path.file_name()?))
}

/// Quiet Gallery, the values of `crates/ui-kit/assets/quiet-gallery.json`.
struct Palette {
    background: Color,
    border: Color,
    text: Color,
    muted: Color,
    control: Color,
    hover: Color,
    ring: Color,
}

fn palette(dark: bool) -> Palette {
    let pick = |light, night| Color::srgb(if dark { night } else { light });
    Palette {
        background: pick(0x00f6_f6f3, 0x001c_1c1b),
        border: pick(0x00d8_d7cf, 0x003a_3a36),
        text: pick(0x0024_231f, 0x00f2_f1ed),
        muted: pick(0x005c_5b54, 0x00aa_a9a2),
        control: pick(0x00e8_e8e3, 0x002e_2e2c),
        hover: pick(0x00e0_e0d9, 0x0038_3835),
        ring: pick(0x008f_7d15, 0x00f2_e79f),
    }
}

fn button(
    palette: &Palette,
    (key, label, shown): (&'static str, &'static str, &'static str),
    enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let face = el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(enabled)
        .disabled(!enabled)
        .h(28.0)
        .px(12.0)
        .center()
        .radius(6.0)
        .fill(palette.control)
        .focus_ring(2.0, 2.0, palette.ring)
        .child(text(shown).font(type_::LABEL).color(palette.text));
    if enabled {
        face.hover_fill(palette.hover).on_press(press)
    } else {
        face.opacity(0.45)
    }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = palette(cx.system_dark());
    let line = || el().w_full().h(1.0).fill(p.border);
    let session = s.session.as_ref();
    let toolbar = row()
        .key("toolbar")
        .w_full()
        .h(44.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .child(button(
            &p,
            ("open", "Ouvrir une photo", "Ouvrir…"),
            true,
            |_, tx| open_dialog(tx),
        ))
        .child(button(
            &p,
            ("previous", "Photo précédente", "Précédente"),
            session.is_some_and(Session::can_go_back),
            |s, _| s.go(Move::Previous),
        ))
        .child(button(
            &p,
            ("next", "Photo suivante", "Suivante"),
            session.is_some_and(Session::can_go_on),
            |s, _| s.go(Move::Next),
        ))
        .child(
            text(s.name())
                .key("name")
                .font(type_::TITLE)
                .color(p.text)
                .grow(1.0)
                .truncate(),
        )
        .children(
            session
                .and_then(Session::position)
                .map(|position| text(position).key("position").font(type_::BODY).color(p.muted)),
        );
    let status = row()
        .key("status-line")
        .w_full()
        .h(28.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .child(
            text(s.status())
                .key("status")
                .font(type_::BODY)
                .color(p.muted)
                .grow(1.0)
                .truncate(),
        )
        .children(s.zoom.map(|zoom| {
            text(format!("{zoom} %"))
                .key("zoom")
                .font(type_::BODY)
                .color(p.muted)
        }));
    let photo = el()
        .key("viewport")
        .role("image")
        .label(s.name())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .native_view(&s.slot);
    col()
        .w_full()
        .h_full()
        .fill(p.background)
        .child(toolbar)
        .child(line())
        .child(photo)
        .child(line())
        .child(status)
}

fn open_dialog(tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Ouvrir une photo".into(),
        ..FileDialogOptions::default()
    };
    tx.open_file(options, |s: &mut State, answer, _| match answer {
        Ok(Some(path)) => s.open(path),
        Ok(None) => {}
        Err(error) => s.error = Some(error.to_string()),
    });
}

fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.is_command('o') {
        open_dialog(tx);
        return true;
    }
    match &event.key {
        Key::Left => s.go(Move::Previous),
        Key::Right => s.go(Move::Next),
        Key::Home => s.go(Move::First),
        Key::End => s.go(Move::Last),
        Key::Text(typed) if typed == "0" => return s.command(PhotoViewCommand::Fit),
        Key::Text(typed) if typed == "1" => return s.command(PhotoViewCommand::ActualSize { anchor: None }),
        _ => return false,
    }
    true
}

impl State {
    fn command(&self, command: PhotoViewCommand) -> bool {
        let Some(viewport) = &self.viewport else {
            return false;
        };
        viewport.command(command);
        true
    }
}

fn poll(s: &mut State, _seconds: f64, _tx: &mut Tx) -> bool {
    let mut changed = s.attach();
    if let Some((opened, photos)) = s.listing.take() {
        let moved = s
            .session
            .as_mut()
            .filter(|session| session.opened() == Some(&opened))
            .is_some_and(|session| session.list(photos));
        if moved {
            s.show();
        } else {
            s.decode_ahead();
        }
        changed = true;
    }
    if let Some(decoded) = s.decode.take() {
        s.receive(decoded);
        changed = true;
    }
    let zoom = s.viewport.as_ref().and_then(Viewport::zoom);
    changed |= std::mem::replace(&mut s.zoom, zoom) != zoom;
    changed
}

fn setup(s: &mut State, waker: Waker) {
    s.decode.set_waker(waker.clone());
    s.listing.set_waker(waker.clone());
    s.waker = Some(waker);
}

fn spec() -> AppSpec<State> {
    AppSpec {
        min_size: Some((560.0, 360.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Infinite Viewer", (1200.0, 780.0), State::new, view)
    }
}

/// `--check <photo>`: decodes a photo, draws it in Rune's native container and reads the pixels back. No window is
/// opened, so it says nothing of the compositor.
fn check(path: &Path) -> Result<String, String> {
    let images = ImageService::new(|_| Ok(ClientOptions::new(worker_path())));
    let slot = NativeView::new();
    let (viewport, gpu) = Viewport::attach(&slot, Arc::new(|| {}))?;
    let info = images
        .decode(images.begin(), path)
        .map_err(|error| error.to_string())?;
    let image = images.current_image().ok_or("no decoded image")?;
    let (photo, size) = upload(&image, &gpu)?;
    viewport.show(photo, size);
    let (pixels, surface) = viewport
        .check(objc2_foundation::NSSize::new(640.0, 400.0))
        .ok_or("the surface gave no frame")?;
    let (width, height) = (pixels.width, pixels.height);
    let corner = pixels.rgb(0, 0);
    let differing = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            pixels
                .rgb(x, y)
                .iter()
                .zip(corner)
                .any(|(side, other)| (side - other).abs() > 0.02)
        })
        .count();
    let line = format!(
        "{} ({}, {}), {} {}, hdr {}, {width}x{height}, {differing} pixels of the photo, zoom {:?}",
        info.file_name,
        info.dimensions(),
        info.encoding(),
        surface.format,
        surface.color_space,
        surface.is_hdr,
        viewport.zoom(),
    );
    if differing == 0 {
        Err(format!("nothing is drawn: {line}"))
    } else {
        Ok(line)
    }
}

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == "--check") {
        let answer = arguments.next().ok_or_else(|| "--check needs a photo".to_owned());
        return match answer.and_then(|path| check(Path::new(&path))) {
            Ok(line) => {
                println!("PASS {line}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("FAIL {error}");
                ExitCode::FAILURE
            }
        };
    }
    App::new(spec())
        .settle_ready(Duration::from_secs(20), |s| {
            !s.listing.is_busy() && !s.decode.is_busy()
        })
        .run();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests;
