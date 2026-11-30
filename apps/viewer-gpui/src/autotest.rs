//! Scripted check of the viewport layer (lot P1.4).
//!
//! Enabled by the `autotest` feature and `VIEWPORT_SURFACE_AUTOTEST=1`. It writes `autotest.json` (summaries) and
//! `autotest-frames.json` (raw records) to `VIEWPORT_SURFACE_OUT`, or `target/viewport-surface-autotest`.
//!
//! Phases: readback, input routing and hit tests, engine-owned animation (asynchronous presents), a layout-only
//! sidebar sweep, a programmatic window resize sweep, a real live-resize drag, and a popup over the viewport. Every
//! step that resizes the window or posts events runs outside a GPUI update, because it re-enters GPUI.
//!
//! With `VIEWPORT_SURFACE_AUTOTEST_IMAGE=<file>` (lot A4), the file is opened first, so the same phases run with an
//! image on the layer, and a last phase sends the camera scripted commands and times their presents.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;
#[cfg(target_os = "macos")]
use ui_kit::{App, Entity};
use ui_kit::{Context, Window, WindowVisibility};
use viewport_engine::{LayoutMode, PhotoViewCommand};
use viewport_surface::{Driver, FrameRecord, PhaseSummary, summarise};

use crate::shell::Shell;
use crate::viewport_host::logical;

fn command(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The first `key=value` or `key: value` line of `text` whose key is `key`, unquoted.
fn field(text: &str, key: &str, separator: char) -> Option<String> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(separator)?;
        (name.trim() == key).then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// OS, hardware and session of the run. Never a host or user name.
fn machine_identity() -> serde_json::Value {
    let env = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    if cfg!(target_os = "macos") {
        json!({
            "os": "macOS",
            "os_version": command("sw_vers", &["-productVersion"]),
            "os_build": command("sw_vers", &["-buildVersion"]),
            "model": command("sysctl", &["-n", "hw.model"]),
            "cpu": command("sysctl", &["-n", "machdep.cpu.brand_string"]),
            "memory_bytes": command("sysctl", &["-n", "hw.memsize"]),
            "displays": viewport_surface::display_inventory(),
        })
    } else if cfg!(target_os = "windows") {
        json!({
            "os": "Windows",
            "os_version": command("cmd", &["/C", "ver"]),
            "arch": std::env::consts::ARCH,
            "cpu": env("PROCESSOR_IDENTIFIER"),
            "cores": env("NUMBER_OF_PROCESSORS"),
        })
    } else if cfg!(target_os = "linux") {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        json!({
            "os": field(&read("/etc/os-release"), "PRETTY_NAME", '=').unwrap_or_else(|| "Linux".to_owned()),
            "kernel": command("uname", &["-r"]),
            "arch": std::env::consts::ARCH,
            "cpu": field(&read("/proc/cpuinfo"), "model name", ':'),
            "memory": field(&read("/proc/meminfo"), "MemTotal", ':'),
            // GPUI picks Wayland when `WAYLAND_DISPLAY` is set, X11 otherwise.
            "display_server": if env("WAYLAND_DISPLAY").is_some() { "wayland" } else { "x11" },
            "session_type": env("XDG_SESSION_TYPE"),
            "desktop": env("XDG_CURRENT_DESKTOP"),
        })
    } else {
        json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH })
    }
}

/// Whether the window is presented and active. macOS and Windows ask the window server through the driver; GPUI
/// answers elsewhere (Wayland has no client query for occlusion or focus, and X11 has no layer, so no driver).
fn window_state(driver: Option<&Driver>, window: &Window) -> (bool, bool) {
    match driver {
        Some(driver) if cfg!(any(target_os = "macos", windows)) => {
            (driver.occlusion_visible(), driver.is_key())
        }
        _ => (
            window.visibility() == WindowVisibility::Visible,
            window.is_window_active(),
        ),
    }
}

