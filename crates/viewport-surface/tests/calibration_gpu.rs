//! Renders the calibration pattern offscreen on the real GPU and reads it back: values above 1.0 and colours
//! outside sRGB must survive in `Rgba16Float`. The expected values are those the phase 0 surface spike read back.
//! The test passes vacuously only when the machine has no GPU adapter at all, and says so.

use viewport_surface::{CalibrationPattern, ReadbackError, analyse, wgpu};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

#[test]
fn calibration_pattern_keeps_extended_values_in_f16() -> Result<(), ReadbackError> {
    let Some((device, queue)) = device() else {
        eprintln!("skipped: no GPU adapter on this machine");
        return Ok(());
    };
    let mut pattern = CalibrationPattern::new(&device);
    let snapshot = pattern.render_offscreen(&device, &queue, 980, 716, 1.0)?;
    assert_eq!((snapshot.width, snapshot.height), (980, 716));
    let report = analyse(&snapshot, "offscreen");

    // The ramp reaches max(4, 1.25 × headroom) = 4 on an SDR headroom.
    assert!((report.ramp_max_value - 4.0).abs() < 0.05, "{report:?}");
    assert!(report.ramp_first_value < 0.05, "{report:?}");
    let expected_steps = [0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0];
    assert_eq!(report.step_patch_values.len(), expected_steps.len());
    for (value, expected) in report.step_patch_values.iter().zip(expected_steps) {
        assert!((value - expected).abs() < 1e-3, "{value} vs {expected}");
    }
    // Wide-gamut green has negative red and blue in linear sRGB; its clipped half does not.
    assert!(
        report.p3_green_wide[0] < -0.2 && report.p3_green_wide[2] < -0.05,
        "{report:?}"
    );
    assert!(report.p3_green_wide[1] > 1.0, "{report:?}");
    assert!(
        report.p3_green_clipped.iter().all(|channel| *channel >= 0.0),
        "{report:?}"
    );
    assert!(
        report.rec2020_green_wide[0] < report.p3_green_wide[0],
        "{report:?}"
    );
    // f16 resolves the low-light ramp far more finely than 8-bit storage.
    assert!(
        report.banding_unique_f16 > 10 * report.banding_unique_8bit,
        "{report:?}"
    );

    // A larger headroom stretches the ramp past 4.
    let bright = analyse(
        &pattern.render_offscreen(&device, &queue, 980, 716, 8.0)?,
        "offscreen",
    );
    assert!((bright.ramp_max_value - 10.0).abs() < 0.1, "{bright:?}");
    Ok(())
}

#[test]
fn analysis_rejects_snapshots_too_small_to_measure() {
    let tiny = viewport_surface::Snapshot {
        width: 4,
        height: 4,
        rgba: vec![half::f16::ZERO; 64],
    };
    let report = analyse(&tiny, "tiny");
    assert!(report.source.contains("too small"));
    assert_eq!(report.step_patch_values, [] as [f32; 0]);
}
