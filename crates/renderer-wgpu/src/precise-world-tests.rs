use super::tests::{request_test_gpu, sample_presented_pixel};
use super::*;

fn distant_instance(key: u128, media: u128, x: f64) -> SceneAsset {
    SceneAsset {
        grid_rect: None,
        asset_key: key,
        media_key: media,
        layout_index: usize::from(key == 2002),
        resident: true,
        aspect_ratio: 1.0,
        color_seed: 0,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop_rect: [0.0, 0.0, 1.0, 1.0],
        crop_editing: false,
        canvas_rotation_degrees: 0.0,
        canvas_rect: Some([x, -900_000_000.0, 0.125, 0.125]),
        selected: false,
        active: false,
    }
}

fn distant_camera() -> Camera {
    Camera {
        world_center: glam::DVec2::new(900_000_000.312_5, -899_999_999.937_5),
        log2_zoom: 8.0,
        viewport_px: glam::Vec2::splat(128.0),
        dpi_scale: 1.0,
    }
}
#[test]
fn occurrence_selection_batches_uploads_preserves_media_and_gpu_contours() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for selection regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    let first = distant_instance(1001, 11, 900_000_000.125);
    let second = distant_instance(2002, 11, 900_000_000.375);
    renderer.set_scene(&queue, &[first, second]);
    renderer.queue_preview(11, 160, 8, 8, [255, 0, 0, 255].repeat(64))?;
    renderer.process_preview_uploads(&queue);
    update(&mut renderer, &queue, distant_camera());
    let media = renderer.stats().textured_assets;
    let before = renderer.stats().upload_bytes;
    renderer.set_scene_selection(&queue, &std::collections::HashSet::from([1001]), Some(1001));
    assert_eq!(renderer.stats().textured_assets, media);
    assert_eq!(
        renderer.stats().upload_bytes - before,
        2 * mem::size_of::<RenderInstance>() as u64
    );
    let selected = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 13, 64);
    assert_eq!(selected, [232, 216, 121, 255]);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 77, 64),
        [0, 0, 0, 255]
    );
    let bytes = renderer.stats().upload_bytes;
    renderer.set_scene_selection(&queue, &std::collections::HashSet::from([1001]), Some(1001));
    assert_eq!(renderer.stats().upload_bytes, bytes);
    renderer.set_scene_selection(&queue, &std::collections::HashSet::from([2002]), Some(2002));
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 13, 64),
        [0, 0, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 77, 64),
        [232, 216, 121, 255]
    );
    assert_eq!(
        renderer.hit_test([900_000_000.187_5, -899_999_999.937_5]),
        Some(1001)
    );
    assert_eq!(renderer.asset_rect(1001), first.canvas_rect);
    renderer.set_scene_selection(&queue, &std::collections::HashSet::new(), None);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 77, 64),
        [0, 0, 0, 255]
    );
    Ok(())
}

fn update(renderer: &mut SyntheticRenderer, queue: &wgpu::Queue, camera: Camera) {
    renderer.update_camera_rebased(
        queue,
        camera,
        CameraUniform::from_camera(camera, [0.0; 2], [128.0; 2]),
    );
}

