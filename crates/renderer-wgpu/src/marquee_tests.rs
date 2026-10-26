use super::tests::{request_test_gpu, sample_presented_pixel};
use super::*;

#[test]
fn marquee_gpu_keeps_css_border_at_distant_coordinates_zoom_and_dpi_without_picking() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for marquee regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    renderer.set_scene(&queue, &[]);
    for log2_zoom in [-8.0, 0.0, 8.0] {
        for dpi in [1_u16, 2] {
            let camera = Camera {
                world_center: glam::DVec2::new(900_000_000.125, -900_000_000.25),
                log2_zoom,
                viewport_px: glam::Vec2::splat(128.0),
                dpi_scale: f32::from(dpi),
            };
            let edge = 32.0 / camera.zoom();
            let bounds = [
                camera.world_center.x - edge,
                camera.world_center.y - edge,
                camera.world_center.x + edge,
                camera.world_center.y + edge,
            ];
            renderer.set_marquee(&queue, Some(bounds))?;
            let size = 128 * u32::from(dpi);
            renderer.update_camera_rebased(
                &queue,
                camera,
                CameraUniform::from_camera(camera, [0.0; 2], [size as f32; 2]),
            );
            let uploads = renderer.stats().upload_bytes;
            renderer.set_marquee(&queue, Some(bounds))?;
            assert_eq!(renderer.stats().upload_bytes, uploads);
            let border_x = 32 * u32::from(dpi) - 1;
            assert_eq!(
                sample_presented_pixel(
                    &device,
                    &queue,
                    &mut renderer,
                    wgpu::Color::BLACK,
                    size,
                    border_x,
                    size / 2
                ),
                [232, 216, 121, 255]
            );
            let outside_x = 32 * u32::from(dpi) - 2;
            assert_eq!(
                sample_presented_pixel(
                    &device,
                    &queue,
                    &mut renderer,
                    wgpu::Color::BLACK,
                    size,
                    outside_x,
                    size / 2
                ),
                [0, 0, 0, 255]
            );
            let fill = sample_presented_pixel(
                &device,
                &queue,
                &mut renderer,
                wgpu::Color::BLACK,
                size,
                size / 2,
                size / 2,
            );
            assert!(fill[0] > 0 && fill[0] < 232 && fill[3] == 255);
            assert_eq!(renderer.hit_test(camera.world_center.to_array()), None);
            assert_eq!(renderer.stats().instance_count, 0);
            assert!(
                renderer
                    .set_marquee(&queue, Some([f64::NAN, 0.0, 1.0, 1.0]))
                    .is_err()
            );
            assert!(renderer.set_marquee(&queue, Some([1.0, 0.0, 0.0, 1.0])).is_err());
            assert!(renderer.marquee_visible());
            renderer.clear_marquee();
            assert!(!renderer.marquee_visible());
            assert_eq!(
                sample_presented_pixel(
                    &device,
                    &queue,
                    &mut renderer,
                    wgpu::Color::BLACK,
                    size,
                    border_x,
                    size / 2
                ),
                [0, 0, 0, 255]
            );
        }
    }
    Ok(())
}

#[test]
fn marquee_gpu_preserves_theme_and_zero_width_drag_after_camera_rebase() -> Result<(), String> {
    let (device, queue) = request_test_gpu().ok_or("GPU required for marquee regression")?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, LayoutMode::Canvas, 1);
    renderer.set_scene(&queue, &[]);
    let camera = Camera {
        world_center: glam::DVec2::new(-900_000_000.125, 900_000_000.25),
        log2_zoom: 8.0,
        viewport_px: glam::Vec2::splat(128.0),
        dpi_scale: 1.0,
    };
    let center = camera.world_center;
    renderer.set_marquee(
        &queue,
        Some([center.x, center.y - 0.125, center.x, center.y + 0.125]),
    )?;
    for offset in [0.0, 64.0, 0.0] {
        let moved = Camera {
            world_center: center + glam::DVec2::new(offset, 0.0),
            ..camera
        };
        renderer.update_camera_rebased(
            &queue,
            moved,
            CameraUniform::from_camera(moved, [0.0; 2], [128.0; 2]).with_selection_color([215, 197, 95]),
        );
    }
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::WHITE, 128, 64, 64),
        [215, 197, 95, 255]
    );
    renderer.set_layout(&queue, LayoutMode::Grid, 1);
    assert_eq!(
        sample_presented_pixel(&device, &queue, &mut renderer, wgpu::Color::WHITE, 128, 64, 64),
        [255; 4]
    );
    Ok(())
}
