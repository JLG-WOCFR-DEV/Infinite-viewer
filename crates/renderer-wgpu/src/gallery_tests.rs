use super::{
    CameraUniform, GallerySnapshot, SceneAsset, SyntheticRenderer,
    tests::{request_test_gpu, sample_presented_pixel},
};
use viewport_engine::{Camera, GridLayout, GridOptions, LayoutMode};

fn asset(key: u128) -> SceneAsset {
    SceneAsset {
        asset_key: key,

        media_key: key,
        layout_index: (key - 1) as usize,
        grid_rect: None,
        resident: true,
        aspect_ratio: 1.0,
        color_seed: 1,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop_rect: [0.0, 0.0, 1.0, 1.0],
        crop_editing: false,
        canvas_rotation_degrees: 0.0,
        canvas_rect: None,
        selected: key == 2,
        active: key == 2,
    }
}

fn fixture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> Result<(SyntheticRenderer, Camera, GallerySnapshot), String> {
    let mut renderer = SyntheticRenderer::new(device, wgpu::TextureFormat::Rgba8UnormSrgb, 8);
    renderer.set_layout(queue, LayoutMode::Grid, 2);
    renderer.set_grid_layout(
        queue,
        GridLayout::new(
            &[1.0, 1.0],
            GridOptions {
                width: 400.0,
                target_height: 192.0,
                gap: 16.0,
                padding: 0.0,
            },
        ),
    );
    renderer.set_scene(queue, &[asset(1), asset(2)]);
    for key in [1, 2] {
        renderer.queue_preview(key, 160, 16, 16, vec![255; 16 * 16 * 4])?;
    }
    renderer.process_preview_uploads(queue);
    let mut camera = Camera::default();
    camera.resize(glam::Vec2::splat(400.0), 1.0);
    camera.world_center = glam::DVec2::splat(200.0);
    renderer.set_gallery_viewport(camera, [0.0; 2]);
    let grid = renderer.gallery_snapshot();
    Ok((renderer, camera, grid))
}

#[test]
fn textured_neighbours_fade_and_keep_size_while_photo_grows() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for gallery motion regression")?;
    let (mut renderer, mut camera, grid) = fixture(&device, &queue)?;
    renderer.hold_gallery(grid.clone());
    renderer.set_layout(&queue, LayoutMode::Focus, 2);
    camera.world_center = glam::DVec2::new(304.0, 96.0);
    camera.log2_zoom = (268.0_f64 / 192.0).log2();
    renderer.set_gallery_viewport(camera, [0.0; 2]);
    renderer.begin_gallery_focus(grid, true, 0.24);
    renderer.tick_gallery(&queue, 0.12);
    renderer.prepare_gallery_frame(&queue);
    renderer.update_camera(&queue, CameraUniform::from_camera(camera, [0.0; 2], [400.0; 2]));
    let snapshot = renderer.gallery_snapshot();
    let neighbour = snapshot
        .poses
        .iter()
        .find(|pose| pose.key == 1)
        .ok_or("neighbour")?;
    assert!((neighbour.rect.width() - 192.0).abs() < 0.001);
    assert!((neighbour.opacity - 0.5).abs() < 0.001);
    let pixel = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 400, 10, 140);
    assert!(
        (186..=190).contains(&pixel[0]),
        "resident neighbour must fade, pixel={pixel:?}"
    );
    renderer.tick_gallery(&queue, 0.12);
    assert!(!renderer.gallery_is_animating());
    assert_eq!(renderer.stats().instance_count, 1);
    Ok(())
}

#[test]
fn reflow_picking_uses_displayed_rectangles_and_retarget_does_not_jump() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for reflow regression")?;
    let (mut renderer, _camera, grid) = fixture(&device, &queue)?;
    renderer.scale_gallery([200.0, 200.0], 0.5);
    let scaled = renderer.gallery_snapshot();
    assert_eq!(renderer.hit_test([150.0, 150.0]), Some(1));
    assert_eq!(renderer.hit_test([10.0, 10.0]), None);
    renderer.begin_gallery_reflow(scaled.clone(), 0.18);
    assert_eq!(renderer.gallery_snapshot().poses, scaled.poses);
    renderer.tick_gallery(&queue, 0.06);
    let displayed = renderer.gallery_snapshot();
    renderer.begin_gallery_reflow(displayed.clone(), 0.18);
    assert_eq!(renderer.gallery_snapshot().poses, displayed.poses);
    renderer.tick_gallery(&queue, 0.18);
    assert_eq!(renderer.gallery_snapshot().poses, grid.poses);
    Ok(())
}

#[test]
fn source_texture_survives_scene_refresh_until_return_finishes() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for retention regression")?;
    let (mut renderer, mut camera, grid) = fixture(&device, &queue)?;
    renderer.set_layout(&queue, LayoutMode::Focus, 2);
    camera.world_center = glam::DVec2::new(304.0, 96.0);
    camera.log2_zoom = 1.0;
    renderer.set_gallery_viewport(camera, [0.0; 2]);
    renderer.queue_preview(2, 1280, 16, 16, vec![255; 16 * 16 * 4])?;
    renderer.process_preview_uploads(&queue);
    let photo = renderer.gallery_snapshot();
    renderer.hold_gallery(photo.clone());
    renderer.set_layout(&queue, LayoutMode::Grid, 2);
    camera.world_center = glam::DVec2::splat(200.0);
    camera.log2_zoom = 0.0;
    renderer.set_gallery_viewport(camera, [0.0; 2]);
    renderer.begin_gallery_focus(photo, false, 0.24);
    renderer.set_scene(&queue, &[asset(1), asset(2)]);
    assert!(
        renderer
            .atlas_allocations
            .keys()
            .any(|key| key.asset_key == 2 && key.lod == 1280)
    );
    renderer.tick_gallery(&queue, 0.24);
    assert!(!renderer.atlas_allocations.keys().any(|key| key.lod == 1280));
    assert_eq!(renderer.gallery_snapshot().poses, grid.poses);
    Ok(())
}

#[test]
fn direct_manipulation_cancels_motion_without_leaving_stale_instances() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for interruption regression")?;
    let (mut renderer, mut camera, grid) = fixture(&device, &queue)?;
    renderer.hold_gallery(grid.clone());
    renderer.set_layout(&queue, LayoutMode::Focus, 2);
    camera.world_center = glam::DVec2::new(304.0, 96.0);
    camera.log2_zoom = 1.0;
    renderer.set_gallery_viewport(camera, [0.0; 2]);
    renderer.begin_gallery_focus(grid, true, 0.24);
    renderer.tick_gallery(&queue, 0.08);
    renderer.prepare_gallery_frame(&queue);
    assert_eq!(renderer.stats().instance_count, 2);
    let before = renderer
        .gallery_snapshot()
        .poses
        .into_iter()
        .find(|pose| pose.active)
        .ok_or("displayed photo")?;
    let camera = renderer.gallery_displayed_camera().ok_or("interruption camera")?;
    renderer.cancel_gallery();
    renderer.set_gallery_viewport(camera, [0.0; 2]);
    renderer.prepare_gallery_frame(&queue);
    assert_eq!(renderer.stats().instance_count, 1);
    assert!(!renderer.gallery_is_animating());
    let after = renderer.gallery_snapshot();
    assert_eq!(after.poses.len(), 1);
    for (actual, expected) in after.poses[0]
        .rect
        .to_xywh()
        .into_iter()
        .zip(before.rect.to_xywh())
    {
        assert!((actual - expected).abs() < 0.001);
    }
    Ok(())
}