#[test]
fn overview_dots_keep_screen_size_and_world_precision_without_media_or_picking_ids() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for overview regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    renderer.set_scene(&queue, &[]);
    let y = distant_camera().world_center.y;
    renderer.set_overview(
        &queue,
        &[
            OverviewMark {
                center: [900_000_000.187_5, y],
                maximum_edge: 0.001,
                radius_css: 3.0,
                count: 1,
                color: [1.0, 0.0, 0.0, 1.0],
                force: false,
            },
            OverviewMark {
                center: [900_000_000.437_5, y],
                maximum_edge: 0.001,
                radius_css: 3.0,
                count: 50_000,
                color: [0.0, 1.0, 0.0, 1.0],
                force: false,
            },
        ],
    )?;
    update(&mut renderer, &queue, distant_camera());
    assert_eq!(renderer.stats().instance_count, 0);
    assert_eq!(renderer.overview_count(), 2);
    assert_eq!(renderer.hit_test([900_000_000.187_5, y]), None);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 32, 64),
        [255, 0, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 96, 64),
        [0, 255, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 37, 64),
        [0, 0, 0, 255]
    );
    let mut moved = distant_camera();
    moved.world_center.x += 64.0;
    update(&mut renderer, &queue, moved);
    update(&mut renderer, &queue, distant_camera());
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 32, 64),
        [255, 0, 0, 255]
    );
    let retina = Camera {
        dpi_scale: 2.0,
        ..distant_camera()
    };
    renderer.update_camera_rebased(
        &queue,
        retina,
        CameraUniform::from_camera(retina, [0.0; 2], [256.0; 2]),
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 64, 128),
        [255, 0, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 71, 128),
        [0, 0, 0, 255]
    );
    update(&mut renderer, &queue, distant_camera());
    renderer.recolor_overview(&queue, [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 32, 64),
        [0, 0, 255, 255]
    );
    let uploads = renderer.stats().upload_bytes;
    renderer.recolor_overview(&queue, [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(renderer.stats().upload_bytes, uploads);
    let mark = renderer.overview_marks[0];
    assert!(
        renderer
            .set_overview(&queue, &vec![mark; MAX_OVERVIEW_MARKS + 1])
            .is_err()
    );
    assert_eq!(renderer.overview_count(), 2);
    renderer.clear_overview();
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 32, 64),
        [0, 0, 0, 255]
    );
    Ok(())
}

#[test]
fn distant_fractional_images_remain_distinct_in_gpu_picking_and_culling() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for precise world regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    let first = distant_instance(1001, 11, 900_000_000.125);
    let second = distant_instance(2002, 22, 900_000_000.375);
    renderer.set_scene(&queue, &[first, second]);
    renderer.queue_preview(11, 160, 8, 8, [255, 0, 0, 255].repeat(64))?;
    renderer.queue_preview(22, 160, 8, 8, [0, 255, 0, 255].repeat(64))?;
    renderer.process_preview_uploads(&queue);
    let camera = distant_camera();
    update(&mut renderer, &queue, camera);
    assert_eq!(
        renderer.render_origin.map(f64::to_bits),
        camera.world_center.to_array().map(f64::to_bits)
    );
    assert_eq!(renderer.asset_rect(1001), first.canvas_rect);
    assert_eq!(renderer.asset_rect(2002), second.canvas_rect);
    assert_eq!(
        renderer.hit_test([900_000_000.187_5, -899_999_999.937_5]),
        Some(1001)
    );
    assert_eq!(
        renderer.hit_test([900_000_000.437_5, -899_999_999.937_5]),
        Some(2002)
    );
    let mut visible = renderer.visibility(camera, 1.5).visible_asset_keys;
    visible.sort_unstable();
    assert_eq!(visible, [1001, 2002]);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 32, 64),
        [255, 0, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 96, 64),
        [0, 255, 0, 255]
    );
    let bytes = renderer.stats().upload_bytes;
    let mut panned = camera;
    for _ in 0..20 {
        panned.world_center.x += 1.0 / 256.0;
        update(&mut renderer, &queue, panned);
    }
    assert_eq!(
        renderer.stats().upload_bytes,
        bytes,
        "ordinary pan must not upload scene vertices"
    );
    assert_eq!(
        renderer.render_origin.map(f64::to_bits),
        camera.world_center.to_array().map(f64::to_bits)
    );
    panned.world_center.x += 10.0;
    update(&mut renderer, &queue, panned);
    assert!(renderer.stats().upload_bytes > bytes);
    assert_eq!(
        renderer.render_origin.map(f64::to_bits),
        panned.world_center.to_array().map(f64::to_bits)
    );
    update(&mut renderer, &queue, camera);
    assert_eq!(renderer.asset_rect(1001), first.canvas_rect);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 32, 64),
        [255, 0, 0, 255]
    );
    Ok(())
}

