//! Phase 0 spike 1: a GPUI window whose viewport region is transparent, with a native wgpu 30 HDR
//! layer the spike owns composited by the OS underneath it.
//!
//! Keys (GPUI receives them; the HDR layer never does):
//!   s  toggle sidebar      a  toggle animated flicker probe      p  toggle popup over the viewport
//!   r  GPU readback        d  dump measurements JSON              escape  quit
//!
//! `SPIKE_AUTOTEST=1` runs the scripted scenario and writes JSON to `SPIKE_OUT` (a directory).

mod hdr;
mod report;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, KeyUpEvent, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Pixels, Render, ScrollWheelEvent, SharedString, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div, point, prelude::*, px, rgb, rgba, size,
};
use serde::Serialize;

use hdr::{FrameRecord, HdrViewport, LogicalRect, NativeLayer, ReadbackReport};

const CHROME_BG: u32 = 0x1d1e21;
const CHROME_BORDER: u32 = 0x2c2e33;
const TEXT: u32 = 0xe8e8e8;
const MUTED: u32 = 0x9a9ca3;
/// Pastel yellow: reserved for active state, focus and selection.
const ACTIVE: u32 = 0xf3e6a0;

#[derive(Clone, Debug, Default, Serialize)]
pub struct InputCounters {
    pub mouse_down: u64,
    pub mouse_up: u64,
    pub mouse_move: u64,
    pub scroll: u64,
    pub pinch: u64,
    pub key_down: u64,
    pub key_up: u64,
    /// Pointer events whose position fell inside the HDR viewport rect.
    pub pointer_in_viewport: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TaggedFrame {
    pub phase: &'static str,
    #[serde(flatten)]
    pub record: FrameRecord,
}

pub struct Spike {
    hdr: Option<HdrViewport>,
    hdr_error: Option<String>,
    focus: FocusHandle,
    sidebar_open: bool,
    sidebar_width: f32,
    popup: Option<WindowHandle<Popup>>,
    popup_frames: Rc<RefCell<u64>>,
    input: Rc<RefCell<InputCounters>>,
    frames: Vec<TaggedFrame>,
    phase: &'static str,
    force_render: bool,
    viewport: Option<Bounds<Pixels>>,
    /// Number of GPUI frames that painted the viewport.
    gpui_paints: u64,
    readback: Option<(Option<ReadbackReport>, ReadbackReport)>,
    started: Instant,
    report: report::Report,
}

impl Spike {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Poll the display headroom: it moves with brightness, ambient light and display changes
        // without any layout change, so nothing else would re-render the viewport.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let alive = this.update_in(cx, |this, _window, cx| {
                    if let Some(hdr) = this.hdr.as_mut()
                        && (hdr.refresh_hdr_info() || std::mem::take(&mut hdr.needs_retry))
                    {
                        this.force_render = true;
                        this.report.note(format!(
                            "headroom poll: {:?} at {:.1}s (re-rendered)",
                            hdr.hdr_info().tone_map_headroom,
                            this.started.elapsed().as_secs_f32()
                        ));
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        if std::env::var_os("SPIKE_AUTOTEST").is_some() {
            report::spawn_autotest(window, cx);
        }
        Self {
            hdr: None,
            hdr_error: None,
            focus,
            sidebar_open: true,
            sidebar_width: 220.0,
            popup: None,
            popup_frames: Rc::default(),
            input: Rc::default(),
            frames: Vec::new(),
            phase: "interactive",
            force_render: false,
            viewport: None,
            gpui_paints: 0,
            readback: None,
            started: Instant::now(),
            report: report::Report::default(),
        }
    }

