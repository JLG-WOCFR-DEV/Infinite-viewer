//! Measurement aggregation, JSON output and the scripted autotest scenario.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use serde::Serialize;
use serde_json::json;

use crate::{Spike, TaggedFrame};

#[derive(Default)]
pub struct Report {
    notes: Vec<String>,
}

impl Report {
    pub fn note(&mut self, note: String) {
        eprintln!("[spike] {note}");
        self.notes.push(note);
    }

    pub fn last_note(&self) -> Option<&str> {
        self.notes.last().map(String::as_str)
    }
}

pub fn layer_event_count() -> u64 {
    crate::hdr::layer_events()
}

#[derive(Debug, Default, Serialize)]
pub struct Distribution {
    pub samples: usize,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub unit: &'static str,
}

fn distribution(mut values: Vec<f64>, unit: &'static str) -> Distribution {
    if values.is_empty() {
        return Distribution { unit, ..Default::default() };
    }
    values.sort_by(f64::total_cmp);
    let pick = |q: f64| values[((values.len() as f64 - 1.0) * q).round() as usize];
    Distribution {
        samples: values.len(),
        p50: pick(0.50),
        p95: pick(0.95),
        p99: pick(0.99),
        max: *values.last().unwrap_or(&0.0),
        unit,
    }
}

#[derive(Debug, Serialize)]
pub struct PhaseSummary {
    pub frames: usize,
    pub presented: usize,
    pub duration_ms: f64,
    pub sync_cost: Distribution,
    pub present_interval: Distribution,
    /// Frames where the swap chain size differed from GPUI's laid-out viewport (device px).
    pub size_mismatch_frames: usize,
    pub size_mismatch_max_px: u32,
    /// Frames in which the viewport rect changed (resize / layout).
    pub geometry_change_frames: usize,
    /// ... of which GPUI also presented inside the CA transaction: those commits are atomic.
    pub geometry_change_with_host_transaction: usize,
    /// ... and of which GPUI presented asynchronously: chrome and viewport may differ for one
    /// compositor frame.
    pub geometry_change_without_host_transaction: usize,
    pub live_resize_frames: usize,
}

fn summarise(frames: &[&TaggedFrame]) -> PhaseSummary {
    let sync = frames.iter().map(|f| f.record.sync_us as f64).collect();
    let presented: Vec<_> = frames.iter().filter(|f| f.record.presented).collect();
    let intervals = presented
        .windows(2)
        .map(|w| (w[1].record.t_us - w[0].record.t_us) as f64 / 1000.0)
        .collect();
    let mut mismatch_frames = 0;
    let mut mismatch_max = 0;
    let mut geometry = 0;
    let mut with_txn = 0;
    let mut without_txn = 0;
    for (i, frame) in frames.iter().enumerate() {
        let r = &frame.record;
        let dx = r.expected_px[0].abs_diff(r.drawable_px[0]).max(r.expected_px[1].abs_diff(r.drawable_px[1]));
        if dx > 0 {
            mismatch_frames += 1;
            mismatch_max = mismatch_max.max(dx);
        }
        let changed = i > 0 && frames[i - 1].record.logical != r.logical;
        if changed {
            geometry += 1;
            match r.native.host_presents_with_transaction {
                Some(true) => with_txn += 1,
                _ => without_txn += 1,
            }
        }
    }
    PhaseSummary {
        frames: frames.len(),
        presented: presented.len(),
        duration_ms: match (frames.first(), frames.last()) {
            (Some(a), Some(b)) => (b.record.t_us - a.record.t_us) as f64 / 1000.0,
            _ => 0.0,
        },
        sync_cost: distribution(sync, "us"),
        present_interval: distribution(intervals, "ms"),
        size_mismatch_frames: mismatch_frames,
        size_mismatch_max_px: mismatch_max,
        geometry_change_frames: geometry,
        geometry_change_with_host_transaction: with_txn,
        geometry_change_without_host_transaction: without_txn,
        live_resize_frames: frames.iter().filter(|f| f.record.native.in_live_resize).count(),
    }
}

fn command(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program).args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn machine_identity() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    {
        json!({
            "os": "macOS",
            "os_version": command("sw_vers", &["-productVersion"]),
            "os_build": command("sw_vers", &["-buildVersion"]),
            "model": command("sysctl", &["-n", "hw.model"]),
            "cpu": command("sysctl", &["-n", "machdep.cpu.brand_string"]),
            "memory_bytes": command("sysctl", &["-n", "hw.memsize"]),
            "displays": crate::hdr::display_inventory(),
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH })
    }
}