/// Starts `phase`: its frames are tagged with it, and the window's visibility at that moment is recorded. The
/// macOS surface refuses drawables while the window is occluded (wgpu 30), so a covered window explains a phase
/// without presents.
fn enter(shell: &mut Shell, driver: &Driver, phase: &'static str) {
    shell.host.phase = phase;
    shell
        .visibility_by_phase
        .push((phase, driver.occlusion_visible(), window_details(driver)));
}

/// What the driver reports about the window: `AppKit`'s view on macOS, occlusion alone elsewhere.
fn window_details(driver: &Driver) -> serde_json::Value {
    #[cfg(target_os = "macos")]
    let details = driver.window_details();
    #[cfg(not(target_os = "macos"))]
    let details = json!({ "visible": driver.occlusion_visible() });
    details
}

/// Writes the report into `VIEWPORT_SURFACE_OUT` (default `target/viewport-surface-autotest`) and returns its file
/// name.
pub fn write_report(shell: &Shell, label: &str) -> String {
    let out = std::env::var_os("VIEWPORT_SURFACE_OUT").map_or_else(
        || PathBuf::from("target/viewport-surface-autotest"),
        PathBuf::from,
    );
    write_report_to(shell, label, &out)
}

/// Writes `<label>.json` and `<label>-frames.json` into `out` and returns the report's file name: only the name,
/// because the callers log it and a log line never carries a local path.
pub fn write_report_to(shell: &Shell, label: &str, out: &Path) -> String {
    if let Err(error) = std::fs::create_dir_all(out) {
        tracing::warn!(%error, "cannot create the report directory");
    }
    let mut phases: BTreeMap<&str, Vec<FrameRecord>> = BTreeMap::new();
    for frame in shell.host.frames() {
        phases.entry(frame.phase).or_default().push(frame.record);
    }
    let summaries: BTreeMap<&str, PhaseSummary> = phases
        .iter()
        .map(|(phase, frames)| (*phase, summarise(frames)))
        .collect();
    let git_sha = std::env::var("VIEWPORT_SURFACE_GIT_SHA")
        .ok()
        .or_else(|| command("git", &["rev-parse", "HEAD"]));
    let value = json!({
        "schema": "infinite-viewer/v2/viewport-surface-autotest/v1",
        "label": label,
        "git_sha": git_sha,
        "git_dirty": command("git", &["status", "--porcelain"]).map(|status| !status.is_empty()),
        "gpui": "gpui-pre 0.3.12 = zed-industries/zed@d2a4fb6ded7c470be25d1541281da3882495b65b",
        "wgpu": "30.0.1",
        "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "machine": machine_identity(),
        "surface": shell.host.surface().map(viewport_surface::ViewportSurface::report),
        "headroom": shell.host.surface().map(viewport_surface::ViewportSurface::headroom),
        "native": shell.host.surface().map(|surface| surface.native().describe()),
        "error": shell.host.error().map(ToString::to_string),
        "input": {
            "gpui": *shell.input.borrow(),
            "layer_events_received": viewport_surface::layer_events(),
        },
        "hit_test": shell.hit_test,
        "window": shell.window_visible_and_key.map(|(visible, key)| json!({ "visible": visible, "key": key })),
        "visibility_by_phase": shell
            .visibility_by_phase
            .iter()
            .map(|(phase, visible, details)| json!({ "phase": phase, "visible": visible, "window": details }))
            .collect::<Vec<_>>(),
        "window_changes": shell
            .window_changes
            .iter()
            .map(|(ms, phase, details)| json!({ "ms": ms, "phase": phase, "window": details }))
            .collect::<Vec<_>>(),
        "popup_frames_rendered": *shell.popup_frames.borrow(),
        "readback": shell.host.readback(),
        "image": image_report(shell),
        "phases": summaries,
        "notes": shell.notes(),
    });
    let path = out.join(format!("{label}.json"));
    let frames_path = out.join(format!("{label}-frames.json"));
    let written = serde_json::to_string_pretty(&value)
        .map_err(|error| error.to_string())
        .and_then(|text| std::fs::write(&path, text).map_err(|error| error.to_string()))
        .and_then(|()| {
            serde_json::to_string(shell.host.frames())
                .map_err(|error| error.to_string())
                .and_then(|text| std::fs::write(&frames_path, text).map_err(|error| error.to_string()))
        });
    if let Err(error) = written {
        tracing::warn!(%error, "cannot write the autotest report");
    }
    format!("{label}.json")
}

