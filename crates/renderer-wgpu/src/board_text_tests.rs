use super::tests::{request_test_gpu, sample_presented_pixel};
use super::*;

#[test]
fn real_shaped_text_reaches_gpu_without_photo_processing() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for shaped note text")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    renderer.set_board_scene(
        &queue,
        &[note(7, [-63.0, -63.0, 126.0, 126.0])],
        &[(7, BoardVisualKind::Note)],
    )?;
    let tile = BoardTextTile {
        key: 70,
        node_key: 7,
        local_rect: [0.0, 0.0, 1.0, 1.0],
        size_px: [128, 128],
    };
    let raster = ::board_text::TextRasterizer::new()
        .rasterize(
            &::board_text::TextTileRequest {
                key: 70,
                text: "Été — 漢字".into(),
                note_size: [126.0, 126.0],
                origin_px: [-1.0, -1.0],
                scale: 1.0,
                size_px: tile.size_px,
                foreground: [25, 130, 210],
            },
            || false,
        )
        .map_err(|error| error.to_string())?;
    let sample = raster
        .rgba
        .chunks_exact(4)
        .position(|pixel| pixel[3] == 255)
        .ok_or("solid glyph pixel required")?;
    renderer.set_board_text_tiles(&queue, 1, &[tile])?;
    renderer.process_preview_uploads(&queue);
    renderer.upload_board_text_tile(&device, &queue, 1, 70, &raster.rgba)?;
    let camera = Camera {
        viewport_px: glam::Vec2::splat(128.0),
        ..Camera::default()
    };
    renderer.update_camera_rebased(
        &queue,
        camera,
        CameraUniform::from_camera(camera, [0.0; 2], [128.0; 2]),
    );
    let actual = sample_presented_pixel(
        &device,
        &queue,
        &mut renderer,
        wgpu::Color::BLACK,
        128,
        (sample % 128) as u32,
        (sample / 128) as u32,
    );
    assert!(
        actual
            .iter()
            .zip([25_u8, 130, 210, 255])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "glyph color {actual:?}"
    );
    assert_eq!(renderer.stats().textured_assets, 0);
    Ok(())
}

pub fn note(key: u128, rect: [f64; 4]) -> SceneAsset {
    SceneAsset {
        grid_rect: None,
        asset_key: key,
        media_key: key,
        layout_index: 0,
        resident: false,
        aspect_ratio: 1.0,
        color_seed: 0,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop_rect: [0.0, 0.0, 1.0, 1.0],
        crop_editing: false,
        canvas_rect: Some(rect),
        canvas_rotation_degrees: 0.0,
        selected: false,
        active: false,
    }
}

fn tile(key: u128, node_key: u128) -> BoardTextTile {
    BoardTextTile {
        key,
        node_key,
        local_rect: [0.25, 0.25, 0.5, 0.5],
        size_px: [34, 34],
    }
}

fn pixels(tile: BoardTextTile, color: [u8; 4]) -> Vec<u8> {
    color.repeat(usize::from(tile.size_px[0]) * usize::from(tile.size_px[1]))
}