/// Writes the full measurement JSON and returns its path.
pub fn write(spike: &Spike, label: &str) -> String {
    let out = std::env::var_os("SPIKE_OUT").map_or_else(|| PathBuf::from("target/spike-out"), PathBuf::from);
    let _created = std::fs::create_dir_all(&out);
    let mut phases: BTreeMap<&str, Vec<&TaggedFrame>> = BTreeMap::new();
    for frame in &spike.frames {
        phases.entry(frame.phase).or_default().push(frame);
    }
    let summaries: BTreeMap<&str, PhaseSummary> =
        phases.iter().map(|(phase, frames)| (*phase, summarise(frames))).collect();
    let git_sha = std::env::var("SPIKE_GIT_SHA").ok().or_else(|| command("git", &["rev-parse", "HEAD"]));
    let value = json!({
        "schema": "infinite-viewer/phase0/hdr-surface/v1",
        "label": label,
        "git_sha": git_sha,
        "git_dirty": command("git", &["status", "--porcelain", "--", "."]).map(|s| !s.is_empty()),
        "gpui": "gpui-pre 0.3.9 = zed-industries/zed@93d745668805029476e6d7fbb19652116fed51de",
        "wgpu": "30.0.1",
        "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        "machine": machine_identity(),
        "duration_ms": spike.started.elapsed().as_secs_f64() * 1000.0,
        "surface": spike.hdr.as_ref().map(|hdr| hdr.report()),
        "hdr_info": spike.hdr.as_ref().map(|hdr| hdr.hdr_info()),
        "native": spike.hdr.as_ref().map(|hdr| hdr.native().describe()),
        "hdr_error": spike.hdr_error,
        "input": {
            "gpui": &*spike.input.borrow(),
            "hdr_layer_events_received": layer_event_count(),
        },
        "popup_frames_rendered": *spike.popup_frames.borrow(),
        "readback": spike.readback.as_ref().map(|(surface, offscreen)| json!({ "surface": surface, "offscreen": offscreen })),
        "phases": summaries,
        "notes": spike.report.notes,
    });
    let path = out.join(format!("{label}.json"));
    let _written = std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap_or_default());
    // Raw per-frame records next to the summary, for re-analysis.
    let frames_path = out.join(format!("{label}-frames.json"));
    let _written = std::fs::write(&frames_path, serde_json::to_string(&spike.frames).unwrap_or_default());
    path.display().to_string()
}

