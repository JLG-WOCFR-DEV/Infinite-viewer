//! Calibration shell: a minimal chrome around the viewport layer, used for lot P1.4 and the manual checks M1–M7.
//! Lot P1.6 replaces the chrome with `ui-kit` components; the viewport wiring stays.
//!
//! Keys (GPUI receives them; the layer never does): `s` sidebar, `a` animation, `p` popup, `r` readback,
//! `d` JSON report (autotest builds only), `escape` quit.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use serde::Serialize;
use ui_kit::prelude::*;
use ui_kit::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, KeyUpEvent, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PinchEvent, Pixels, Render, ScrollWheelEvent, SharedString, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, canvas, div, point,
    px, relative, rgb, rgba, size,
};

use crate::viewport_host::ViewportHost;

// Placeholder Quiet Gallery values until lot P1.5 brings the tokens.
const CHROME_BACKGROUND: u32 = 0x001d_1e21;
const CHROME_BORDER: u32 = 0x002c_2e33;
const TEXT: u32 = 0x00e8_e8e8;
const MUTED: u32 = 0x009a_9ca3;
/// Pastel yellow: reserved for active state, focus and selection.
const ACTIVE: u32 = 0x00f3_e6a0;
const SIDEBAR_WIDTH: f32 = 220.0;
/// Interval of the engine-owned present loop while the pattern animates.
const ANIMATION_INTERVAL: Duration = Duration::from_millis(16);
const HEADROOM_POLL: Duration = Duration::from_millis(500);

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

pub struct Shell {
    pub host: ViewportHost,
    focus: FocusHandle,
    pub sidebar_width: f32,
    pub popup: Option<WindowHandle<Popup>>,
    pub popup_frames: Rc<RefCell<u64>>,
    pub input: Rc<RefCell<InputCounters>>,
    notes: Vec<String>,
}

/// Opens the main window with the viewport layer below it.
pub fn open(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1200.0), px(780.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Infinite Viewer".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(12.0), px(12.0))),
        }),
        ..WindowOptions::default()
    };
    match ui_kit::open_viewport_window(options, cx, |window, cx| cx.new(|cx| Shell::new(window, cx))) {
        Ok(_) => cx.activate(true),
        Err(error) => {
            tracing::error!(%error, "cannot open the main window");
            cx.quit();
        }
    }
}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The display headroom moves with brightness, ambient light and display changes, without any layout
        // change: poll it, and retry presents the compositor refused.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(HEADROOM_POLL).await;
                let alive = this.update(cx, |this, cx| {
                    if this.host.poll() {
                        this.host.request_repaint();
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        #[cfg(feature = "autotest")]
        if std::env::var_os("VIEWPORT_SURFACE_AUTOTEST").is_some() {
            crate::autotest::spawn(window, cx);
        }
        Self {
            host: ViewportHost::new(),
            focus,
            sidebar_width: SIDEBAR_WIDTH,
            popup: None,
            popup_frames: Rc::default(),
            input: Rc::default(),
            notes: Vec::new(),
        }
    }

    /// Records a diagnostic line for the status bar and the report.
    pub fn note(&mut self, note: String) {
        tracing::info!(target: "viewport", "{note}");
        self.notes.push(note);
    }

    #[cfg(feature = "autotest")]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    fn paint_viewport(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        self.host.paint(bounds, window);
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
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, _, _| {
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
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<'_, Self>) {
        self.sidebar_width = if self.sidebar_width > 0.0 {
            0.0
        } else {
            SIDEBAR_WIDTH
        };
        cx.notify();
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
        cx.notify();
    }

    /// Opens or closes a GPUI popup window over the viewport. `AnchoredPopup` is not implemented on macOS at the
    /// pinned GPUI revision, so popovers are `PopUp` windows placed in screen coordinates (ADR 0035).
    pub fn toggle_popup(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if let Some(popup) = self.popup.take() {
            let _closed = popup.update(cx, |_, window, _| window.remove_window());
            cx.notify();
            return;
        }
        let Some(viewport) = self.host.bounds() else {
            return;
        };
        let origin = window.bounds().origin + viewport.origin + point(px(40.0), px(30.0));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                origin,
                size(px(300.0), px(190.0)),
            ))),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            window_background: WindowBackgroundAppearance::Transparent,
            is_movable: false,
            ..WindowOptions::default()
        };
        let frames = self.popup_frames.clone();
        match cx.open_window(options, |_, cx| cx.new(|_| Popup { frames })) {
            Ok(handle) => self.popup = Some(handle),
            Err(error) => self.note(format!("popup failed: {error}")),
        }
        cx.notify();
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.input.borrow_mut().key_down += 1;
        match event.keystroke.key.as_str() {
            "s" => self.toggle_sidebar(cx),
            "a" => self.toggle_animation(window, cx),
            "p" => self.toggle_popup(window, cx),
            "r" => {
                self.host.read_back();
                cx.notify();
            }
            #[cfg(feature = "autotest")]
            "d" => {
                let path = crate::autotest::write_report(self, "manual");
                self.note(format!("wrote {path}"));
                cx.notify();
            }
            "escape" => cx.quit(),
            _ => {}
        }
    }

    fn status(&self) -> String {
        let input = *self.input.borrow();
        let last_sync = self.host.frames().last().map_or(0, |frame| frame.record.sync_us);
        format!(
            "GPUI input: down {} up {} move {} scroll {} pinch {} key {} (in viewport {}) · layer received {} · frames {} · last sync {} µs{}",
            input.mouse_down,
            input.mouse_up,
            input.mouse_move,
            input.scroll,
            input.pinch,
            input.key_down,
            input.pointer_in_viewport,
            viewport_surface::layer_events(),
            self.host.frames().len(),
            last_sync,
            self.notes
                .last()
                .map(|note| format!(" · {note}"))
                .unwrap_or_default(),
        )
    }
}

