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
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_TEXT_GPU_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    let evidence: serde_json::Value =
        serde_json::from_slice(&std::fs::read(std::env::var("INFINITE_VIEWER_TEXT_GPU_BUILD")?)?)?;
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
#[ignore = "optimized native text GPU report; explicit clean build provenance and output required"]
fn optimized_board_text_gpu_report() -> Result<(), Box<dyn std::error::Error>> {
    let BenchInputs {
        output,
        machine,
        git_sha,
        binary_sha,
    } = checked_inputs()?;
    let (device, queue) = tests::request_test_gpu().ok_or("GPU required")?;
    let campaign = Instant::now();
    let mut scenarios = Vec::new();
    let raster = raster_text()?;
    for dpi in [1_u16, 2] {
        for mode in ["surfaces", "resident", "move", "replace-two"] {
            let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1024);
            renderer.set_layout(&queue, LayoutMode::Canvas, 1024);
            let camera = Camera {
                world_center: glam::DVec2::new(900_000_000.125, -900_000_000.25),
                viewport_px: glam::Vec2::splat(512.0),
                dpi_scale: f32::from(dpi),
                log2_zoom: 0.0,
            };
            let assets = scene(camera);
            let visuals = (961..=1024_u128)
                .map(|key| (key, BoardVisualKind::Note))
                .collect::<Vec<_>>();
            renderer.set_board_scene(&queue, &assets, &visuals)?;
            let size = 512 * u32::from(dpi);
            renderer.update_camera_rebased(
                &queue,
                camera,
                CameraUniform::from_camera(camera, [0.0; 2], [size as f32; 2]),
            );
            let mut tiles = visuals
                .iter()
                .map(|(key, _)| BoardTextTile {
                    key: *key,
                    node_key: *key,
                    local_rect: [0.0, 0.0, 1.0, 1.0],
                    size_px: [128; 2],
                })
                .collect::<Vec<_>>();
            if mode != "surfaces" {
                renderer.set_board_text_tiles(&queue, 1, &tiles)?;
                for pair in tiles.chunks(2) {
                    renderer.process_preview_uploads(&queue);
                    for tile in pair {
                        assert_eq!(
                            renderer.upload_board_text_tile(&device, &queue, 1, tile.key, &raster.rgba)?,
                            BoardTextUpload::Accepted
                        );
                    }
                }
            }
            let texture = target_texture(&device, size);
            let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let frame = |renderer: &mut SyntheticRenderer,
                         tiles: &mut [BoardTextTile],
                         index: usize|
             -> Result<(), Box<dyn std::error::Error>> {
                renderer.process_preview_uploads(&queue);
                if mode == "move" {
                    let mut rect = assets[960].canvas_rect.ok_or("note rectangle required")?;
                    rect[0] += (index % 2) as f64;
                    renderer.update_asset_canvas_rect(&queue, 961, rect);
                } else if mode == "replace-two" {
                    for offset in 0..2 {
                        let entry = (index * 2 + offset) % 64;
                        tiles[entry].key = 10000 + (index * 2 + offset) as u128;
                    }
                    renderer.set_board_text_tiles(&queue, 1, tiles)?;
                    for offset in 0..2 {
                        let entry = (index * 2 + offset) % 64;
                        assert_eq!(
                            renderer.upload_board_text_tile(
                                &device,
                                &queue,
                                1,
                                tiles[entry].key,
                                &raster.rgba
                            )?,
                            BoardTextUpload::Accepted
                        );
                    }
                    assert_eq!(renderer.upload_budget.snapshot().used_uploads, 2);
                }
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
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
                frame(&mut renderer, &mut tiles, index)?;
            }
            let before = renderer.stats().upload_bytes;
            let mut samples = Vec::with_capacity(128);
            let started = Instant::now();
            for index in 16..144 {
                let tick = Instant::now();
                frame(&mut renderer, &mut tiles, index)?;
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
            }
            let duration = started.elapsed().as_secs_f64() * 1000.0;
            let uploaded = renderer.stats().upload_bytes - before;
            if matches!(mode, "surfaces" | "resident") {
                assert_eq!(uploaded, 0);
            }
            assert_eq!(
                renderer.draw_instance_count,
                if mode == "surfaces" { 1024 } else { 1088 }
            );
            let mut sorted = samples.clone();
            sorted.sort_by(f64::total_cmp);
            let p = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(
                serde_json::json!({"name":mode,"dpiScale":dpi,"residentNodes":1024,"noteNodes":64,
                "textTiles":if mode=="surfaces"{0}else{64},"textureBytes":renderer.board_text_texture_bytes(),
                "p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":sorted.last(),"sampleCount":samples.len(),
                "warmupCount":16,"durationMs":duration,"uploadedBytes":uploaded,"samplesMs":samples}),
            );
        }
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-board-text-gpu-frame","releaseBuild":true,
        "gitSha":git_sha,"gitDirty":false,"evidenceEligible":true,"binarySha256":binary_sha,"machine":machine,"hostWorkloadsControlled":false,
        "durationMs":campaign.elapsed().as_secs_f64()*1000.0,"scenarios":scenarios,"existingBudgetChanged":false,
        "scope":"1024 nodes including 64 note surfaces, with zero or 64 shaped text tiles at distant coordinates. Each sample includes instance updates where requested, texture writes where requested, offscreen draw and a GPU completion fence. Text is shaped once before measurement; excludes worker scheduling, host tile selection, font initialization, SQLite, IPC, swapchain and input latency.",
        "qualification":"Same-binary surface control, no historical text baseline. Logical texture bytes exclude driver overhead, buffers and render targets; uncontrolled host load. This is not application text or whole-process memory qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

fn scene(camera: Camera) -> Vec<SceneAsset> {
    (0..1024_u32)
        .map(|i| {
            let (column, row, gap, edge) = if i < 960 {
                (i % 32, i / 32, 16.0, 12.0)
            } else {
                ((i - 960) % 8, (i - 960) / 8, 64.0, 60.0)
            };
            board_text_tests::note(
                u128::from(i + 1),
                [
                    f64::from(column).mul_add(gap, camera.world_center.x - 256.0),
                    f64::from(row).mul_add(gap, camera.world_center.y - 256.0),
                    edge,
                    edge,
                ],
            )
        })
        .collect::<Vec<_>>()
}

fn target_texture(device: &wgpu::Device, size: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native note text benchmark target"),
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
    })
}

fn raster_text() -> Result<::board_text::TextTile, ::board_text::TextError> {
    ::board_text::TextRasterizer::new().rasterize(
        &::board_text::TextTileRequest {
            key: 1,
            text: "Été 日本\nمرحبا\n12:45".into(),
            note_size: [126.0; 2],
            origin_px: [-1.0; 2],
            scale: 1.0,
            size_px: [128; 2],
            foreground: [230; 3],
        },
        || false,
    )
}