    fn paint_viewport(&mut self, bounds: Bounds<Pixels>, window: &mut Window, _cx: &mut Context<Self>) {
        self.viewport = Some(bounds);
        self.gpui_paints += 1;
        if self.hdr.is_none() && self.hdr_error.is_none() {
            match NativeLayer::create(window).and_then(HdrViewport::new) {
                Ok(hdr) => self.hdr = Some(hdr),
                Err(error) => {
                    eprintln!("HDR viewport unavailable: {error}");
                    self.hdr_error = Some(error);
                }
            }
        }
        let Some(hdr) = self.hdr.as_mut() else { return };
        let rect = LogicalRect {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
        };
        // In the engine-owned phase the HDR layer animates on its own; GPUI must stay idle.
        let gpui_drives_animation = hdr.animate && self.phase != "animate_independent";
        let force = std::mem::take(&mut self.force_render) || gpui_drives_animation;
        let record = hdr.sync(rect, window.scale_factor(), force);
        if self.frames.len() < 200_000 {
            self.frames.push(TaggedFrame { phase: self.phase, record });
        }
        if gpui_drives_animation {
            window.request_animation_frame();
        }

        // Window-level input taps: every pointer event GPUI dispatches this frame.
        let in_viewport = move |position: gpui::Point<Pixels>| bounds.contains(&position);
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.mouse_down += 1;
                input.pointer_in_viewport += u64::from(in_viewport(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.mouse_up += 1;
                input.pointer_in_viewport += u64::from(in_viewport(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.mouse_move += 1;
                input.pointer_in_viewport += u64::from(in_viewport(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.scroll += 1;
                input.pointer_in_viewport += u64::from(in_viewport(event.position));
            }
        });
        let input = self.input.clone();
        window.on_mouse_event(move |event: &PinchEvent, phase, _, _| {
            if phase.bubble() {
                let mut input = input.borrow_mut();
                input.pinch += 1;
                input.pointer_in_viewport += u64::from(in_viewport(event.position));
            }
        });
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        self.sidebar_width = if self.sidebar_open { 220.0 } else { 0.0 };
        cx.notify();
    }

    fn toggle_animate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(hdr) = self.hdr.as_mut() {
            hdr.animate = !hdr.animate;
        }
        // The viewport paint requests further animation frames while animating.
        let _ = window;
        cx.notify();
    }

    fn toggle_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(popup) = self.popup.take() {
            let _closed = popup.update(cx, |_, window, _| window.remove_window());
            cx.notify();
            return;
        }
        let Some(viewport) = self.viewport else { return };
        // `WindowKind::AnchoredPopup` returns "popups are not supported on this platform" on macOS
        // in this GPUI rev, so use a plain `PopUp` window placed in global coordinates over the
        // HDR ramp (so it covers > 1.0 content).
        let origin = window.bounds().origin + viewport.origin + point(px(40.0), px(30.0));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, size(px(300.0), px(190.0))))),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            window_background: WindowBackgroundAppearance::Transparent,
            is_movable: false,
            ..Default::default()
        };
        let frames = self.popup_frames.clone();
        match cx.open_window(options, |_, cx| cx.new(|_| Popup { frames })) {
            Ok(handle) => self.popup = Some(handle),
            Err(error) => self.report.note(format!("popup failed: {error}")),
        }
        cx.notify();
    }

    fn run_readback(&mut self) {
        if let Some(hdr) = self.hdr.as_mut() {
            self.readback = Some(hdr.readback());
        }
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.input.borrow_mut().key_down += 1;
        match event.keystroke.key.as_str() {
            "s" => self.toggle_sidebar(cx),
            "a" => self.toggle_animate(window, cx),
            "p" => self.toggle_popup(window, cx),
            "r" => {
                self.run_readback();
                cx.notify();
            }
            "d" => {
                let path = report::write(self, "manual");
                self.report.note(format!("wrote {path}"));
                cx.notify();
            }
            "escape" => cx.quit(),
            _ => {}
        }
    }

    fn headroom_text(&self) -> String {
        match (&self.hdr, &self.hdr_error) {
            (Some(hdr), _) => {
                let info = hdr.hdr_info();
                format!(
                    "{} · {} · headroom {} (potential {}, reference {})",
                    hdr.report().format,
                    hdr.report().color_space,
                    fmt_opt(info.tone_map_headroom),
                    fmt_opt(info.headroom_potential),
                    fmt_opt(info.headroom_reference),
                )
            }
            (None, Some(error)) => format!("HDR layer failed: {error}"),
            (None, None) => "HDR layer starting…".to_owned(),
        }
    }
}

fn fmt_opt(value: Option<f32>) -> String {
    value.map_or_else(|| "n/a".to_owned(), |v| format!("{v:.2}"))
}

fn button(id: &'static str, label: &'static str, active: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_sm()
        .text_sm()
        .cursor_pointer()
        .text_color(rgb(if active { 0x1d1e21 } else { TEXT }))
        .when(active, |this| this.bg(rgb(ACTIVE)))
        .when(!active, |this| this.hover(|this| this.bg(rgb(CHROME_BORDER))))
        .child(label)
}