#[test]
fn held_gallery_preserves_fractional_world_geometry_across_rebase() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for precise gallery regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    renderer.set_scene(
        &queue,
        &[
            distant_instance(1001, 11, 900_000_000.125),
            distant_instance(2002, 22, 900_000_000.375),
        ],
    );
    renderer.queue_preview(11, 160, 8, 8, [255, 0, 0, 255].repeat(64))?;
    renderer.queue_preview(22, 160, 8, 8, [0, 255, 0, 255].repeat(64))?;
    renderer.process_preview_uploads(&queue);
    let camera = distant_camera();
    renderer.set_gallery_viewport(camera, [0.0; 2]);
    let snapshot = renderer.gallery_snapshot();
    assert_eq!(
        snapshot.poses[0].rect.to_xywh().map(f64::to_bits),
        [16.0_f64, 48.0, 32.0, 32.0].map(f64::to_bits)
    );
    assert_eq!(
        snapshot.poses[1].rect.to_xywh().map(f64::to_bits),
        [80.0_f64, 48.0, 32.0, 32.0].map(f64::to_bits)
    );
    renderer.hold_gallery(snapshot);
    renderer.set_scene(&queue, &[]);
    update(&mut renderer, &queue, camera);
    assert_eq!(
        renderer.gallery_hit_test([900_000_000.187_5, -899_999_999.937_5]),
        Some(1001)
    );
    assert_eq!(
        renderer.gallery_hit_test([900_000_000.437_5, -899_999_999.937_5]),
        Some(2002)
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 32, 64),
        [255, 0, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 96, 64),
        [0, 255, 0, 255]
    );
    Ok(())
}

#[test]
fn explicit_empty_scene_stays_empty_after_rebase_and_layout_change() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for explicit empty scene")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 32);
    renderer.set_scene(&queue, &[]);
    assert_eq!(renderer.stats().instance_count, 0);
    update(&mut renderer, &queue, distant_camera());
    assert_eq!(renderer.stats().instance_count, 0);
    renderer.set_layout(&queue, LayoutMode::Canvas, 32);
    assert_eq!(renderer.stats().instance_count, 0);
    let mut camera = distant_camera();
    camera.world_center = glam::DVec2::ZERO;
    camera.log2_zoom = 0.0;
    update(&mut renderer, &queue, camera);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 64, 64),
        [0, 0, 0, 255]
    );
    Ok(())
}

#[test]
fn canvas_rotation_preserves_source_pixels_and_rotates_picking_culling_and_selection() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for canvas rotation")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    let mut asset = distant_instance(1001, 42, 0.0);
    asset.canvas_rect = Some([0.0, 48.0, 128.0, 32.0]);
    asset.canvas_rotation_degrees = 90.0;
    asset.selected = true;
    renderer.set_scene(&queue, &[asset]);
    let rgba = (0..64)
        .flat_map(|i| {
            if i % 8 < 4 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            }
        })
        .collect();
    renderer.queue_preview(42, 160, 8, 8, rgba)?;
    renderer.process_preview_uploads(&queue);
    let camera = Camera {
        world_center: glam::DVec2::splat(64.0),
        viewport_px: glam::Vec2::splat(128.0),
        ..Camera::default()
    };
    update(&mut renderer, &queue, camera);
    assert_eq!(renderer.asset_rect(1001), asset.canvas_rect);
    assert_eq!(renderer.hit_test([64.0, 16.0]), Some(1001));
    assert_eq!(renderer.hit_test([1.0, 50.0]), None);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 64, 16),
        [255, 0, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 64, 112),
        [0, 255, 0, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 46, 64),
        [232, 216, 121, 255]
    );
    let small = Camera {
        world_center: glam::DVec2::new(64.0, 16.0),
        viewport_px: glam::Vec2::splat(10.0),
        ..Camera::default()
    };
    assert_eq!(renderer.visibility(small, 1.0).visible_asset_keys, vec![1001]);
    Ok(())
}