#[test]
fn more_than_sixty_four_small_tiles_share_pages_without_color_bleed() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for packed text")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 70);
    renderer.set_layout(&queue, LayoutMode::Canvas, 70);
    let assets = (0..70_u32)
        .map(|i| {
            note(
                u128::from(i + 1),
                [
                    f64::from(i % 10) * 12.0 - 60.0,
                    f64::from(i / 10) * 12.0 - 42.0,
                    10.0,
                    10.0,
                ],
            )
        })
        .collect::<Vec<_>>();
    let visuals = assets
        .iter()
        .map(|asset| (asset.asset_key, BoardVisualKind::Note))
        .collect::<Vec<_>>();
    renderer.set_board_scene(&queue, &assets, &visuals)?;
    let tiles = assets
        .iter()
        .map(|asset| BoardTextTile {
            size_px: [8; 2],
            ..tile(asset.asset_key + 1000, asset.asset_key)
        })
        .collect::<Vec<_>>();
    renderer.set_board_text_tiles(&queue, 1, &tiles)?;
    let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    for (i, item) in tiles.iter().enumerate() {
        if i % 2 == 0 {
            renderer.begin_upload_frame();
        }
        renderer.upload_board_text_tile(&device, &queue, 1, item.key, &pixels(*item, colors[i % 3]))?;
    }
    let camera = Camera {
        viewport_px: glam::Vec2::splat(128.0),
        ..Camera::default()
    };
    renderer.update_camera_rebased(
        &queue,
        camera,
        CameraUniform::from_camera(camera, [0.0; 2], [128.0; 2]),
    );
    for i in [0_u32, 1, 63, 64, 69] {
        assert_eq!(
            sample_presented_pixel(
                &device,
                &queue,
                &mut renderer,
                wgpu::Color::BLACK,
                128,
                i % 10 * 12 + 9,
                i / 10 * 12 + 27
            ),
            colors[i as usize % 3]
        );
    }
    assert_eq!(renderer.board_text_texture_bytes(), 4 * 1024 * 1024);
    assert_eq!(renderer.draw_instance_count, 140);
    Ok(())
}

