use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};
use viewport_engine::SelectionMarquee;

struct BenchInputs {
    output: PathBuf,
    machine: String,
    git_sha: String,
    binary_sha: String,
}

fn checked_inputs() -> Result<BenchInputs, Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_MARQUEE_GPU_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    let evidence: serde_json::Value = serde_json::from_slice(&std::fs::read(std::env::var(
        "INFINITE_VIEWER_MARQUEE_GPU_BUILD",
    )?)?)?;
    let git_sha = evidence["gitSha"].as_str().ok_or("build SHA required")?;
    let binary_sha = format!("{:x}", Sha256::digest(std::fs::read(std::env::current_exe()?)?));
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if evidence["passed"] != true
        || evidence["gitDirty"] != false
        || evidence["testBinarySha256"].as_str() != Some(binary_sha.as_str())
        || machine.trim().is_empty()
        || output.exists()
        || !output.starts_with(root.join("artifacts"))
        || !git.status.success()
        || String::from_utf8(git.stdout)?.trim() != git_sha
        || !status.status.success()
        || !status.stdout.is_empty()
    {
        return Err("invalid benchmark provenance or output".into());
    }
    Ok(BenchInputs {
        output,
        machine,
        git_sha: git_sha.to_owned(),
        binary_sha,
    })
}

#[test]
#[ignore = "optimized marquee frames; explicit clean build provenance and output required"]
fn optimized_marquee_frame_report() -> Result<(), Box<dyn std::error::Error>> {
    let BenchInputs {
        output,
        machine,
        git_sha,
        binary_sha,
    } = checked_inputs()?;
    let (device, queue) = tests::request_test_gpu().ok_or("GPU required")?;
    let campaign = Instant::now();
    let mut scenarios = Vec::new();
    for count in [0_u32, 1024] {
        for dpi in [1_u16, 2] {
            let mut renderer =
                SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, count.max(1));
            renderer.set_layout(&queue, LayoutMode::Canvas, count.max(1));
            let camera = Camera {
                world_center: glam::DVec2::new(900_000_000.125, -900_000_000.25),
                viewport_px: glam::Vec2::splat(512.0),
                dpi_scale: f32::from(dpi),
                log2_zoom: 0.0,
            };
            let assets = (0..count)
                .map(|index| SceneAsset {
                    grid_rect: None,
                    canvas_rotation_degrees: 0.0,
                    canvas_rect: Some([
                        camera.world_center.x + f64::from(index % 32) * 16.0 - 256.0,
                        camera.world_center.y + f64::from(index / 32) * 16.0 - 256.0,
                        12.0,
                        12.0,
                    ]),
                    asset_key: u128::from(index + 1),
                    media_key: 1,
                    layout_index: index as usize,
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
            let size = 512 * u32::from(dpi);
            renderer.update_camera_rebased(
                &queue,
                camera,
                CameraUniform::from_camera(camera, [0.0; 2], [size as f32; 2]),
            );
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("marquee benchmark target"),
                size: wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
            for overlay in [false, true] {
                let start = glam::Vec2::splat(64.0);
                let mut geometry =
                    SelectionMarquee::new(start, camera.screen_to_world(start)).ok_or("invalid geometry")?;
                renderer.clear_marquee();
                let frame = |renderer: &mut SyntheticRenderer,
                             geometry: &mut SelectionMarquee,
                             index: usize|
                 -> Result<(), Box<dyn std::error::Error>> {
                    if overlay {
                        let point = glam::Vec2::new(440.0 + (index % 2) as f32, 448.0);
                        assert!(geometry.update(point, camera.screen_to_world(point)));
                        renderer.set_marquee(&queue, geometry.bounds())?;
                    }
                    let mut encoder =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                    renderer.encode(
                        &mut encoder,
                        &target,
                        wgpu::Color::BLACK,
                        [0, 0, size, size],
                        false,
                    );
                    let submission = queue.submit([encoder.finish()]);
                    device.poll(wgpu::PollType::Wait {
                        submission_index: Some(submission),
                        timeout: Some(Duration::from_secs(5)),
                    })?;
                    Ok(())
                };
                for index in 0..16 {
                    frame(&mut renderer, &mut geometry, index)?;
                }
                let before = renderer.stats().upload_bytes;
                let started = Instant::now();
                let mut samples = Vec::with_capacity(128);
                for index in 0..128 {
                    let tick = Instant::now();
                    frame(&mut renderer, &mut geometry, index)?;
                    samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                }
                let duration = started.elapsed().as_secs_f64() * 1000.0;
                let uploaded = renderer.stats().upload_bytes - before;
                assert_eq!(
                    uploaded,
                    if overlay {
                        128 * mem::size_of::<RenderInstance>() as u64
                    } else {
                        0
                    }
                );
                let mut ordered = samples.clone();
                ordered.sort_by(f64::total_cmp);
                let p = |q: usize| ordered[(ordered.len() * q).div_ceil(100).saturating_sub(1)];
                scenarios.push(
                    serde_json::json!({"name":if overlay {"active-marquee"} else {"control-no-marquee"},
                    "residentInstances":count,"dpiScale":dpi,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),
                    "maxMs":ordered.last(),"sampleCount":samples.len(),"warmupCount":16,"durationMs":duration,
                    "uploadedInstanceBytes":uploaded,"samplesMs":samples}),
                );
            }
        }
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-marquee-gpu-frame","releaseBuild":true,
        "gitSha":git_sha,"gitDirty":false,"binarySha256":binary_sha,"machine":machine,"hostWorkloadsControlled":false,
        "generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "durationMs":campaign.elapsed().as_secs_f64()*1000.0,"scenarios":scenarios,
        "scope":"Warmed native pointer geometry, one rectangle instance upload, offscreen draw and GPU completion fence. Synthetic placeholders at distant coordinates, 512 CSS px square. Excludes SQLite selection on release, IPC, swapchain, WebView, decoding and user input latency.",
        "qualification":"Same-binary no-overlay control, no historical baseline. Diagnostic offscreen frame measurement under uncontrolled host load; not full application frame qualification.","existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