/// The scripted scenario. Every step that resizes the window or dispatches events runs outside a
/// GPUI `update` (it re-enters GPUI through AppKit).
pub fn spawn_autotest(window: &mut Window, cx: &mut Context<Spike>) {
    cx.spawn_in(window, async move |this, cx| {
        let executor = cx.background_executor().clone();
        let sleep = |ms: u64| executor.timer(Duration::from_millis(ms));
        sleep(1500).await;
        let Ok(Some(driver)) = this.update(cx, |this, _| this.hdr.as_ref().map(|hdr| hdr.native().driver())) else {
            let _written = this.update(cx, |this, cx| {
                write(this, "autotest");
                cx.quit();
            });
            return;
        };

        driver.float_above_others();
        sleep(300).await;
        let _ = this.update(cx, |this, cx| {
            this.report.note(format!("window occlusion visible: {}, key: {}", driver.occlusion_visible(), driver.is_key()));
            this.force_render = true;
            cx.notify();
        });
        sleep(200).await;

        // 1. Static frame + readback.

        eprintln!("[spike] step 1");
        let _ = this.update(cx, |this, cx| {
            this.phase = "readback";
            this.run_readback();
            cx.notify();
        });
        sleep(300).await;

        // 2. Input routing: synthetic AppKit events at the centre of the HDR viewport.

        eprintln!("[spike] step 2");
        let centre = this
            .update(cx, |this, _| {
                this.phase = "input";
                this.viewport.map(|b| {
                    let c = b.center();
                    (c.x.as_f32(), c.y.as_f32())
                })
            })
            .ok()
            .flatten()
            .unwrap_or((600.0, 400.0));
        eprintln!("[spike] sending input at {centre:?}");
        let sent = driver.send_synthetic_input(centre);
        let _ = this.update(cx, |this, _| {
            if let (Some(hdr), Some(b)) = (this.hdr.as_ref(), this.viewport) {
                let rect = crate::hdr::LogicalRect {
                    x: b.origin.x.as_f32(),
                    y: b.origin.y.as_f32(),
                    width: b.size.width.as_f32(),
                    height: b.size.height.as_f32(),
                };
                let (gpui, ours, other) = driver.hit_test_grid(rect, hdr.native());
                this.report.note(format!(
                    "AppKit hitTest over 20x20 viewport grid: GPUI view {gpui}, HDR view {ours}, other {other}"
                ));
            }
        });
        // A sidebar point too: GPUI must see it, and it is outside the viewport rect.
        let sent = sent + driver.send_synthetic_input((60.0, 200.0));
        eprintln!("[spike] sent {sent}");
        sleep(300).await;
        let _ = this.update(cx, |this, _| {
            let gpui = this.input.borrow().clone();
            this.report.note(format!(
                "synthetic input: sent {sent}, GPUI saw down {} up {} move {} scroll {} key {}/{}, in viewport {}, HDR layer got {}",
                gpui.mouse_down, gpui.mouse_up, gpui.mouse_move, gpui.scroll, gpui.key_down, gpui.key_up,
                gpui.pointer_in_viewport, layer_event_count()
            ));
        });

        // 3. Flicker probe: continuous animation for 3 s.

        eprintln!("[spike] step 3");
        let _ = this.update_in(cx, |this, window, cx| {
            this.phase = "animate";
            this.toggle_animate(window, cx);
        });
        sleep(3000).await;
        let _ = this.update_in(cx, |this, window, cx| this.toggle_animate(window, cx));

        // 3b. Engine-owned animation: the HDR layer renders on its own cadence, asynchronous
        // presents, and GPUI does not render at all.
        let paints_before = this.update(cx, |this, _| {
            this.phase = "animate_independent";
            if let Some(hdr) = this.hdr.as_mut() {
                hdr.animate = true;
                hdr.native().set_transactional(false);
            }
            this.gpui_paints
        });
        for _ in 0..180 {
            let _ = this.update(cx, |this, _| {
                if let Some(hdr) = this.hdr.as_mut() {
                    let record = hdr.render_independent();
                    this.frames.push(crate::TaggedFrame { phase: this.phase, record });
                }
            });
            sleep(16).await;
        }
        let _ = this.update(cx, |this, cx| {
            if let Some(hdr) = this.hdr.as_mut() {
                hdr.animate = false;
                hdr.native().set_transactional(true);
            }
            let gpui = this.gpui_paints - paints_before.unwrap_or(0);
            this.report.note(format!("independent animation: 180 HDR frames, {gpui} GPUI viewport paints meanwhile"));
            this.force_render = true;
            cx.notify();
        });
        sleep(200).await;

        // 4. Layout-only geometry change: sidebar width sweep, one step per ~frame.

        eprintln!("[spike] step 4");
        let _ = this.update(cx, |this, _| this.phase = "sidebar_sweep");
        for step in 0..120u32 {
            let _ = this.update(cx, |this, cx| {
                this.sidebar_width = 220.0 * (0.5 + 0.5 * (step as f32 * 0.1).cos());
                cx.notify();
            });
            sleep(16).await;
        }
        let _ = this.update(cx, |this, cx| {
            this.sidebar_width = 220.0;
            cx.notify();
        });
        sleep(200).await;

        // 5. Programmatic window resize sweep (setFrame:display:YES), one step per ~frame.

        eprintln!("[spike] step 5");
        let _ = this.update(cx, |this, _| this.phase = "resize_sweep");
        let (w0, h0) = driver.window_content_size();
        let sweep_started = Instant::now();
        for step in 0..240u32 {
            let t = step as f64 * 0.05;
            driver.set_window_content_size(w0 - 260.0 * (0.5 - 0.5 * t.cos()), h0 - 160.0 * (0.5 - 0.5 * (t * 1.3).cos()));
            sleep(16).await;
        }
        driver.set_window_content_size(w0, h0);
        let sweep_ms = sweep_started.elapsed().as_secs_f64() * 1000.0;
        sleep(300).await;

        // 5b. Real AppKit live resize: paced corner drag through the window server.
        let _ = this.update(cx, |this, _| this.phase = "live_resize_drag");
        // Resize corner: the hit region straddles the frame edge; try inside it first.
        driver.live_resize_drag((-2.0, 2.0), -240.0, -150.0, 180, Duration::from_millis(16));
        sleep(400).await;
        let (w1, h1) = driver.window_content_size();
        let _ = this.update(cx, |this, _| {
            this.report.note(format!("window key at end of input/animation phases: {}", driver.is_key()));
            this.report.note(format!(
                "live-resize drag done; content {w0}x{h0} -> {w1}x{h1}; CGPreflightPostEventAccess = {}",
                crate::hdr::Driver::can_post_events()
            ));
        });

        // 6. GPUI popup window over the viewport.

        eprintln!("[spike] step 6");
        let _ = this.update_in(cx, |this, window, cx| {
            this.phase = "popup";
            this.report.note(format!("resize sweep took {sweep_ms:.0} ms"));
            this.toggle_popup(window, cx);
        });
        sleep(1200).await;
        let _ = this.update(cx, |this, cx| {
            let frames = *this.popup_frames.borrow();
            let bounds = this.popup.and_then(|popup| popup.update(cx, |_, window, _| window.bounds()).ok());
            this.report.note(format!("popup rendered {frames} frame(s), bounds {bounds:?}"));
        });
        let _ = this.update_in(cx, |this, window, cx| this.toggle_popup(window, cx));
        sleep(300).await;

        let _ = this.update(cx, |this, cx| {
            this.phase = "done";
            let path = write(this, "autotest");
            eprintln!("[spike] wrote {path}");
            if std::env::var_os("SPIKE_KEEP_OPEN").is_none() {
                cx.quit();
            }
        });
    })
    .detach();
}
