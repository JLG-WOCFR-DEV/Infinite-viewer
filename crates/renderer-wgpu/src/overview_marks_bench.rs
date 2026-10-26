use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};
#[test]
#[ignore = "optimized overview upload/rebase report; explicit output and machine required"]
fn optimized_overview_marks_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_OVERVIEW_MARKS_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let (device, queue) = tests::request_test_gpu().ok_or("GPU required")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    renderer.set_scene(&queue, &[]);
    let marks = (0..2048_u32)
        .map(|index| OverviewMark {
            center: [
                900_000_000.0 + f64::from(index % 64) * 4.0,
                -900_000_000.0 + f64::from(index / 64) * 4.0,
            ],
            maximum_edge: 0.001,
            radius_css: 4.0,
            count: 100,
            color: [0.65, 0.65, 0.67, 0.85],
            force: false,
        })
        .collect::<Vec<_>>();
    renderer.set_overview(&queue, &marks)?;
    let base = Camera {
        world_center: glam::DVec2::new(900_000_000.0, -900_000_000.0),
        viewport_px: glam::Vec2::splat(800.0),
        ..Camera::default()
    };
    renderer.update_camera_rebased(
        &queue,
        base,
        CameraUniform::from_camera(base, [0.0; 2], [800.0; 2]),
    );
    let mut scenarios = Vec::new();
    for name in [
        "overview-upload-2048",
        "overview-ordinary-pan-2048",
        "overview-origin-rebase-2048",
    ] {
        renderer.update_camera_rebased(
            &queue,
            base,
            CameraUniform::from_camera(base, [0.0; 2], [800.0; 2]),
        );
        let before = renderer.stats().upload_bytes;
        let started = Instant::now();
        let mut samples = Vec::new();
        while samples.len() < 2000 && (samples.len() < 128 || started.elapsed().as_secs_f64() < 1.0) {
            let offset = if name == "overview-origin-rebase-2048" {
                if samples.len().is_multiple_of(2) {
                    4096.0
                } else {
                    0.0
                }
            } else {
                f64::from(u32::try_from(samples.len())?) * 0.05
            };
            let camera = Camera {
                world_center: base.world_center + glam::DVec2::new(offset, 0.0),
                ..base
            };
            let tick = Instant::now();
            if name == "overview-upload-2048" {
                renderer.set_overview(&queue, &marks)?;
            } else {
                renderer.update_camera_rebased(
                    &queue,
                    camera,
                    CameraUniform::from_camera(camera, [0.0; 2], [800.0; 2]),
                );
            }
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        let uploaded = renderer.stats().upload_bytes - before;
        if name == "overview-ordinary-pan-2048" {
            assert_eq!(uploaded, 0);
        }
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        samples.sort_by(f64::total_cmp);
        let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
        scenarios.push(serde_json::json!({"name":name,"markCount":2048,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"uploadBytes":uploaded,"warmupCount":0}));
    }
    let source_files = [
        "crates/renderer-wgpu/src/lib.rs",
        "crates/renderer-wgpu/src/overview_marks_bench.rs",
        "crates/renderer-wgpu/src/shaders/synthetic.wgsl",
        "crates/viewport-engine/src/lib.rs",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for file in source_files {
        fingerprint.update(file.as_bytes());
        fingerprint.update(std::fs::read(root.join(file))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("missing SHA".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"renderer-overview-marks","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"scope":"warmed CPU synthesis and wgpu queue writes for 2048 overview glyphs; ordinary pan uses a uniform, rebasing reuploads glyph vertices; excludes GPU execution, SQLite, IPC, media and complete frames","baselineAvailable":false,"existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
