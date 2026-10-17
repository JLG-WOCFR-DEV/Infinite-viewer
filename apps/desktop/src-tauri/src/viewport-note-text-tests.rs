use super::*;
use crate::viewport_note_plan::{
    self,
    tests::{camera, context, note},
};
use board_text::{TextError, TextTile};
use renderer_wgpu::CameraUniform;
use std::time::Duration;

fn plan() -> Result<Plan, String> {
    viewport_note_plan::plan(
        context(),
        camera(),
        false,
        &[note(7, [-160.0, -90.0, 320.0, 180.0])],
        &HashMap::from([(7, Content::new("Bonjour — été"))]),
    )
}
fn completion(tile: &Tile, generation: u64) -> TextCompletion {
    TextCompletion {
        generation,
        key: tile.gpu.key,
        result: Ok(TextTile {
            key: tile.gpu.key,
            size_px: tile.gpu.size_px,
            rgba: vec![0; usize::from(tile.gpu.size_px[0]) * usize::from(tile.gpu.size_px[1]) * 4],
            missing_glyphs: 0,
            layout_lines: 1,
        }),
    }
}
#[test]
fn obsolete_generations_removed_tiles_and_malformed_results_never_become_pending_pixels() -> Result<(), String>
{
    let plan = plan()?;
    let tile = plan.tiles.first().ok_or("tile required")?.clone();
    let mut state = NoteText {
        scope: plan.scope,
        generation: 4,
        desired: HashSet::from([tile.gpu.key]),
        inflight: HashSet::from([tile.gpu.key]),
        tiles: plan.tiles,
        ..NoteText::default()
    };
    state.accept(completion(&tile, 3));
    assert!(state.held.is_none());
    assert_eq!(state.inflight.len(), 1);
    state.desired.clear();
    state.accept(completion(&tile, 4));
    assert!(state.held.is_none());
    assert!(state.inflight.is_empty());
    state.desired.insert(tile.gpu.key);
    let mut bad = completion(&tile, 4);
    if let Ok(result) = &mut bad.result {
        result.key = 0;
    }
    state.accept(bad);
    assert!(state.held.is_none());
    assert!(state.failed.contains(&tile.gpu.key));
    state.failed.clear();
    state.accept(completion(&tile, 4));
    assert!(state.held.is_some());
    assert_eq!(state.notice(), Notice::Clear);
    Ok(())
}
#[test]
fn failures_are_recorded_once_and_notices_are_scoped_even_when_the_kind_is_unchanged() -> Result<(), String> {
    let plan = plan()?;
    let tile = plan.tiles.first().ok_or("tile required")?.clone();
    let mut state = NoteText {
        scope: plan.scope,
        generation: 1,
        desired: HashSet::from([tile.gpu.key]),
        tiles: plan.tiles,
        ..NoteText::default()
    };
    assert_eq!(state.take_notice(), Some(Notice::Clear));
    assert_eq!(state.take_notice(), None);
    state.scope += 1;
    assert_eq!(state.take_notice(), Some(Notice::Clear));
    state.accept(TextCompletion {
        generation: 1,
        key: tile.gpu.key,
        result: Err(TextError::RasterUnavailable),
    });
    assert_eq!(state.notice(), Notice::Unavailable);
    assert_eq!(state.failed.len(), 1);
    assert!(state.held.is_none());
    assert_eq!(state.take_notice(), Some(Notice::Unavailable));
    assert_eq!(state.take_notice(), None);
    let snapshot = NoticeSnapshot {
        board_id: Some(context().id),
        revision: Some(7),
        notice: Notice::Reduced,
    };
    let value = serde_json::to_value(snapshot).map_err(|e| e.to_string())?;
    assert_eq!(
        value,
        serde_json::json!({"boardId":context().id,"revision":7,"notice":"reduced"})
    );
    Ok(())
}

