//! Frame summaries used by the autotest report.

use viewport_surface::{FrameRecord, LogicalRect, NativeSyncInfo, PresentMode, distribution, summarise};

fn frame(t_us: u64, width: f32, transaction: Option<bool>, drawable_width: u32) -> FrameRecord {
    FrameRecord {
        t_us,
        frame: 0,
        mode: PresentMode::Transactional,
        logical: LogicalRect::new(220.0, 40.0, width, 700.0),
        scale: 1.0,
        expected_px: [device(width), 700],
        drawable_px: [drawable_width, 700],
        reconfigured: false,
        presented: true,
        sync_us: t_us / 1000,
        native: NativeSyncInfo {
            host_presents_with_transaction: transaction,
            in_live_resize: transaction == Some(true),
            host_device_size: [1200, 780],
            host_transaction_requested: false,
        },
        headroom: Some(1.0),
    }
}

fn device(width: f32) -> u32 {
    viewport_surface::device_px(width, 1.0)
}

#[test]
fn distribution_uses_nearest_rank_and_ignores_non_finite_values() {
    let values = (1..=100)
        .map(f64::from)
        .chain([f64::NAN, f64::INFINITY])
        .collect();
    let summary = distribution(values, "ms");
    assert_eq!(summary.samples, 100);
    assert!((summary.p50 - 51.0).abs() < 1e-9, "{summary:?}");
    assert!((summary.p95 - 95.0).abs() < 1e-9, "{summary:?}");
    assert!((summary.p99 - 99.0).abs() < 1e-9, "{summary:?}");
    assert!((summary.max - 100.0).abs() < 1e-9, "{summary:?}");
    assert_eq!(summary.unit, "ms");
    let empty = distribution(Vec::new(), "us");
    assert_eq!(empty.samples, 0);
}

#[test]
fn summary_counts_atomic_and_non_atomic_geometry_changes() {
    let frames = [
        frame(0, 900.0, Some(true), 900),
        frame(16_000, 910.0, Some(true), 910),
        frame(32_000, 920.0, Some(false), 920),
        frame(48_000, 920.0, Some(false), 920),
        frame(64_000, 930.0, None, 925),
    ];
    let summary = summarise(&frames);
    assert_eq!(summary.frames, 5);
    assert_eq!(summary.presented, 5);
    assert!((summary.duration_ms - 64.0).abs() < 1e-9);
    assert_eq!(summary.geometry_change_frames, 3);
    assert_eq!(summary.geometry_change_with_host_transaction, 1);
    assert_eq!(summary.geometry_change_without_host_transaction, 2);
    assert_eq!(summary.geometry_change_not_presented, 0);
    assert_eq!(summary.size_mismatch_frames, 1);
    assert_eq!(summary.size_mismatch_max_px, 5);
    assert_eq!(summary.live_resize_frames, 2);
    assert_eq!(summary.present_interval.samples, 4);
    assert!((summary.present_interval.p50 - 16.0).abs() < 1e-9);
    let ratio = summary.atomic_geometry_ratio().unwrap_or(f64::NAN);
    assert!((ratio - 1.0 / 3.0).abs() < 1e-9, "{ratio}");
}

#[test]
fn summary_of_a_still_viewport_has_no_geometry_ratio() {
    let frames = [
        frame(0, 900.0, Some(true), 900),
        frame(16_000, 900.0, Some(true), 900),
    ];
    let summary = summarise(&frames);
    assert_eq!(summary.geometry_change_frames, 0);
    assert_eq!(summary.atomic_geometry_ratio(), None);
    assert_eq!(summarise(&[]).frames, 0);
}

/// P1.9: with the window occluded nothing presents, yet every frame still carried the host's transaction flag. The
/// summary counted them as atomic, so the gate read 236/236 for a sweep that showed nothing.
#[test]
fn geometry_changes_that_never_presented_are_not_atomic() {
    let frames: Vec<FrameRecord> = (0u64..)
        .zip([900.0, 910.0, 920.0, 930.0])
        .map(|(index, width)| FrameRecord {
            presented: index == 0,
            ..frame(16_000 * index, width, Some(true), device(width))
        })
        .collect();
    let summary = summarise(&frames);
    assert_eq!(summary.presented, 1);
    assert_eq!(summary.geometry_change_frames, 3);
    assert_eq!(summary.geometry_change_not_presented, 3);
    assert_eq!(summary.geometry_change_with_host_transaction, 0);
    assert_eq!(summary.atomic_geometry_ratio(), Some(0.0));
}