#[test]
fn note_text_keeps_rotation_precision_dpi_theme_and_base_picking() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for note text")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    let tile = BoardTextTile {
        local_rect: [0.125, 0.125, 0.25, 0.25],
        ..tile(70, 7)
    };
    for zoom in [-8.0, 0.0, 8.0] {
        for dpi in [1_u16, 2] {
            let camera = Camera {
                world_center: glam::DVec2::new(900_000_000.125, -900_000_000.25),
                viewport_px: glam::Vec2::splat(128.0),
                log2_zoom: zoom,
                dpi_scale: f32::from(dpi),
            };
            let edge = 48.0 / camera.zoom();
            let size = 128 * u32::from(dpi);
            for degrees in [0_f64, 45.0, 90.0] {
                let mut note = note(
                    7,
                    [
                        camera.world_center.x - edge / 2.0,
                        camera.world_center.y - edge / 2.0,
                        edge,
                        edge,
                    ],
                );
                note.canvas_rotation_degrees = degrees;
                renderer.set_board_scene(&queue, &[note], &[(7, BoardVisualKind::Note)])?;
                renderer.set_board_text_tiles(&queue, 1, &[tile])?;
                renderer.process_preview_uploads(&queue);
                assert_eq!(
                    renderer.upload_board_text_tile(
                        &device,
                        &queue,
                        1,
                        70,
                        &pixels(tile, [0, 255, 0, 255])
                    )?,
                    BoardTextUpload::Accepted
                );
                renderer.update_camera_rebased(
                    &queue,
                    camera,
                    CameraUniform::from_camera(camera, [0.0; 2], [size as f32; 2]),
                );
                let (sin, cos) = degrees.to_radians().sin_cos();
                let point = [
                    (12.0_f64.mul_add(sin, -12.0 * cos) + 64.0) * f64::from(dpi),
                    (12.0_f64.mul_add(-cos, -12.0 * sin) + 64.0) * f64::from(dpi),
                ];
                for light in [true, false] {
                    renderer.set_board_light_theme(&queue, light);
                    assert_eq!(
                        sample_presented_pixel(
                            &device,
                            &queue,
                            &mut renderer,
                            wgpu::Color::BLACK,
                            size,
                            point[0] as u32,
                            point[1] as u32
                        ),
                        [0, 255, 0, 255]
                    );
                    assert_eq!(renderer.hit_test(camera.world_center.to_array()), Some(7));
                    assert_eq!(renderer.stats().instance_count, 1);
                    assert_eq!(renderer.draw_instance_count, 2);
                    assert_eq!(renderer.stats().textured_assets, 0);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn text_is_occluded_by_later_notes_but_not_transparent_groups() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for note text ordering")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    let notes = [
        note(7, [-24.0, -24.0, 48.0, 48.0]),
        note(8, [-24.0, -24.0, 48.0, 48.0]),
    ];
    let camera = Camera {
        viewport_px: glam::Vec2::splat(128.0),
        ..Camera::default()
    };
    renderer.update_camera_rebased(
        &queue,
        camera,
        CameraUniform::from_camera(camera, [0.0; 2], [128.0; 2]),
    );
    let tile = tile(70, 7);
    for kind in [BoardVisualKind::Note, BoardVisualKind::Group] {
        renderer.set_board_scene(&queue, &notes, &[(7, BoardVisualKind::Note), (8, kind)])?;
        renderer.set_board_text_tiles(&queue, 1, &[tile])?;
        renderer.process_preview_uploads(&queue);
        renderer.upload_board_text_tile(&device, &queue, 1, 70, &pixels(tile, [0, 255, 0, 255]))?;
        let color = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 64, 64);
        if kind == BoardVisualKind::Note {
            assert_eq!(color, [66, 66, 66, 255]);
        } else {
            assert_eq!(color, [0, 255, 0, 255]);
        }
        assert_eq!(renderer.hit_test([0.0, 0.0]), Some(8));
    }
    renderer.set_board_scene(&queue, &notes[1..], &[(8, BoardVisualKind::Note)])?;
    assert!(!renderer.board_text_tile_ready(1, 70));
    assert_eq!(renderer.draw_instance_count, 1);
    assert_eq!(
        renderer.upload_board_text_tile(&device, &queue, 1, 70, &[])?,
        BoardTextUpload::Stale
    );
    Ok(())
}

#[test]
fn text_reconciliation_is_atomic_bounded_and_rejects_stale_scopes() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for text residency")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    let note = note(7, [-24.0, -24.0, 48.0, 48.0]);
    renderer.set_board_scene(&queue, &[note], &[(7, BoardVisualKind::Note)])?;
    let tile = tile(70, 7);
    renderer.set_board_text_tiles(&queue, 1, &[tile])?;
    assert!(
        renderer
            .upload_board_text_tile(&device, &queue, 1, 70, &[])
            .is_err()
    );
    renderer.upload_board_text_tile(&device, &queue, 1, 70, &pixels(tile, [0, 0, 0, 0]))?;
    assert_eq!(renderer.board_text_texture_bytes(), 4);
    assert!(renderer.board_text_tile_ready(1, 70));
    let bytes = renderer.stats().upload_bytes;
    renderer.set_board_text_tiles(&queue, 1, &[tile])?;
    assert_eq!(renderer.stats().upload_bytes, bytes);
    assert!(
        renderer
            .set_board_text_tiles(
                &queue,
                1,
                &[BoardTextTile {
                    local_rect: [0.0, 0.0, 0.5, 0.5],
                    ..tile
                }]
            )
            .is_err()
    );
    assert!(renderer.board_text_tile_ready(1, 70));
    for bad in [
        vec![tile; 65],
        vec![tile, tile],
        vec![BoardTextTile { node_key: 8, ..tile }],
        vec![BoardTextTile {
            local_rect: [0.0, 0.0, f64::NAN, 1.0],
            ..tile
        }],
        vec![BoardTextTile {
            size_px: [2, 256],
            ..tile
        }],
        vec![BoardTextTile {
            local_rect: [0.5, 0.0, 1.0, 1.0],
            ..tile
        }],
    ] {
        assert!(renderer.set_board_text_tiles(&queue, 2, &bad).is_err());
        assert!(renderer.board_text_tile_ready(1, 70));
        assert_eq!(renderer.stats().upload_bytes, bytes);
    }
    for scope in 2..5 {
        let tiles = (0..64)
            .map(|key| BoardTextTile { key, ..tile })
            .collect::<Vec<_>>();
        renderer.set_board_text_tiles(&queue, scope, &tiles)?;
        assert_eq!(
            renderer.upload_board_text_tile(&device, &queue, scope - 1, 0, &[])?,
            BoardTextUpload::Stale
        );
        for item in &tiles {
            renderer.process_preview_uploads(&queue);
            assert_eq!(
                renderer.upload_board_text_tile(
                    &device,
                    &queue,
                    scope,
                    item.key,
                    &pixels(*item, [255, 0, 0, 255])
                )?,
                BoardTextUpload::Accepted
            );
        }
        assert_eq!(renderer.board_text_texture_bytes(), 4 * 1024 * 1024);
        let image_bytes = (u64::from(ATLAS_PAGE_SIZE[0]).pow(2) * u64::from(ATLAS_MAX_PAGES)
            + u64::from(PHOTO_DETAIL_MAX_EDGE).pow(2))
            * 5;
        assert!(image_bytes + renderer.board_text_texture_bytes() <= 256_000_000);
        assert_eq!(renderer.draw_instance_count, 65);
        assert_eq!(renderer.stats().instance_count, 1);
        assert!(
            tiles
                .iter()
                .all(|item| renderer.board_text_tile_ready(scope, item.key))
        );
    }
    renderer.set_scene(&queue, &[note]);
    assert_eq!(renderer.draw_instance_count, 1);
    assert!(!renderer.board_text_tile_ready(4, 0));
    Ok(())
}