fn gpu(runtime: &tokio::runtime::Runtime) -> Result<(wgpu::Device, wgpu::Queue), Box<dyn std::error::Error>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = runtime.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))?;
    Ok(runtime.block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("native note text integration"),
        required_features: wgpu::Features::empty(),
        required_limits: adapter.limits(),
        experimental_features: wgpu::ExperimentalFeatures::default(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))?)
}
#[test]
fn asynchronous_worker_host_and_gpu_draw_real_text_then_remain_idle() -> Result<(), Box<dyn std::error::Error>>
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (device, queue) = gpu(&runtime)?;
    let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, 1);
    renderer.set_layout(&queue, viewport_engine::LayoutMode::Canvas, 1);
    renderer.set_board_scene(
        &queue,
        &[note(7, [-160.0, -90.0, 320.0, 180.0])],
        &[(7, renderer_wgpu::BoardVisualKind::Note)],
    )?;
    renderer.update_camera_rebased(
        &queue,
        camera(),
        CameraUniform::from_camera(camera(), [0.0; 2], [512.0; 2]),
    );
    let mut state = NoteText::default();
    let notify = Arc::new(tokio::sync::Notify::new());
    state.reconcile(plan()?, &mut renderer, &queue)?;
    let desired = state.tiles.len();
    assert!(desired > 0);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while state.snapshot(&renderer)["readyTiles"] != desired {
        assert!(std::time::Instant::now() < deadline, "text integration deadline");
        state.pump(&renderer, &notify);
        if !state.poll() {
            runtime
                .block_on(async { tokio::time::timeout(Duration::from_secs(5), notify.notified()).await })?;
        }
        renderer.begin_upload_frame();
        state.upload_one(&mut renderer, &device, &queue);
        renderer.process_preview_uploads_in_frame(&queue);
        state.upload_one(&mut renderer, &device, &queue);
        assert!(renderer.upload_budget_snapshot().used_uploads <= 2);
        assert!(state.inflight.len() <= MAX_BATCH_TILES);
    }
    assert_eq!(state.notice(), Notice::Clear);
    assert!(
        visible_ink(&device, &queue, &mut renderer)? > 30,
        "real glyphs must reach the frame"
    );
    let generation = state.generation;
    let uploaded = renderer.stats().upload_bytes;
    for _ in 0..10 {
        state.reconcile(plan()?, &mut renderer, &queue)?;
        state.pump(&renderer, &notify);
        assert!(!state.poll());
    }
    assert_eq!(generation, state.generation);
    assert_eq!(uploaded, renderer.stats().upload_bytes);
    let next = viewport_note_plan::plan(
        crate::viewport_board_runtime::BoardContext {
            revision: 2,
            ..context()
        },
        camera(),
        false,
        &[],
        &HashMap::new(),
    )?;
    state.reconcile(next, &mut renderer, &queue)?;
    assert_eq!(state.snapshot(&renderer)["desiredTiles"], 0);
    assert_eq!(visible_ink(&device, &queue, &mut renderer)?, 0);
    Ok(())
}
fn visible_ink(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut SyntheticRenderer,
) -> Result<usize, Box<dyn std::error::Error>> {
    let extent = wgpu::Extent3d {
        width: 512,
        height: 512,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("note text integration readback"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 512 * 512 * 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    renderer.encode(
        &mut encoder,
        &target.create_view(&wgpu::TextureViewDescriptor::default()),
        wgpu::Color::BLACK,
        [0, 0, 512, 512],
        false,
    );
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(2048),
                rows_per_image: Some(512),
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
        let _ = send.send(result);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(Duration::from_secs(5)),
    })?;
    receive.recv_timeout(Duration::from_secs(5))??;
    let bytes = buffer.slice(..).get_mapped_range();
    let mut count = 0;
    for y in 178..230 {
        for x in 108..400 {
            if bytes[(y * 512 + x) * 4] > 180 {
                count += 1;
            }
        }
    }
    drop(bytes);
    buffer.unmap();
    Ok(count)
}