fn button(id: &'static str, label: &'static str, active: bool) -> ui_kit::Stateful<ui_kit::Div> {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_sm()
        .text_sm()
        .cursor_pointer()
        .text_color(rgb(if active { CHROME_BACKGROUND } else { TEXT }))
        .when(active, |this| this.bg(rgb(ACTIVE)))
        .when(!active, |this| this.hover(|this| this.bg(rgb(CHROME_BORDER))))
        .child(label)
}

fn label(text: impl Into<SharedString>) -> ui_kit::Div {
    div()
        .px_1()
        .text_xs()
        .text_color(rgb(0x00ff_ffff))
        .bg(rgba(0x0000_0088))
        .child(text.into())
}

impl Shell {
    fn toolbar(&self, animating: bool, sidebar_open: bool, cx: &Context<'_, Self>) -> impl IntoElement {
        div()
            .id("toolbar")
            .h(px(40.0))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(80.0))
            .pr_3()
            .bg(rgb(CHROME_BACKGROUND))
            .border_b_1()
            .border_color(rgb(CHROME_BORDER))
            .child(
                button("toggle-sidebar", "Sidebar (s)", sidebar_open)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .child(
                button("toggle-animation", "Animate (a)", animating)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_animation(window, cx))),
            )
            .child(
                button("toggle-popup", "Popup (p)", self.popup.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_popup(window, cx))),
            )
            .child(button("read-back", "Readback (r)", false).on_click(cx.listener(|this, _, _, cx| {
                this.host.read_back();
                cx.notify();
            })))
            .child(div().flex_1())
            // Pure UI white: the SDR reference the HDR patches are compared against (check M7).
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(rgb(0x00ff_ffff))
                    .text_color(rgb(0x0000_0000))
                    .text_xs()
                    .child("UI white"),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child(self.host.status()))
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let entity = cx.entity();
        let readback = self.host.readback().and_then(|readback| {
            readback
                .surface
                .as_ref()
                .or(readback.offscreen.as_ref())
                .map(|report| {
                    format!(
                        "readback ({}): ramp max {:.2}, P3 green {:?}, banding 8-bit {} vs f16 {}",
                        report.source,
                        report.ramp_max_value,
                        report.p3_green_wide,
                        report.banding_unique_8bit,
                        report.banding_unique_f16
                    )
                })
        });
        let animating = self.host.animating();
        let sidebar_open = self.sidebar_width > 0.0;
        div()
            .id("shell")
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key))
            .on_key_up(cx.listener(|this, _: &KeyUpEvent, _, _| this.input.borrow_mut().key_up += 1))
            .text_color(rgb(TEXT))
            .child(self.toolbar(animating, sidebar_open, cx))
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
                            .bg(rgb(CHROME_BACKGROUND))
                            .border_r_1()
                            .border_color(rgb(CHROME_BORDER))
                            .p_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(
                                ["Library", "Recent", "Favourites", "HDR captures", "Exports"]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(index, name)| {
                                        div()
                                            .px_2()
                                            .py_1()
                                            .rounded_sm()
                                            .text_sm()
                                            .when(index == 3, |this| {
                                                this.bg(rgb(ACTIVE)).text_color(rgb(CHROME_BACKGROUND))
                                            })
                                            .child(name)
                                    }),
                            ),
                    )
                    .child(
                        // The viewport region paints nothing, so GPUI leaves alpha 0 here and the layer shows.
                        div()
                            .id("viewport")
                            .flex_1()
                            .h_full()
                            .relative()
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, (), window, cx| {
                                        entity.update(cx, |this, _| this.paint_viewport(bounds, window));
                                    },
                                )
                                .absolute()
                                .size_full(),
                            )
                            .child(div().absolute().top(px(6.0)).left(px(6.0)).child(label(
                                "luminance ramp 0 → max (black tick = 1.0, red tick = headroom)",
                            )))
                            .child(
                                div()
                                    .absolute()
                                    .top(relative(0.25))
                                    .left(px(6.0))
                                    .child(label("steps 0.5 1 1.5 2 3 4 6 8 12 16")),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(relative(0.35))
                                    .left(px(6.0))
                                    .child(label("Display P3 R G B (left wide | right clipped to sRGB)")),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(relative(0.53))
                                    .left(px(6.0))
                                    .child(label("Rec.2020 R G B (left wide | right clipped to sRGB)")),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(relative(0.71))
                                    .left(px(6.0))
                                    .child(label("banding 0..0.08 linear: top 8-bit sRGB, bottom f16")),
                            )
                            .when_some(readback, |this, text| {
                                this.child(div().absolute().bottom(px(30.0)).left(px(6.0)).child(label(text)))
                            }),
                    ),
            )
            .child(
                div()
                    .id("status-bar")
                    .h(px(24.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_3()
                    .bg(rgb(CHROME_BACKGROUND))
                    .border_t_1()
                    .border_color(rgb(CHROME_BORDER))
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(self.status()),
            )
    }
}

/// A popup window over the viewport (check M5).
pub struct Popup {
    frames: Rc<RefCell<u64>>,
}

impl Render for Popup {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        *self.frames.borrow_mut() += 1;
        div()
            .id("viewport-popup")
            .size_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_lg()
            .bg(rgb(CHROME_BACKGROUND))
            .border_1()
            .border_color(rgb(ACTIVE))
            .text_color(rgb(TEXT))
            .text_sm()
            .child("GPUI popup window over the viewport")
            .child(
                div()
                    .h(px(28.0))
                    .rounded_sm()
                    .bg(rgb(0x00ff_ffff))
                    .text_color(rgb(0x0000_0000))
                    .px_2()
                    .child("UI white #FFFFFF"),
            )
            .child(
                div()
                    .h(px(28.0))
                    .rounded_sm()
                    .bg(rgba(0xffff_ff80))
                    .text_color(rgb(0x0000_0000))
                    .px_2()
                    .child("50% white over HDR"),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child("press p to close"))
    }
}