#[test]
fn gesture_rect_batch_preserves_precision_media_picking_and_rejects_partial_updates() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for gesture regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    let original = [
        distant_instance(1001, 11, 900_000_000.125),
        distant_instance(2002, 11, 900_000_000.375),
    ];
    renderer.set_scene(&queue, &original);
    renderer.queue_preview(11, 160, 8, 8, [255, 0, 0, 255].repeat(64))?;
    renderer.process_preview_uploads(&queue);
    update(&mut renderer, &queue, distant_camera());
    let before = renderer.stats().upload_bytes;
    let media = renderer.stats().textured_assets;
    let moved = [
        (1001, [900_000_000.187_5, -900_000_000.0, 0.125, 0.125]),
        (2002, [900_000_000.437_5, -900_000_000.0, 0.125, 0.125]),
    ];
    assert!(renderer.update_canvas_rects_batch(&queue, &moved));
    assert_eq!(
        renderer.stats().upload_bytes - before,
        2 * mem::size_of::<RenderInstance>() as u64
    );
    assert_eq!(renderer.stats().textured_assets, media);
    assert_eq!(
        renderer.hit_test([900_000_000.203_125, -899_999_999.937_5]),
        Some(1001)
    );
    let bytes = renderer.stats().upload_bytes;
    assert!(renderer.update_canvas_rects_batch(&queue, &moved));
    assert_eq!(renderer.stats().upload_bytes, bytes);
    assert!(!renderer.update_canvas_rects_batch(
        &queue,
        &[(1001, [0.0, 0.0, 1.0, 1.0]), (9999, [1.0, 1.0, 1.0, 1.0])]
    ));
    assert_eq!(
        renderer
            .asset_rect(1001)
            .ok_or("missing moved occurrence")?
            .map(f64::to_bits),
        moved[0].1.map(f64::to_bits)
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 40, 64),
        [255, 0, 0, 255]
    );
    let restored = original
        .iter()
        .map(|a| Ok((a.asset_key, a.canvas_rect.ok_or("missing original")?)))
        .collect::<Result<Vec<_>, String>>()?;
    assert!(renderer.update_canvas_rects_batch(&queue, &restored));
    assert_eq!(
        renderer
            .asset_rect(1001)
            .ok_or("missing restored occurrence")?
            .map(f64::to_bits),
        restored[0].1.map(f64::to_bits)
    );
    Ok(())
}

#[test]
fn resize_handles_keep_css_size_at_distant_coordinates_and_zoom_and_skip_unchanged_uploads()
-> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for native resize handles")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    renderer.set_scene(&queue, &[]);
    let mut camera = distant_camera();
    let corners = [camera.world_center.to_array()];
    renderer.set_resize_handles(&queue, &corners)?;
    let bytes = renderer.stats().upload_bytes;
    renderer.set_resize_handles(&queue, &corners)?;
    assert_eq!(renderer.stats().upload_bytes, bytes);
    assert!(renderer.set_resize_handles(&queue, &[[f64::NAN, 0.0]]).is_err());
    assert_eq!(renderer.resize_handle_count(), 1);
    update(&mut renderer, &queue, camera);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 64, 64),
        [232, 216, 121, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 68, 64),
        [0, 0, 0, 255]
    );
    camera.log2_zoom = -3.0;
    update(&mut renderer, &queue, camera);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 64, 64),
        [232, 216, 121, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 68, 64),
        [0, 0, 0, 255]
    );
    camera.dpi_scale = 2.0;
    renderer.update_camera_rebased(
        &queue,
        camera,
        CameraUniform::from_camera(camera, [0.0; 2], [256.0; 2]),
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 128, 128),
        [232, 216, 121, 255]
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 136, 128),
        [0, 0, 0, 255]
    );
    renderer.update_camera_rebased(
        &queue,
        camera,
        CameraUniform::from_camera(camera, [0.0; 2], [256.0; 2]).with_selection_color([215, 197, 95]),
    );
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::WHITE, 256, 128, 128),
        [215, 197, 95, 255]
    );
    renderer.set_resize_handles(&queue, &[])?;
    assert_eq!(renderer.resize_handle_count(), 0);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 256, 128, 128),
        [0, 0, 0, 255]
    );
    Ok(())
}
