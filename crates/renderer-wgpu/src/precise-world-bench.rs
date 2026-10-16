use super::tests::request_test_gpu;
use super::*;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn camera_scenario(renderer: &mut SyntheticRenderer, queue: &wgpu::Queue, rebase: bool) -> serde_json::Value {
    let mut camera = Camera {
        world_center: glam::DVec2::new(900_000_000.0, -900_000_000.0),
        log2_zoom: 8.0,
        viewport_px: glam::Vec2::splat(128.0),
        dpi_scale: 1.0,
    };
    let name = if rebase {
        "camera-origin-rebase-1024"
    } else {
        "camera-ordinary-pan-1024"
    };
    let update = |renderer: &mut SyntheticRenderer, camera: Camera| {
        renderer.update_camera_rebased(
            queue,
            camera,
            CameraUniform::from_camera(camera, [0.0; 2], [128.0; 2]),
        );
    };
    update(renderer, camera);
    for _ in 0..16 {
        camera.world_center.x += if rebase { 10.0 } else { 1.0 / 256.0 };
        update(renderer, camera);
    }
    let before = renderer.stats().upload_bytes;
    let started = Instant::now();
    let mut samples = Vec::new();
    while samples.len() < 2000 && (samples.len() < 128 || started.elapsed() < Duration::from_secs(1)) {
        // Alternate positions so ordinary input stays within one origin bucket.
        let sign: f64 = if samples.len() % 2 == 0 { 1.0 } else { -1.0 };
        camera.world_center.x = sign.mul_add(if rebase { 10.0 } else { 1.0 / 256.0 }, camera.world_center.x);
        let tick = Instant::now();
        update(renderer, camera);
        samples.push(tick.elapsed().as_secs_f64() * 1000.0);
    }
    let uploaded = renderer.stats().upload_bytes - before;
    assert_eq!(uploaded == 0, !rebase);
    let duration = started.elapsed().as_secs_f64() * 1000.0;
    samples.sort_by(f64::total_cmp);
    let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
    serde_json::json!({"name":name,"instanceCount":1024,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"warmupCount":16,"sceneUploadBytes":uploaded,"p95BudgetMs":1000.0/120.0,"passed":p(95)<1000.0/120.0})
}

fn write_report(
    workspace: &Path,
    output: &Path,
    machine: &str,
    reports: &[serde_json::Value],
) -> Result<(), Box<dyn std::error::Error>> {
    let source_files = [
        "crates/renderer-wgpu/src/lib.rs",
        "crates/viewport-engine/src/lib.rs",
        "crates/renderer-wgpu/src/gallery.rs",
        "crates/renderer-wgpu/src/shaders/synthetic.wgsl",
        "crates/renderer-wgpu/src/precise-world-bench.rs",
        "crates/renderer-wgpu/Cargo.toml",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for path in source_files {
        fingerprint.update(path.as_bytes());
        fingerprint.update(std::fs::read(workspace.join(path))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(workspace)
        .output()?;
    if !git.status.success() {
        return Err("missing SHA".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"renderer-camera-rebase","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":reports,"scope":"warmed CPU camera encoding and wgpu queue writes for 1024 distant Canvas instances; ordinary pan updates a uniform, origin rebase regenerates and uploads scene vertices; excludes GPU execution, full frame, decode, disk and IPC","existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

#[test]
#[ignore = "optimized real GPU queue benchmark, explicit machine and output required"]
fn optimized_camera_rebase_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_CAMERA_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(workspace.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let (device, queue) = request_test_gpu().ok_or("GPU required for camera benchmark")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1024);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1024);
    let assets = (0..1024_u32)
        .map(|index| SceneAsset {
            grid_rect: None,
            canvas_rotation_degrees: 0.0,
            canvas_rect: Some([
                900_000_000.0 + f64::from(index % 32),
                -900_000_000.0 + f64::from(index / 32),
                0.125,
                0.125,
            ]),
            asset_key: u128::from(index),
            media_key: u128::from(index),
            layout_index: usize::try_from(index).unwrap_or(0),
            resident: true,
            aspect_ratio: 1.0,
            color_seed: 0,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            selected: false,
            active: false,
        })
        .collect::<Vec<_>>();
    renderer.set_scene(&queue, &assets);
    assert_eq!(renderer.asset_rect(0), assets[0].canvas_rect);
    let reports = [false, true]
        .into_iter()
        .map(|rebase| camera_scenario(&mut renderer, &queue, rebase))
        .collect::<Vec<_>>();
    write_report(&workspace, &output, &machine, &reports)?;
    if reports.iter().any(|report| report["passed"] != true) {
        return Err("camera queue encoding exceeds the existing 120Hz frame budget".into());
    }
    Ok(())
}