fn label(text: impl Into<SharedString>) -> gpui::Div {
    div().px_1().text_xs().text_color(rgb(0xffffff)).bg(rgba(0x0000_0088)).child(text.into())
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let animate = self.hdr.as_ref().is_some_and(|hdr| hdr.animate);
        let input = self.input.borrow().clone();
        let layer_events = report::layer_event_count();
        let last = self.frames.last().map(|f| &f.record);
        let status = format!(
            "GPUI input: down {} up {} move {} scroll {} pinch {} key {} (in viewport {}) · HDR layer received {} · frames {} · last sync {} µs{}",
            input.mouse_down,
            input.mouse_up,
            input.mouse_move,
            input.scroll,
            input.pinch,
            input.key_down,
            input.pointer_in_viewport,
            layer_events,
            self.frames.len(),
            last.map_or(0, |f| f.sync_us),
            self.report.last_note().map(|n| format!(" · {n}")).unwrap_or_default(),
        );
        let readback = self.readback.as_ref().map(|(surface, offscreen)| {
            let source = surface.as_ref().unwrap_or(offscreen);
            format!(
                "readback ({}): ramp max {:.2}, P3 green {:?}, banding unique 8-bit {} vs f16 {}",
                source.source, source.ramp_max_value, source.p3_green_wide, source.banding_unique_8bit, source.banding_unique_f16
            )
        });

        div()
            .id("root")
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key))
            .on_key_up(cx.listener(|this, _: &KeyUpEvent, _, _| this.input.borrow_mut().key_up += 1))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .id("toolbar")
                    .h(px(40.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl(px(80.0))
                    .pr_3()
                    .bg(rgb(CHROME_BG))
                    .border_b_1()
                    .border_color(rgb(CHROME_BORDER))
                    .child(button("sidebar", "Sidebar (s)", self.sidebar_open).on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))))
                    .child(button("animate", "Animate (a)", animate).on_click(cx.listener(|this, _, window, cx| this.toggle_animate(window, cx))))
                    .child(button("popup", "Popup (p)", self.popup.is_some()).on_click(cx.listener(|this, _, window, cx| this.toggle_popup(window, cx))))
                    .child(button("readback", "Readback (r)", false).on_click(cx.listener(|this, _, _, cx| {
                        this.run_readback();
                        cx.notify();
                    })))
                    .child(div().flex_1())
                    // Pure UI white (#FFFFFF): the SDR reference to compare HDR patches against.
                    .child(div().px_2().py_1().rounded_sm().bg(rgb(0xffffff)).text_color(rgb(0x000000)).text_xs().child("UI white"))
                    .child(div().text_xs().text_color(rgb(MUTED)).child(self.headroom_text())),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("sidebar")
                            .w(px(self.sidebar_width))
                            .h_full()
                            .flex_none()
                            .overflow_hidden()
                            .bg(rgb(CHROME_BG))
                            .border_r_1()
                            .border_color(rgb(CHROME_BORDER))
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(["Library", "Recent", "Favourites", "HDR captures", "Exports"].into_iter().enumerate().map(|(i, name)| {
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .text_sm()
                                    .when(i == 3, |this| this.bg(rgb(ACTIVE)).text_color(rgb(0x1d1e21)))
                                    .child(name)
                            })),
                    )
                    .child(
                        // The viewport region: no background, so GPUI leaves alpha 0 here.
                        div()
                            .id("viewport")
                            .flex_1()
                            .h_full()
                            .relative()
                            .child(
                                canvas(|_, _, _| {}, move |bounds, (), window, cx| {
                                    entity.update(cx, |this, cx| this.paint_viewport(bounds, window, cx));
                                })
                                .absolute()
                                .size_full(),
                            )
                            // GPUI text drawn over the HDR layer (SDR UI over HDR content).
                            .child(div().absolute().top(px(6.0)).left(px(6.0)).child(label("luminance ramp 0 → max (black tick = 1.0, red tick = headroom)")))
                            .child(div().absolute().top_1_4().left(px(6.0)).child(label("steps 0.5 1 1.5 2 3 4 6 8 12 16")))
                            .child(div().absolute().top(gpui::relative(0.35)).left(px(6.0)).child(label("Display P3 R G B (left wide | right clipped to sRGB)")))
                            .child(div().absolute().top(gpui::relative(0.53)).left(px(6.0)).child(label("Rec.2020 R G B (left wide | right clipped to sRGB)")))
                            .child(div().absolute().top(gpui::relative(0.71)).left(px(6.0)).child(label("banding 0..0.08 linear: top 8-bit sRGB, bottom f16")))
                            .when_some(readback, |this, text| this.child(div().absolute().bottom(px(30.0)).left(px(6.0)).child(label(text)))),
                    ),
            )
            .child(
                div()
                    .h(px(24.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_3()
                    .bg(rgb(CHROME_BG))
                    .border_t_1()
                    .border_color(rgb(CHROME_BORDER))
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(status),
            )
    }
}

pub struct Popup {
    frames: Rc<RefCell<u64>>,
}

impl Render for Popup {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        *self.frames.borrow_mut() += 1;
        div()
            .size_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .bg(rgb(CHROME_BG))
            .border_1()
            .border_color(rgb(ACTIVE))
            .text_color(rgb(TEXT))
            .text_sm()
            .child("GPUI popup window over the HDR viewport")
            .child(div().h(px(28.0)).rounded_sm().bg(rgb(0xffffff)).text_color(rgb(0x000000)).px_2().child("UI white #FFFFFF"))
            .child(div().h(px(28.0)).rounded_sm().bg(rgba(0xffff_ff80)).text_color(rgb(0x000000)).px_2().child("50% white over HDR"))
            .child(div().text_xs().text_color(rgb(MUTED)).child("press p to close"))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.0), px(780.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("HDR surface spike".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(12.0), px(12.0))),
                }),
                // Required: GPUI's layer must be non-opaque and clear to alpha 0 for the
                // viewport region to show the native layer underneath.
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Spike::new(window, cx)),
        )
        .expect("open window");
        cx.activate(true);
    });
}
