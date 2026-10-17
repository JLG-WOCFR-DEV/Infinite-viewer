use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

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
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_SURFACES_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    let evidence: serde_json::Value = serde_json::from_slice(&std::fs::read(std::env::var(
        "INFINITE_VIEWER_BOARD_SURFACES_BUILD",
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

fn scene(count: u32, kind: &str, camera: Camera) -> (Vec<SceneAsset>, Vec<(u128, BoardVisualKind)>) {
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
            resident: kind == "images" || (kind == "mixed" && index % 3 == 0),
            aspect_ratio: 1.0,
            color_seed: 0,
            quarter_turns: 0,
            straighten_degrees: 0.0,
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            crop_editing: false,
            selected: false,
            active: false,
        })
        .collect();
    let visuals = (0..count)
        .filter_map(|index| {
            let visual = match kind {
                "notes" => BoardVisualKind::Note,
                "groups" => BoardVisualKind::Group,
                "mixed" if index % 3 == 1 => BoardVisualKind::Note,
                "mixed" if index % 3 == 2 => BoardVisualKind::Group,
                _ => return None,
            };
            Some((u128::from(index + 1), visual))
        })
        .collect();
    (assets, visuals)
}

#[test]
#[ignore = "optimized document surfaces; explicit clean build provenance and output required"]
fn optimized_board_surface_report() -> Result<(), Box<dyn std::error::Error>> {
    let BenchInputs {
        output,
        machine,
        git_sha,
        binary_sha,
    } = checked_inputs()?;
    let (device, queue) = tests::request_test_gpu().ok_or("GPU required")?;
    let campaign = Instant::now();
    let mut scenarios = Vec::new();
    let count = 1024_u32;
    for kind in ["images", "notes", "groups", "mixed"] {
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
            let (mut assets, visuals) = scene(count, kind, camera);
            renderer.set_board_scene(&queue, &assets, &visuals)?;
            let size = 512 * u32::from(dpi);
            renderer.update_camera_rebased(
                &queue,
                camera,
                CameraUniform::from_camera(camera, [0.0; 2], [size as f32; 2]),
            );
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("document surfaces benchmark target"),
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
            for changing in [false, true] {
                let frame = |renderer: &mut SyntheticRenderer,
                             assets: &mut [SceneAsset],
                             index: usize|
                 -> Result<(), Box<dyn std::error::Error>> {
                    if changing {
                        assets[0].canvas_rect.as_mut().ok_or("missing geometry")?[0] =
                            camera.world_center.x - 256.0 + (index % 2) as f64;
                        renderer.set_board_scene(&queue, assets, &visuals)?;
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
                    frame(&mut renderer, &mut assets, index)?;
                }
                let before = renderer.stats().upload_bytes;
                let started = Instant::now();
                let mut samples = Vec::with_capacity(128);
                for index in 0..128 {
                    let tick = Instant::now();
                    frame(&mut renderer, &mut assets, index)?;
                    samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                }
                let duration = started.elapsed().as_secs_f64() * 1000.0;
                let uploaded = renderer.stats().upload_bytes - before;
                assert_eq!(
                    uploaded,
                    if changing {
                        128 * u64::from(count) * mem::size_of::<RenderInstance>() as u64
                    } else {
                        0
                    }
                );
                let mut ordered = samples.clone();
                ordered.sort_by(f64::total_cmp);
                let p = |q: usize| ordered[(ordered.len() * q).div_ceil(100).saturating_sub(1)];
                scenarios.push(serde_json::json!({"name":kind,"sceneUpdateEveryFrame":changing,
                    "residentInstances":count,"dpiScale":dpi,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),
                    "maxMs":ordered.last(),"sampleCount":samples.len(),"warmupCount":16,"durationMs":duration,
                    "uploadedInstanceBytes":uploaded,"samplesMs":samples}));
            }
        }
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-board-surfaces-gpu-frame","releaseBuild":true,
        "gitSha":git_sha,"gitDirty":false,"binarySha256":binary_sha,"machine":machine,"hostWorkloadsControlled":false,
        "generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),
        "durationMs":campaign.elapsed().as_secs_f64()*1000.0,"scenarios":scenarios,
        "scope":"1024 native image placeholders, note surfaces, transparent group frames or mixed nodes. Static draw or full scene replacement, instance upload, offscreen draw and GPU completion fence at distant coordinates, 512 CSS px square. Excludes text shaping/rasterization, SQLite, IPC, swapchain, WebView, decoding and user input latency.",
        "qualification":"Same-binary image-placeholder control, no historical baseline. Diagnostic offscreen measurement under uncontrolled host load; not full application or note-text qualification.","existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
