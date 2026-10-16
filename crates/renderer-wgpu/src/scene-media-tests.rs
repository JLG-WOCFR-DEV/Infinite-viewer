use super::tests::{request_test_gpu, sample_presented_pixel};
use super::*;
use viewport_engine::Camera;
fn instance(key: u128, media: u128, x: f64, crop: [f32; 4]) -> SceneAsset {
    SceneAsset {
        grid_rect: Some([x, 0.0, 32.0, 32.0]),
        asset_key: key,
        media_key: media,
        layout_index: 0,
        resident: true,
        aspect_ratio: 1.0,
        color_seed: 0,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop_rect: crop,
        crop_editing: false,
        canvas_rotation_degrees: 0.0,
        canvas_rect: Some([x, 0.0, 32.0, 32.0]),
        selected: false,
        active: false,
    }
}
#[test]
fn one_upload_draws_independent_crops_and_picks_then_survives_one_instance_removal() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for shared media regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Canvas, 2);
    let first = instance(1001, 42, 0.0, [0.0, 0.0, 0.5, 1.0]);
    let second = instance(2002, 42, 64.0, [0.5, 0.0, 0.5, 1.0]);
    let rgba = (0..64)
        .flat_map(|i| {
            if i % 8 < 4 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            }
        })
        .collect();
    // The media can arrive before the instance scene; promotion must upload it once.
    renderer.queue_preview(42, 160, 8, 8, rgba)?;
    renderer.set_scene(&queue, &[first, second]);
    assert_eq!(renderer.preview_upload_counts(first.asset_key), (1, 0));
    assert_eq!(renderer.preview_upload_counts(second.asset_key), (1, 0));
    renderer.process_preview_uploads(&queue);
    assert_eq!(renderer.atlas_allocations.len(), 1);
    assert_eq!(
        renderer.displayed_preview(first.asset_key),
        renderer.displayed_preview(second.asset_key)
    );
    assert_eq!(renderer.hit_test([16.0, 16.0]), Some(first.asset_key));
    assert_eq!(renderer.hit_test([80.0, 16.0]), Some(second.asset_key));
    let mut camera = Camera::default();
    camera.resize(glam::Vec2::splat(128.0), 1.0);
    camera.world_center = glam::DVec2::new(64.0, 64.0);
    renderer.update_camera(&queue, CameraUniform::from_camera(camera, [0.0; 2], [128.0; 2]));
    let red = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 16, 16);
    let green = sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::BLACK, 128, 80, 16);
    assert_eq!(red, [255, 0, 0, 255]);
    assert_eq!(green, [0, 255, 0, 255]);
    let original_slot = allocation_for_asset(&renderer.atlas_allocations, 42).ok_or("missing slot")?;
    renderer.set_scene(
        &queue,
        &[
            SceneAsset {
                canvas_rotation_degrees: 0.0,
                canvas_rect: Some([16.0, 0.0, 32.0, 32.0]),
                selected: true,
                ..first
            },
            second,
        ],
    );
    assert_eq!(
        renderer.asset_rect(second.asset_key),
        Some([64.0, 0.0, 32.0, 32.0])
    );
    assert!(
        renderer
            .scene_asset(first.asset_key)
            .ok_or("missing first instance")?
            .selected
    );
    assert!(
        !renderer
            .scene_asset(second.asset_key)
            .ok_or("missing second instance")?
            .selected
    );
    renderer.set_scene(&queue, &[second]);
    let retained = allocation_for_asset(&renderer.atlas_allocations, 42).ok_or("shared texture evicted")?;
    assert_eq!(
        (retained.page, retained.x, retained.y),
        (original_slot.page, original_slot.x, original_slot.y)
    );
    assert!(renderer.displayed_preview(second.asset_key).is_some());
    // Rebinding the same placement cannot reuse its former source texture.
    renderer.set_scene(
        &queue,
        &[
            SceneAsset {
                media_key: 43,
                ..first
            },
            second,
        ],
    );
    assert!(renderer.displayed_preview(first.asset_key).is_none());
    assert!(renderer.displayed_preview(second.asset_key).is_some());
    renderer.set_scene(&queue, &[]);
    assert!(renderer.atlas_allocations.is_empty());
    Ok(())
}
#[test]
fn media_and_instance_namespaces_do_not_alias_during_color_and_animation_access() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for media namespace regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_scene(
        &queue,
        &[
            instance(1, 42, 0.0, [0.0, 0.0, 1.0, 1.0]),
            instance(42, 43, 64.0, [0.0, 0.0, 1.0, 1.0]),
        ],
    );
    renderer.queue_preview(42, 160, 2, 2, [255, 0, 0, 255].repeat(4))?;
    renderer.queue_preview(43, 160, 2, 2, [0, 255, 0, 255].repeat(4))?;
    renderer.process_preview_uploads(&queue);
    assert_eq!(
        renderer.read_preview_color(&device, &queue, 1, [0.5; 2])?.hex,
        "#FF0000"
    );
    assert_eq!(
        renderer.read_preview_color(&device, &queue, 42, [0.5; 2])?.hex,
        "#00FF00"
    );
    assert!(renderer.update_animation_frame(&queue, 1, 2, 2, &[0, 0, 255, 255].repeat(4)));
    assert_eq!(
        renderer.read_preview_color(&device, &queue, 1, [0.5; 2])?.hex,
        "#0000FF"
    );
    assert_eq!(
        renderer.read_preview_color(&device, &queue, 42, [0.5; 2])?.hex,
        "#00FF00"
    );
    Ok(())
}
#[test]
fn shared_photo_detail_survives_focus_switch_between_occurrences() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for shared photo detail")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 2);
    renderer.set_layout(&queue, LayoutMode::Focus, 2);
    let first = SceneAsset {
        active: true,
        ..instance(1, 42, 0.0, [0.0, 0.0, 1.0, 1.0])
    };
    let second = instance(2, 42, 64.0, [0.0, 0.0, 1.0, 1.0]);
    renderer.set_scene(&queue, &[first, second]);
    renderer.queue_preview(42, 4096, 4096, 1, [255, 0, 0, 255].repeat(4096))?;
    renderer.process_preview_uploads(&queue);
    let detail = renderer
        .displayed_preview(first.asset_key)
        .ok_or("missing detail")?;
    assert_eq!(detail.storage, PreviewStorage::PhotoDetail);
    renderer.set_scene(
        &queue,
        &[
            SceneAsset {
                active: false,
                resident: false,
                ..first
            },
            SceneAsset {
                active: true,
                ..second
            },
        ],
    );
    assert_eq!(renderer.displayed_preview(second.asset_key), Some(detail));
    assert_eq!(renderer.photo_detail.ok_or("detail evicted")?.asset_key, 42);
    Ok(())
}