#[test]
fn text_first_drain_leaves_one_upload_for_queued_images_each_frame() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for fair text/image uploads")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 3);
    renderer.set_layout(&queue, LayoutMode::Canvas, 3);
    let mut photo = note(8, [30.0, 0.0, 24.0, 24.0]);
    photo.resident = true;
    let second_photo = SceneAsset {
        asset_key: 9,
        media_key: 9,
        ..photo
    };
    renderer.set_board_scene(
        &queue,
        &[note(7, [-24.0, -24.0, 48.0, 48.0]), photo, second_photo],
        &[(7, BoardVisualKind::Note)],
    )?;
    let tiles = [tile(70, 7), tile(71, 7), tile(72, 7)];
    renderer.set_board_text_tiles(&queue, 1, &tiles)?;
    for key in [8, 9] {
        assert!(renderer.queue_preview(key, BROWSE_PREVIEW_LOD, 4, 4, vec![255; 64])?);
    }
    let rgba = pixels(tiles[0], [255; 4]);
    for index in 0..2 {
        renderer.begin_upload_frame();
        assert_eq!(
            renderer.upload_board_text_tile(&device, &queue, 1, tiles[index].key, &rgba)?,
            BoardTextUpload::Accepted
        );
        renderer.process_preview_uploads_in_frame(&queue);
        assert_eq!(
            [8, 9]
                .into_iter()
                .filter(|key| renderer.displayed_preview(*key).is_some())
                .count(),
            index + 1
        );
        assert_eq!(renderer.upload_budget_snapshot().used_uploads, 2);
        assert_eq!(
            renderer.upload_board_text_tile(&device, &queue, 1, tiles[index + 1].key, &rgba)?,
            BoardTextUpload::Deferred
        );
    }
    assert_eq!(renderer.pending_uploads.len(), 0);
    Ok(())
}