/// The image of the scenario, when `VIEWPORT_SURFACE_AUTOTEST_IMAGE` names one (lot A4): whether the layer shows
/// it, and the time from each scripted view command to the end of the present it caused. That time is measured
/// inside the app, from the command to the present call's return: it is not the delay to the photons.
fn image_report(shell: &Shell) -> serde_json::Value {
    json!({
        "requested": std::env::var_os(IMAGE_ENV).is_some(),
        "shown": shell.host.shows_image(),
        "layouts":shell.layout_checks,
        "calibration_drawn": shell.host.shows_calibration(),
        "zoom_percent": shell.host.zoom_percent(),
        "command_to_present_ms": viewport_surface::distribution(shell.host.command_timings().to_vec(), "ms"),
    })
}

/// An image to open before the scenario, so that every phase runs with it on the layer.
const IMAGE_ENV: &str = "VIEWPORT_SURFACE_AUTOTEST_IMAGE";
/// Scripted view commands of the `view` phase.
const VIEW_COMMANDS: u16 = 120;

/// Runs the scenario, then writes the report and quits (unless `VIEWPORT_SURFACE_KEEP_OPEN` is set).
#[allow(
    clippy::too_many_lines,
    reason = "the scenario reads as one script, phase after phase"
)]
pub fn spawn(window: &Window, cx: &Context<'_, Shell>) {
    cx.spawn_in(window, async move |this, cx| {
        let executor = cx.background_executor().clone();
        let sleep = |ms: u64| executor.timer(Duration::from_millis(ms));
        sleep(1500).await;
        let driver: Option<Driver> = this
            .update(cx, |shell, _| shell.host.surface().and_then(|surface| surface.native().driver().ok()))
            .ok()
            .flatten();
        let Some(driver) = driver else {
            // No layer (an X11 session, a refused layer): the report records the error and the window state.
            let _done = this.update_in(cx, |shell, window, cx| {
                let (visible, key) = window_state(None, window);
                shell.window_visible_and_key = Some((visible, key));
                shell.note(format!("no native layer; window visible: {visible}, active: {key}"));
                write_report(shell, "autotest");
                cx.quit();
            });
            return;
        };

        driver.float_above_others();
        driver.refuse_minimise();
        // Polls the window's state every 100 ms until the scenario ends, and records each change with its time and
        // phase: a red run then says when and how the window left the screen.
        let (shell_handle, watcher) = (this.clone(), driver.clone());
        let started = Instant::now();
        cx.spawn(async move |cx| {
            let mut last = serde_json::Value::Null;
            loop {
                let details = window_details(&watcher);
                let alive = shell_handle.update(cx, |shell, _| {
                    if details != last {
                        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                        shell.window_changes.push((ms, shell.host.phase, details.clone()));
                    }
                    shell.host.phase != "done"
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
                last = details;
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
        sleep(300).await;
        let _ = this.update_in(cx, |shell, window, cx| {
            let (visible, key) = window_state(Some(&driver), window);
            shell.window_visible_and_key = Some((visible, key));
            shell.note(format!("window occlusion visible: {visible}, key: {key}"));
            shell.host.request_repaint();
            cx.notify();
        });
        sleep(200).await;

        // 0. With an image named, open it and wait for the layer to show it: the phases below then run on it.
        if let Some(path) = std::env::var_os(IMAGE_ENV).map(PathBuf::from) {
            let _ = this.update(cx, |shell, cx| {
                enter(shell, &driver, "image");
                shell.open_path(path, cx);
            });
            let mut shown = false;
            for _ in 0..100 {
                sleep(100).await;
                shown = this
                    .update(cx, |shell, _| shell.host.shows_image())
                    .unwrap_or(false);
                if shown {
                    break;
                }
            }
            let _ = this.update(cx, |shell, cx| {
                shell.note(format!("image shown in the layer: {shown}"));
                shell.host.request_repaint();
                cx.notify();
            });
            sleep(300).await;
        }

        // 1. Static frame and readback.
        let _ = this.update(cx, |shell, cx| {
            enter(shell, &driver, "readback");
            shell.host.read_back();
            cx.notify();
        });
        sleep(300).await;

        // 2. Input routing: synthetic events at the centre of the viewport, then in the sidebar.
        let centre = this
            .update(cx, |shell, _| {
                enter(shell, &driver, "input");
                shell.host.bounds().map(|bounds| logical(bounds).center())
            })
            .ok()
            .flatten()
            .unwrap_or((600.0, 400.0));
        let mut sent = driver.send_synthetic_input(centre);
        let _ = this.update(cx, |shell, _| {
            if let Some(bounds) = shell.host.bounds() {
                let grid = driver.hit_test_grid(logical(bounds));
                shell.hit_test = Some(grid);
                shell.note(format!(
                    "hit test over a 20x20 viewport grid: GPUI {}, layer {}, other {}",
                    grid.gpui, grid.layer, grid.other
                ));
            }
        });
        sent += driver.send_synthetic_input((60.0, 200.0));
        sleep(300).await;
        let _ = this.update(cx, |shell, _| {
            let input = *shell.input.borrow();
            shell.note(format!(
                "synthetic input: sent {sent}, GPUI saw down {} up {} move {} scroll {} key {}/{}, in viewport {}, layer got {}",
                input.mouse_down,
                input.mouse_up,
                input.mouse_move,
                input.scroll,
                input.key_down,
                input.key_up,
                input.pointer_in_viewport,
                viewport_surface::layer_events()
            ));
        });

        // 3. Engine-owned animation: asynchronous presents for 3 s, while GPUI stays idle.
        let paints_before = this
            .update_in(cx, |shell, window, cx| {
                enter(shell, &driver, "animate_async");
                shell.toggle_animation(window, cx);
                shell.host.paints
            })
            .unwrap_or(0);
        sleep(3000).await;
        let _ = this.update_in(cx, |shell, window, cx| {
            shell.toggle_animation(window, cx);
            let paints = shell.host.paints.saturating_sub(paints_before);
            shell.note(format!("asynchronous animation: {paints} GPUI viewport paint(s) meanwhile"));
        });
        sleep(200).await;

        // 4. Layout-only geometry change: sidebar width sweep, one step per frame.
        let _ = this.update(cx, |shell, _| enter(shell, &driver, "sidebar_sweep"));
        for step in 0..120u8 {
            let _ = this.update(cx, |shell, cx| {
                shell.sidebar_width = 220.0 * 0.5f32.mul_add((f32::from(step) * 0.1).cos(), 0.5);
                cx.notify();
            });
            sleep(16).await;
        }
        let _ = this.update(cx, |shell, cx| {
            shell.sidebar_width = 220.0;
            cx.notify();
        });
        sleep(200).await;

        // 5. Programmatic window resize sweep, one step per frame.
        let _ = this.update(cx, |shell, _| enter(shell, &driver, "resize_sweep"));
        let (width, height) = driver.window_content_size();
        let sweep_started = Instant::now();
        for step in 0..240u8 {
            let t = f64::from(step) * 0.05;
            driver.set_window_content_size(
                260.0f64.mul_add(-0.5f64.mul_add(-t.cos(), 0.5), width),
                160.0f64.mul_add(-0.5f64.mul_add(-(t * 1.3).cos(), 0.5), height),
            );
            sleep(16).await;
        }
        driver.set_window_content_size(width, height);
        let sweep_ms = sweep_started.elapsed().as_secs_f64() * 1000.0;
        sleep(300).await;

        // 5b. Real live resize: a paced corner drag through the window server.
        let _ = this.update(cx, |shell, _| enter(shell, &driver, "live_resize_drag"));
        driver.live_resize_drag((-2.0, 2.0), (-240.0, -150.0), 180, Duration::from_millis(16));
        sleep(400).await;
        let (after_width, after_height) = driver.window_content_size();
        let _ = this.update(cx, |shell, _| {
            shell.note(format!("resize sweep took {sweep_ms:.0} ms"));
            shell.note(format!(
                "live-resize drag: content {width}x{height} -> {after_width}x{after_height}; event posting allowed: {}",
                Driver::can_post_events()
            ));
        });

        // 6. GPUI popup window over the viewport.
        let _ = this.update_in(cx, |shell, window, cx| {
            enter(shell, &driver, "popup");
            shell.toggle_popup(window, cx);
        });
        sleep(1200).await;
        let _ = this.update(cx, |shell, cx| {
            let frames = *shell.popup_frames.borrow();
            let bounds = shell
                .popup
                .and_then(|popup| popup.update(cx, |_, window, _| window.bounds()).ok());
            shell.note(format!("popup rendered {frames} frame(s), bounds {bounds:?}"));
        });
        let _ = this.update_in(cx, |shell, window, cx| shell.toggle_popup(window, cx));
        sleep(300).await;

        // 7. The camera: scripted view commands, each presented at once by the host.
        if this
            .update(cx, |shell, _| shell.host.shows_image())
            .unwrap_or(false)
        {
            let _ = this.update(cx, |shell, cx| {
                enter(shell, &driver, "view");
                shell.view_command(PhotoViewCommand::ActualSize { anchor: None }, cx);
            });
            sleep(100).await;
            for step in 0..VIEW_COMMANDS {
                // Zoom in and out about a point, then pan back and forth: every command changes the view.
                let forward = (step / 10) % 2 == 0;
                let command = if step % 2 == 0 {
                    PhotoViewCommand::ZoomBy {
                        anchor: Some([120.0, 90.0]),
                        delta_log2: if forward { 0.05 } else { -0.05 },
                    }
                } else {
                    PhotoViewCommand::PanBy {
                        delta: if forward { [3.0, 2.0] } else { [-3.0, -2.0] },
                    }
                };
                let _ = this.update(cx, |shell, cx| shell.view_command(command, cx));
                sleep(16).await;
            }
            let _ = this.update(cx, |shell, cx| shell.view_command(PhotoViewCommand::Fit, cx));
            sleep(200).await;
            for (mode, phase, expected) in [
                (LayoutMode::Grid, "grid", 2),
                (LayoutMode::Canvas, "canvas", 2),
                (LayoutMode::Compare, "compare", 2),
                (LayoutMode::Focus, "focus", 1),
            ] {
                let _ = this.update_in(cx, |shell, window, cx| {
                    enter(shell, &driver, phase);
                    shell.switch_layout(mode, window, cx);
                });
                let mut count = 0;
                for _ in 0..80 {
                    sleep(100).await;
                    let settled = this.update(cx, |shell, _| {
                        shell.host.rendered_photo_count() == expected && !shell.host.view_in_motion()
                    });
                    if matches!(settled, Ok(true)) {
                        count = expected;
                        break;
                    }
                }
                let _ = this.update(cx, |shell, _| shell.layout_checks.push((phase, count)));
            }
        }

        let _ = this.update(cx, |shell, cx| {
            enter(shell, &driver, "done");
            let file = write_report(shell, "autotest");
            tracing::info!(%file, "autotest report written");
            if std::env::var_os("VIEWPORT_SURFACE_KEEP_OPEN").is_none() {
                cx.quit();
            }
        });
    })
    .detach();
}

/// Writes the window's `NSAccessibility` tree to `path` as JSON, then quits (`--dump-ax`, macOS).
///
/// The tree is what `VoiceOver` reads; `scripts/v2-ax-snapshot.py` compares it with the versioned snapshot.
#[cfg(target_os = "macos")]
pub fn spawn_accessibility_dump(cx: &App, shell: Entity<Shell>, path: PathBuf) {
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        executor.timer(Duration::from_millis(1500)).await;
        let driver = shell.read_with(cx, |shell, _| {
            shell
                .host
                .surface()
                .and_then(|surface| surface.native().driver().ok())
        });
        if let Some(driver) = driver {
            driver.float_above_others();
            // The first query activates AccessKit, which builds the tree on GPUI's next frame.
            let _activation = driver.accessibility_tree(1, 1);
            executor.timer(Duration::from_millis(800)).await;
            let tree = driver.accessibility_tree(40, 60);
            let written = serde_json::to_string_pretty(&tree)
                .map_err(|error| error.to_string())
                .and_then(|text| std::fs::write(&path, text + "\n").map_err(|error| error.to_string()));
            match written {
                Ok(()) => tracing::info!(file = ?path.file_name(), "accessibility tree written"),
                Err(error) => tracing::warn!(%error, "cannot write the accessibility tree"),
            }
        } else {
            tracing::warn!("no native viewport layer: no accessibility tree");
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Tab presses of the focus walk; more than the window has stops, so the walk wraps around.
#[cfg(target_os = "macos")]
const FOCUS_WALK_TABS: u8 = 14;

/// Walks the keyboard focus and records what `VoiceOver` announces (`--dump-ax-focus`, macOS).
///
/// Steps: the start, ⌘F (Filter sources), each Tab, then two Shift-Tabs. Writes them to `path` as JSON, then quits.
#[cfg(target_os = "macos")]
pub fn spawn_focus_walk(cx: &App, window: ui_kit::AnyWindowHandle, shell: Entity<Shell>, path: PathBuf) {
    use ui_kit::AppContext as _;
    const TAB: u16 = 48;
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        let sleep = |ms: u64| executor.timer(Duration::from_millis(ms));
        sleep(1500).await;
        let driver = shell.read_with(cx, |shell, _| {
            shell
                .host
                .surface()
                .and_then(|surface| surface.native().driver().ok())
        });
        let Some(driver) = driver else {
            tracing::warn!("no native viewport layer: no focus walk");
            cx.update(|cx| cx.quit());
            return;
        };
        driver.float_above_others();
        // The first query activates AccessKit, which builds the tree on GPUI's next frame.
        let _activation = driver.accessibility_tree(1, 1);
        sleep(800).await;
        let mut steps = vec![json!({ "step": "start", "focus": driver.accessibility_focus() })];
        let _ = cx.update_window(window, |_, window, cx| {
            window.dispatch_action(Box::new(crate::keymap::FocusSearch), cx);
        });
        sleep(400).await;
        steps.push(json!({ "step": "find", "focus": driver.accessibility_focus() }));
        for (count, shift) in (1..=FOCUS_WALK_TABS)
            .map(|count| (count, false))
            .chain([(1, true), (2, true)])
        {
            // Keys go to the key window. When another app took the foreground, bring the window back first and
            // say so in the step: the walk checks what is announced, not who holds the foreground.
            let reactivated = !driver.is_key();
            if reactivated {
                driver.float_above_others();
                sleep(300).await;
            }
            driver.press_key(TAB, "\t", shift);
            sleep(300).await;
            let step = if shift {
                format!("shift-tab {count}")
            } else {
                format!("tab {count}")
            };
            steps.push(json!({
                "step": step,
                "reactivated": reactivated,
                "focus": driver.accessibility_focus(),
            }));
        }
        let written = serde_json::to_string_pretty(&json!({ "steps": steps }))
            .map_err(|error| error.to_string())
            .and_then(|text| std::fs::write(&path, text + "\n").map_err(|error| error.to_string()));
        match written {
            Ok(()) => tracing::info!(file = ?path.file_name(), "focus walk written"),
            Err(error) => tracing::warn!(%error, "cannot write the focus walk"),
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}
