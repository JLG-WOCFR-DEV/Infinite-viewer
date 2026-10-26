//! Per-frame records of the viewport layer and their summaries, for the autotest JSON and benchmarks.

use serde::Serialize;

use crate::geometry::LogicalRect;

/// How a frame reached the screen (ADR 0035).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentMode {
    /// Driven from GPUI's paint of the viewport element; lands in the same compositor commit as the chrome when
    /// the platform supports it. Used for geometry changes.
    Transactional,
    /// Driven by the engine at its own cadence, without a GPUI frame. Used for content changes.
    Asynchronous,
}

/// What the platform layer reports after moving the layer for a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NativeSyncInfo {
    /// The host (GPUI) layer presents inside the current compositor transaction (macOS), or the subsurface is in
    /// sync mode (Wayland). When true, a transactional present is atomic with the chrome. `None` when the
    /// platform has no such notion (Windows).
    pub host_presents_with_transaction: Option<bool>,
    /// The window is in an interactive live resize.
    pub in_live_resize: bool,
    /// The host window's content size in device pixels, as the native layer sees it.
    pub host_device_size: [u32; 2],
    /// This layer asked the host to present this frame in the transaction (macOS, feature `transactional-host`,
    /// decision D5): GPUI would otherwise have presented it outside.
    pub host_transaction_requested: bool,
}

/// One record per viewport present attempt.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct FrameRecord {
    /// Microseconds since the surface was created.
    pub t_us: u64,
    pub frame: u32,
    pub mode: PresentMode,
    pub logical: LogicalRect,
    pub scale: f32,
    /// What the layout asked for, in device pixels.
    pub expected_px: [u32; 2],
    /// What the swap chain was configured to when presenting.
    pub drawable_px: [u32; 2],
    pub reconfigured: bool,
    pub presented: bool,
    /// Main-thread cost of the call, in microseconds.
    pub sync_us: u64,
    pub native: NativeSyncInfo,
    pub headroom: Option<f32>,
}

/// Order statistics of a sample.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Distribution {
    pub samples: usize,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub unit: &'static str,
}

/// Nearest-rank quantiles of `values`.
#[must_use]
pub fn distribution(mut values: Vec<f64>, unit: &'static str) -> Distribution {
    values.retain(|value| value.is_finite());
    if values.is_empty() {
        return Distribution {
            unit,
            ..Distribution::default()
        };
    }
    values.sort_by(f64::total_cmp);
    let last = values.len() - 1;
    let pick = |quantile: f64| {
        // Ranks are small (frame counts), so the float round trip is exact.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "rank in [0, len - 1] for sample sizes far below 2^52"
        )]
        let rank = ((last as f64) * quantile).round() as usize;
        values[rank.min(last)]
    };
    Distribution {
        samples: values.len(),
        p50: pick(0.50),
        p95: pick(0.95),
        p99: pick(0.99),
        max: values[last],
        unit,
    }
}

/// Summary of one autotest phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct PhaseSummary {
    pub frames: usize,
    pub presented: usize,
    pub duration_ms: f64,
    pub sync_cost: Distribution,
    pub present_interval: Distribution,
    /// Frames whose swap-chain size differed from the laid-out viewport.
    pub size_mismatch_frames: usize,
    pub size_mismatch_max_px: u32,
    /// Frames in which the viewport rectangle changed.
    pub geometry_change_frames: usize,
    /// ... presented inside the host's compositor transaction: those are atomic with the chrome.
    pub geometry_change_with_host_transaction: usize,
    /// ... of which this layer requested the transaction (D5), rather than GPUI.
    pub geometry_change_with_requested_transaction: usize,
    /// ... presented outside it: chrome and viewport may differ for one compositor frame.
    pub geometry_change_without_host_transaction: usize,
    /// ... never presented (an occluded window, no drawable): the layer kept its old content at the new geometry,
    /// so these are not atomic either.
    pub geometry_change_not_presented: usize,
    pub live_resize_frames: usize,
}

impl PhaseSummary {
    /// Share of geometry changes that were atomic with the chrome, or `None` when the geometry never changed.
    #[must_use]
    pub fn atomic_geometry_ratio(&self) -> Option<f64> {
        (self.geometry_change_frames > 0).then(|| {
            #[allow(clippy::cast_precision_loss, reason = "frame counts are far below 2^52")]
            let ratio =
                self.geometry_change_with_host_transaction as f64 / self.geometry_change_frames as f64;
            ratio
        })
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "microsecond timestamps and costs stay far below 2^52"
)]
const fn micros(value: u64) -> f64 {
    value as f64
}

/// Summarises the frames of one phase, in presentation order.
#[must_use]
pub fn summarise(frames: &[FrameRecord]) -> PhaseSummary {
    let presented: Vec<&FrameRecord> = frames.iter().filter(|frame| frame.presented).collect();
    let intervals = presented
        .windows(2)
        .map(|pair| micros(pair[1].t_us.saturating_sub(pair[0].t_us)) / 1000.0)
        .collect();
    let mut summary = PhaseSummary {
        frames: frames.len(),
        presented: presented.len(),
        duration_ms: match (frames.first(), frames.last()) {
            (Some(first), Some(last)) => micros(last.t_us.saturating_sub(first.t_us)) / 1000.0,
            _ => 0.0,
        },
        sync_cost: distribution(frames.iter().map(|frame| micros(frame.sync_us)).collect(), "us"),
        present_interval: distribution(intervals, "ms"),
        live_resize_frames: frames.iter().filter(|frame| frame.native.in_live_resize).count(),
        ..PhaseSummary::default()
    };
    for (index, frame) in frames.iter().enumerate() {
        let mismatch = frame.expected_px[0]
            .abs_diff(frame.drawable_px[0])
            .max(frame.expected_px[1].abs_diff(frame.drawable_px[1]));
        if mismatch > 0 {
            summary.size_mismatch_frames += 1;
            summary.size_mismatch_max_px = summary.size_mismatch_max_px.max(mismatch);
        }
        let changed = index > 0 && frames[index - 1].logical != frame.logical;
        if changed {
            summary.geometry_change_frames += 1;
            if !frame.presented {
                summary.geometry_change_not_presented += 1;
            } else if frame.native.host_presents_with_transaction == Some(true) {
                summary.geometry_change_with_host_transaction += 1;
                if frame.native.host_transaction_requested {
                    summary.geometry_change_with_requested_transaction += 1;
                }
            } else {
                summary.geometry_change_without_host_transaction += 1;
            }
        }
    }
    summary
}
