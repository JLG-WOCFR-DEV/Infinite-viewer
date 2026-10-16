use super::{
    CameraUniform, SceneAsset, SyntheticRenderer,
    tests::{request_test_gpu, sample_presented_pixel},
};
use glam::Vec2;
use viewport_engine::{Camera, GridLayout, GridOptions, LayoutMode};

fn layout(width: f32, height: f32) -> GridLayout {
    GridLayout::new(
        &[f64::from(width / height)],
        GridOptions {
            width: f64::from(width),
            target_height: f64::from(height),
            gap: 8.0,
            padding: 0.0,
        },
    )
}

fn asset(width: f32, height: f32) -> SceneAsset {
    SceneAsset {
        grid_rect: Some([-width / 2.0, -height / 2.0, width, height].map(f64::from)),
        asset_key: 42,
        media_key: 42,
        layout_index: 0,
        resident: true,
        aspect_ratio: width / height,
        color_seed: 1,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop_rect: [0.0, 0.0, 1.0, 1.0],
        crop_editing: false,
        canvas_rotation_degrees: 0.0,
        canvas_rect: None,
        selected: true,
        active: true,
    }
}

#[test]
fn selection_ring_preserves_pixels_and_has_constant_css_width_across_aspect_zoom_and_dpi()
-> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for selection regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.queue_preview(42, 160, 256, 256, vec![255; 256 * 256 * 4])?;
    renderer.process_preview_uploads(&queue);
    for (width, height) in [(64.0, 16.0), (32.0, 32.0), (16.0, 64.0)] {
        renderer.set_grid_layout(&queue, layout(width, height));
        renderer.set_scene(&queue, &[asset(width, height)]);
        for dpi in [1.0_f32, 1.5, 2.0] {
            for zoom in [0.5_f32, 1.0, 2.0] {
                let mut camera = Camera::default();
                camera.resize(Vec2::splat(256.0), dpi);
                camera.world_center = glam::DVec2::new(f64::from(width / 2.0), f64::from(height / 2.0));
                camera.log2_zoom = f64::from(zoom).log2();
                let physical = (256.0 * dpi) as u32;
                let center = physical / 2;
                let left = ((128.0 - width * zoom / 2.0) * dpi) as u32;
                let top = ((128.0 - height * zoom / 2.0) * dpi) as u32;
                for accent in [[232, 216, 121], [215, 197, 95]] {
                    renderer.update_camera(
                        &queue,
                        CameraUniform::from_camera(camera, [0.0; 2], [physical as f32; 2])
                            .with_selection_color(accent),
                    );
                    // Scan both perpendicular edges, including original image pixels, gap and ring.
                    for step in -2_i32..=7 {
                        let outside_css = (step as f32 - 0.5) / dpi;
                        let expected = if outside_css < 0.0 {
                            [255; 4]
                        } else if (1.0..3.0).contains(&outside_css) {
                            [accent[0], accent[1], accent[2], 255]
                        } else {
                            [0, 0, 0, 255]
                        };
                        for (x, y) in [
                            (left.saturating_add_signed(-step), center),
                            (center, top.saturating_add_signed(-step)),
                        ] {
                            let actual = sample_presented_pixel(
                                &device,
                                &queue,
                                &mut renderer,
                                wgpu::Color::BLACK,
                                physical,
                                x,
                                y,
                            );
                            assert!(
                                actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
                                "{width}x{height} zoom {zoom} DPI {dpi} step {step}: {actual:?} != {expected:?}"
                            );
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn photo_preserves_selection_and_crop_but_has_no_selection_decoration() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for Photo selection regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    let selected = asset(64.0, 32.0);
    renderer.set_grid_layout(&queue, layout(64.0, 32.0));
    renderer.set_scene(&queue, &[selected]);
    renderer.queue_preview(42, 160, 256, 256, vec![255; 256 * 256 * 4])?;
    renderer.process_preview_uploads(&queue);
    let mut camera = Camera::default();
    camera.resize(Vec2::splat(256.0), 1.0);
    camera.world_center = glam::DVec2::new(32.0, 16.0);
    renderer.update_camera(&queue, CameraUniform::from_camera(camera, [0.0; 2], [256.0; 2]));
    // Grid: the active photo has a short marker beyond the lower selection ring.
    let active = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 128, 148);
    assert_eq!(active, [232, 216, 121, 255]);
    renderer.set_scene(
        &queue,
        &[SceneAsset {
            active: false,
            ..selected
        }],
    );
    let inactive = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 128, 148);
    assert_eq!(inactive, [0, 0, 0, 255]);
    renderer.set_scene(&queue, &[selected]);
    renderer.set_layout(&queue, LayoutMode::Focus, 1);
    assert!(
        renderer.scene_assets[0].selected,
        "render styling must not clear the selection"
    );
    for (x, y, expected) in [
        (95, 128, [0, 0, 0, 255]),
        (96, 128, [255; 4]),
        (128, 112, [255; 4]),
        (128, 148, [0, 0, 0, 255]),
    ] {
        let actual = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, x, y);
        assert_eq!(actual, expected);
    }
    renderer.set_scene(
        &queue,
        &[SceneAsset {
            crop_editing: true,
            crop_rect: [0.25, 0.25, 0.5, 0.5],
            ..selected
        }],
    );
    let handle = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 112, 120);
    assert_eq!(
        handle,
        [232, 216, 121, 255],
        "crop handles remain visible in Photo"
    );
    Ok(())
}
