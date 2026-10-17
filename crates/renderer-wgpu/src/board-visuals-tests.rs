use super::tests::{request_test_gpu, sample_presented_pixel};
use super::*;

fn asset(key: u128, rect: [f64; 4]) -> SceneAsset {
    SceneAsset {
        grid_rect: None,
        asset_key: key,
        media_key: key,
        layout_index: 0,
        resident: false,
        aspect_ratio: 1.0,
        color_seed: 1,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop_rect: [0.0, 0.0, 1.0, 1.0],
        crop_editing: false,
        canvas_rect: Some(rect),
        canvas_rotation_degrees: 0.0,
        selected: true,
        active: true,
    }
}

#[test]
fn board_surfaces_keep_exact_geometry_theme_and_selection_without_media() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for native board surfaces")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    for zoom in [-8.0, 8.0] {
        for dpi in [1_u16, 2] {
            let camera = Camera {
                world_center: glam::DVec2::new(900_000_000.125, -900_000_000.25),
                log2_zoom: zoom,
                viewport_px: glam::Vec2::splat(128.0),
                dpi_scale: f32::from(dpi),
            };
            let edge = 48.0 / camera.zoom();
            let item = asset(
                7,
                [
                    camera.world_center.x - edge / 2.0,
                    camera.world_center.y - edge / 2.0,
                    edge,
                    edge,
                ],
            );
            let size = 128 * u32::from(dpi);
            for light in [false, true] {
                renderer.set_board_light_theme(&queue, light);
                for kind in [BoardVisualKind::Note, BoardVisualKind::Group] {
                    renderer.set_board_scene(&queue, &[item], &[(7, kind)])?;
                    renderer.update_camera_rebased(
                        &queue,
                        camera,
                        CameraUniform::from_camera(camera, [0.0; 2], [size as f32; 2]),
                    );
                    let center = sample_presented_pixel(
                        &device,
                        &queue,
                        &mut renderer,
                        wgpu::Color::BLACK,
                        size,
                        size / 2,
                        size / 2,
                    );
                    if kind == BoardVisualKind::Group {
                        assert_eq!(center, [0, 0, 0, 255]);
                    } else {
                        let expected: i16 = if light { 248 } else { 66 };
                        assert!(
                            (i16::from(center[0]) - expected).abs() <= 1,
                            "note fill {center:?}"
                        );
                        assert_eq!(center[0], center[1]);
                        assert_eq!(center[1], center[2]);
                    }
                    let border = sample_presented_pixel(
                        &device,
                        &queue,
                        &mut renderer,
                        wgpu::Color::BLACK,
                        size,
                        40 * u32::from(dpi),
                        size / 2,
                    );
                    let expected: i16 = if light { 153 } else { 166 };
                    assert!((i16::from(border[0]) - expected).abs() <= 1, "border {border:?}");
                    assert_eq!(
                        sample_presented_pixel(
                            &device,
                            &queue,
                            &mut renderer,
                            wgpu::Color::BLACK,
                            size,
                            38 * u32::from(dpi),
                            size / 2
                        ),
                        [232, 216, 121, 255]
                    );
                    assert_eq!(renderer.hit_test(camera.world_center.to_array()), Some(7));
                    assert_eq!(renderer.stats().textured_assets, 0);
                    assert_eq!(renderer.visibility(camera, 1.0).visible_asset_keys, vec![7]);
                    assert!(renderer.atlas_allocations.is_empty());
                }
            }
        }
    }
    Ok(())
}

#[test]
fn board_surfaces_preserve_stacking_rotation_and_gesture_geometry() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for native board surfaces")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    let camera = Camera {
        viewport_px: glam::Vec2::splat(128.0),
        ..Camera::default()
    };
    let note = asset(7, [-24.0, -24.0, 48.0, 48.0]);
    let mut group = asset(8, [-24.0, -24.0, 48.0, 48.0]);
    group.layout_index = 1;
    renderer.set_board_scene(
        &queue,
        &[note, group],
        &[(7, BoardVisualKind::Note), (8, BoardVisualKind::Group)],
    )?;
    renderer.update_camera_rebased(
        &queue,
        camera,
        CameraUniform::from_camera(camera, [0.0; 2], [128.0; 2]),
    );
    let fill = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 64, 64);
    assert!(fill[0] > 0, "transparent group must preserve the note below");
    assert_eq!(renderer.hit_test([0.0, 0.0]), Some(8));
    renderer.set_board_scene(
        &queue,
        &[SceneAsset {
            canvas_rotation_degrees: 45.0,
            ..note
        }],
        &[(7, BoardVisualKind::Note)],
    )?;
    assert_eq!(renderer.hit_test([22.0, 22.0]), None);
    assert_eq!(renderer.hit_test([22.0, 0.0]), Some(7));
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 86, 86),
        [0, 0, 0, 255]
    );
    assert!(renderer.update_asset_canvas_rect(&queue, 7, [40.0, -24.0, 48.0, 48.0]));
    assert_eq!(renderer.hit_test([0.0, 0.0]), None);
    assert_eq!(renderer.board_visuals.get(&7), Some(&BoardVisualKind::Note));
    Ok(())
}

#[test]
fn rejected_board_visuals_keep_the_scene_and_plain_scenes_clear_native_styles() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for native board surfaces")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    let note = asset(7, [0.0, 0.0, 48.0, 48.0]);
    renderer.set_board_scene(&queue, &[note], &[(7, BoardVisualKind::Note)])?;
    let uploaded = renderer.stats().upload_bytes;
    for (assets, kinds) in [
        (vec![note], vec![(8, BoardVisualKind::Note)]),
        (
            vec![note],
            vec![(7, BoardVisualKind::Note), (7, BoardVisualKind::Group)],
        ),
        (vec![note, note], vec![(7, BoardVisualKind::Note)]),
    ] {
        assert!(renderer.set_board_scene(&queue, &assets, &kinds).is_err());
        assert_eq!(renderer.board_visuals.get(&7), Some(&BoardVisualKind::Note));
        assert_eq!(renderer.stats().upload_bytes, uploaded);
    }
    renderer.set_board_light_theme(&queue, false);
    assert_eq!(renderer.stats().upload_bytes, uploaded);
    renderer.set_scene(&queue, &[note]);
    assert!(renderer.board_visuals.is_empty());
    Ok(())
}