#[test]
fn text_shares_image_upload_limits_and_unchanged_frames_upload_nothing() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for shared upload budget")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    let mut photo = note(8, [30.0, 0.0, 24.0, 24.0]);
    photo.resident = true;
    renderer.set_board_scene(
        &queue,
        &[note(7, [-24.0, -24.0, 48.0, 48.0]), photo],
        &[(7, BoardVisualKind::Note)],
    )?;
    let tiles = [tile(70, 7), tile(71, 7)];
    renderer.set_board_text_tiles(&queue, 1, &tiles)?;
    assert!(renderer.queue_preview(8, BROWSE_PREVIEW_LOD, 4, 4, vec![255; 64])?);
    renderer.process_preview_uploads(&queue);
    assert_eq!(renderer.upload_budget.snapshot().used_uploads, 1);
    let rgba = pixels(tiles[0], [255, 255, 255, 255]);
    assert_eq!(
        renderer.upload_board_text_tile(&device, &queue, 1, 70, &rgba)?,
        BoardTextUpload::Accepted
    );
    assert_eq!(
        renderer.upload_board_text_tile(&device, &queue, 1, 71, &rgba)?,
        BoardTextUpload::Deferred
    );
    assert_eq!(renderer.upload_budget.snapshot().used_uploads, 2);
    assert!(!renderer.board_text_tile_ready(1, 71));
    renderer.process_preview_uploads(&queue);
    assert!(renderer.upload_budget.try_reserve(MAX_UPLOAD_BYTES_PER_FRAME));
    assert_eq!(
        renderer.upload_board_text_tile(&device, &queue, 1, 71, &rgba)?,
        BoardTextUpload::Deferred
    );
    renderer.process_preview_uploads(&queue);
    assert_eq!(
        renderer.upload_board_text_tile(&device, &queue, 1, 71, &rgba)?,
        BoardTextUpload::Accepted
    );
    let bytes = renderer.stats().upload_bytes;
    for _ in 0..10 {
        renderer.process_preview_uploads(&queue);
        renderer.set_board_text_tiles(&queue, 1, &tiles)?;
        renderer.upload_board_text_tile(&device, &queue, 1, 71, &rgba)?;
        assert_eq!(renderer.upload_budget.snapshot().used_uploads, 0);
        assert_eq!(renderer.stats().upload_bytes, bytes);
    }
    Ok(())
}

#[test]
fn adjacent_text_tiles_match_single_tile_with_alpha_and_linear_gutters() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for text seams")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    renderer.set_board_scene(
        &queue,
        &[note(7, [-32.0, -16.0, 64.0, 32.0])],
        &[(7, BoardVisualKind::Note)],
    )?;
    let whole = BoardTextTile {
        key: 1,
        node_key: 7,
        local_rect: [0.0, 0.0, 1.0, 1.0],
        size_px: [66, 34],
    };
    let left = BoardTextTile {
        key: 2,
        local_rect: [0.0, 0.0, 0.5, 1.0],
        size_px: [34, 34],
        ..whole
    };
    let right = BoardTextTile {
        key: 3,
        local_rect: [0.5, 0.0, 0.5, 1.0],
        ..left
    };
    let gradient = |tile: BoardTextTile, start: u8| {
        (0..tile.size_px[1])
            .flat_map(|_| (0..tile.size_px[0]).flat_map(move |x| [start + x as u8 * 3, 120, 210, 128]))
            .collect::<Vec<_>>()
    };
    for dpi in [1_u16, 2] {
        let camera = Camera {
            world_center: glam::DVec2::new(0.25, 0.0),
            viewport_px: glam::Vec2::splat(128.0),
            dpi_scale: f32::from(dpi),
            ..Camera::default()
        };
        let size = 128 * u32::from(dpi);
        renderer.update_camera_rebased(
            &queue,
            camera,
            CameraUniform::from_camera(camera, [0.0; 2], [size as f32; 2]),
        );
        renderer.set_board_text_tiles(&queue, 1, &[whole])?;
        renderer.process_preview_uploads(&queue);
        renderer.upload_board_text_tile(&device, &queue, 1, 1, &gradient(whole, 0))?;
        let xs = (62 * u32::from(dpi)..=66 * u32::from(dpi)).collect::<Vec<_>>();
        let reference = xs
            .iter()
            .map(|&x| {
                sample_presented_pixel(
                    &device,
                    &queue,
                    &mut renderer,
                    wgpu::Color::BLACK,
                    size,
                    x,
                    size / 2,
                )
            })
            .collect::<Vec<_>>();
        renderer.set_board_text_tiles(&queue, 1, &[left, right])?;
        renderer.process_preview_uploads(&queue);
        renderer.upload_board_text_tile(&device, &queue, 1, 2, &gradient(left, 0))?;
        renderer.upload_board_text_tile(&device, &queue, 1, 3, &gradient(right, 96))?;
        for (x, expected) in xs.into_iter().zip(reference) {
            assert_eq!(
                sample_presented_pixel(
                    &device,
                    &queue,
                    &mut renderer,
                    wgpu::Color::BLACK,
                    size,
                    x,
                    size / 2
                ),
                expected
            );
        }
    }
    Ok(())
}
