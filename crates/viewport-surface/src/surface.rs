use std::time::Instant;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use serde::Serialize;
use thiserror::Error;

use crate::frames::{FrameRecord, NativeSyncInfo, PresentMode};
use crate::geometry::LogicalRect;
use crate::negotiation::{DisplayHeadroom, SurfaceChoice, negotiate};
use crate::platform::NativeLayer;
use crate::wgpu;

/// Why the viewport layer could not be created.
#[derive(Debug, Error)]
pub enum SurfaceError {
    /// The platform has no native layer below the window (X11, unsupported OS). The viewport falls back to
    /// rendering inside GPUI in SDR.
    #[error("no native viewport layer on this platform: {0}")]
    Unsupported(String),
    #[error("native layer: {0}")]
    Platform(String),
    #[error("wgpu surface: {0}")]
    CreateSurface(String),
    #[error("no compatible GPU adapter: {0}")]
    Adapter(String),
    #[error("GPU device: {0}")]
    Device(String),
}

/// Why a GPU readback produced no snapshot.
#[derive(Debug, Error)]
pub enum ReadbackError {
    #[error("poll: {0}")]
    Poll(#[from] wgpu::PollError),
    #[error("map: {0}")]
    Map(#[from] wgpu::MapRangeError),
    #[error("readback size does not fit in memory: {0}")]
    Size(#[from] std::num::TryFromIntError),
    #[error("readback row {0} is out of range")]
    RowOutOfRange(usize),
}

/// What a draw callback renders into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameTarget {
    pub format: wgpu::TextureFormat,
    pub color_space: wgpu::SurfaceColorSpace,
    pub width: u32,
    pub height: u32,
    /// Display headroom for the output encoding, at least 1.0.
    pub headroom: f32,
}

/// Static description of the negotiated surface, for reports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SurfaceReport {
    pub adapter: String,
    pub backend: String,
    pub format: String,
    pub color_space: String,
    pub is_hdr: bool,
    pub alpha_mode: String,
    pub present_mode: String,
    pub copy_src_supported: bool,
    /// Every format the surface advertised, with its colour spaces.
    pub format_capabilities: Vec<(String, String)>,
}

/// RGBA f16 pixels read back from the GPU.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<half::f16>,
}

impl Snapshot {
    /// RGB at `(x, y)`, clamped inside the image; zero for an empty snapshot.
    #[must_use]
    pub fn rgb(&self, x: u32, y: u32) -> [f32; 3] {
        let (x, y) = (
            x.min(self.width.saturating_sub(1)),
            y.min(self.height.saturating_sub(1)),
        );
        let index = (usize::try_from(y).unwrap_or(0) * usize::try_from(self.width).unwrap_or(0)
            + usize::try_from(x).unwrap_or(0))
            * 4;
        self.rgba.get(index..index + 3).map_or([0.0; 3], |rgb| {
            [rgb[0].to_f32(), rgb[1].to_f32(), rgb[2].to_f32()]
        })
    }
}

/// Draws one frame: device, queue, encoder, the target view and its description.
pub trait DrawFrame:
    FnOnce(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::TextureView, FrameTarget)
{
}

impl<F> DrawFrame for F where
    F: FnOnce(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::TextureView, FrameTarget)
{
}

/// The engine-owned viewport layer: a wgpu 30 surface on a native layer composited below the GPUI window.
///
/// Main thread only. Field order matters: the surface is dropped before the native layer it renders into.
pub struct ViewportSurface {
    surface: wgpu::Surface<'static>,
    native: NativeLayer,
    _instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    choice: SurfaceChoice,
    report: SurfaceReport,
    headroom: DisplayHeadroom,
    started: Instant,
    frame: u32,
    geometry: Option<(LogicalRect, f32)>,
    needs_retry: bool,
}

impl ViewportSurface {
    /// Creates the native layer below `window`, a GPU device and a negotiated surface.
    ///
    /// # Errors
    ///
    /// Returns [`SurfaceError::Unsupported`] where no native layer exists (the caller renders in SDR inside
    /// GPUI), or another [`SurfaceError`] when the platform or GPU refuses.
    pub fn create(window: &(impl HasWindowHandle + HasDisplayHandle)) -> Result<Self, SurfaceError> {
        let native = NativeLayer::create(window)?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = create_surface(&instance, &native)?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|error| SurfaceError::Adapter(error.to_string()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("viewport-surface"),
            ..wgpu::DeviceDescriptor::default()
        }))
        .map_err(|error| SurfaceError::Device(error.to_string()))?;

        let capabilities = surface.get_capabilities(&adapter);
        let choice = negotiate(&capabilities);
        let config = wgpu::SurfaceConfiguration {
            usage: choice.usages(),
            format: choice.format,
            color_space: choice.color_space,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: choice.alpha_mode,
            view_formats: Vec::new(),
        };
        let info = adapter.get_info();
        let report = SurfaceReport {
            adapter: info.name,
            backend: format!("{:?}", info.backend),
            format: format!("{:?}", choice.format),
            color_space: format!("{:?}", choice.color_space),
            is_hdr: choice.is_hdr(),
            alpha_mode: format!("{:?}", choice.alpha_mode),
            present_mode: "Fifo".to_owned(),
            copy_src_supported: choice.copy_src,
            format_capabilities: capabilities
                .format_capabilities
                .iter()
                .map(|entry| (format!("{:?}", entry.format), format!("{:?}", entry.color_spaces)))
                .collect(),
        };
        tracing::info!(
            format = %report.format,
            color_space = %report.color_space,
            hdr = report.is_hdr,
            adapter = %report.adapter,
            "viewport surface negotiated"
        );
        let mut viewport = Self {
            surface,
            native,
            _instance: instance,
            adapter,
            device,
            queue,
            config,
            choice,
            report,
            headroom: DisplayHeadroom::default(),
            started: Instant::now(),
            frame: 0,
            geometry: None,
            needs_retry: false,
        };
        viewport.refresh_headroom();
        Ok(viewport)
    }

    #[must_use]
    pub const fn device(&self) -> &wgpu::Device {
        &self.device
    }

    #[must_use]
    pub const fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    #[must_use]
    pub const fn report(&self) -> &SurfaceReport {
        &self.report
    }

    #[must_use]
    pub const fn choice(&self) -> SurfaceChoice {
        self.choice
    }

    #[must_use]
    pub const fn headroom(&self) -> DisplayHeadroom {
        self.headroom
    }

    #[must_use]
    pub const fn native(&self) -> &NativeLayer {
        &self.native
    }

    /// The last present failed (occluded window, lost surface); present again on the next opportunity.
    #[must_use]
    pub const fn needs_retry(&self) -> bool {
        self.needs_retry
    }

    /// Current laid-out geometry, if any frame has been synchronised.
    #[must_use]
    pub const fn geometry(&self) -> Option<(LogicalRect, f32)> {
        self.geometry
    }

    /// Re-reads the display headroom (display change, brightness, ambient light). Returns true when it changed.
    pub fn refresh_headroom(&mut self) -> bool {
        let fresh = DisplayHeadroom::from_info(&self.surface.display_hdr_info(&self.adapter));
        let changed = fresh.tone_map_headroom != self.headroom.tone_map_headroom
            || fresh.potential != self.headroom.potential;
        self.headroom = fresh;
        changed
    }

    /// Transactional present, called from GPUI's paint of the viewport element on the main thread: moves the
    /// layer to `rect`, resizes the swap chain and presents in the same compositor commit as the chrome where the
    /// platform allows it. Presents only when the geometry changed or `force` is set.
    pub fn present_transactional(
        &mut self,
        rect: LogicalRect,
        scale: f32,
        force: bool,
        draw: impl DrawFrame,
    ) -> FrameRecord {
        let started = Instant::now();
        let expected = rect.device_size(scale);
        let changed = self.geometry != Some((rect, scale));
        self.native.set_transactional(true);
        let native = self.native.sync_frame(rect, scale);
        let reconfigured = self.config.width != expected[0] || self.config.height != expected[1];
        if reconfigured {
            self.config.width = expected[0];
            self.config.height = expected[1];
            self.surface.configure(&self.device, &self.config);
            self.native.after_present();
        }
        let presented = (changed || force || reconfigured) && self.render_and_present(draw, None).is_some();
        if changed || force || reconfigured {
            self.needs_retry = !presented;
        }
        self.geometry = Some((rect, scale));
        self.record(
            PresentMode::Transactional,
            rect,
            scale,
            expected,
            reconfigured,
            presented,
            started,
            native,
        )
    }

    /// Asynchronous present at the current geometry, at the engine's cadence and without a GPUI frame. Used for
    /// content changes (camera, animation).
    pub fn present_async(&mut self, draw: impl DrawFrame) -> FrameRecord {
        let started = Instant::now();
        self.native.set_transactional(false);
        let presented = self.render_and_present(draw, None).is_some();
        self.needs_retry = !presented;
        let (rect, scale) = self.geometry.unwrap_or_default();
        let size = [self.config.width, self.config.height];
        self.record(
            PresentMode::Asynchronous,
            rect,
            scale,
            size,
            false,
            presented,
            started,
            NativeSyncInfo::default(),
        )
    }

    /// Presents one frame and copies the surface texture back before presenting. `None` when the surface does
    /// not allow copies, is not `Rgba16Float`, or no texture could be acquired.
    pub fn present_and_read_back(&mut self, draw: impl DrawFrame) -> Option<Snapshot> {
        if !self.choice.copy_src || self.choice.format != wgpu::TextureFormat::Rgba16Float {
            return None;
        }
        let mut snapshot = None;
        self.render_and_present(draw, Some(&mut snapshot))?;
        snapshot
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "a private constructor for the public record, called from two places"
    )]
    fn record(
        &self,
        mode: PresentMode,
        logical: LogicalRect,
        scale: f32,
        expected_px: [u32; 2],
        reconfigured: bool,
        presented: bool,
        started: Instant,
        native: NativeSyncInfo,
    ) -> FrameRecord {
        FrameRecord {
            t_us: u64::try_from(self.started.elapsed().as_micros()).unwrap_or(u64::MAX),
            frame: self.frame,
            mode,
            logical,
            scale,
            expected_px,
            drawable_px: [self.config.width, self.config.height],
            reconfigured,
            presented,
            sync_us: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            native,
            headroom: self.headroom.tone_map_headroom,
        }
    }

    fn target(&self, width: u32, height: u32) -> FrameTarget {
        FrameTarget {
            format: self.config.format,
            color_space: self.config.color_space,
            width,
            height,
            headroom: self.headroom.effective(),
        }
    }

    fn render_and_present(
        &mut self,
        draw: impl DrawFrame,
        readback: Option<&mut Option<Snapshot>>,
    ) -> Option<()> {
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return None;
            }
            other => {
                tracing::debug!(?other, "no viewport drawable this frame");
                return None;
            }
        };
        let (width, height) = (texture.texture.width(), texture.texture.height());
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        draw(
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            self.target(width, height),
        );
        let staging = readback
            .is_some()
            .then(|| copy_to_buffer(&self.device, &mut encoder, &texture.texture));
        self.queue.submit([encoder.finish()]);
        if let (Some(slot), Some(staging)) = (readback, staging) {
            match read_staging(&self.device, &staging, width, height) {
                Ok(snapshot) => *slot = Some(snapshot),
                Err(error) => tracing::warn!(%error, "viewport readback failed"),
            }
        }
        self.queue.present(texture);
        self.native.after_present();
        self.frame = self.frame.wrapping_add(1);
        Some(())
    }
}

#[allow(
    unsafe_code,
    reason = "wgpu needs a raw target for a layer it does not own; the layer outlives the surface"
)]
fn create_surface(
    instance: &wgpu::Instance,
    native: &NativeLayer,
) -> Result<wgpu::Surface<'static>, SurfaceError> {
    let target = native.surface_target()?;
    // SAFETY: `ViewportSurface` drops `surface` before `native` (field order), and the native layer keeps the
    // CAMetalLayer, DComp visual or wl_surface alive for its whole lifetime.
    unsafe { instance.create_surface_unsafe(target) }
        .map_err(|error| SurfaceError::CreateSurface(error.to_string()))
}

/// A texture copy waiting to be mapped.
pub struct Staging {
    buffer: wgpu::Buffer,
    bytes_per_row: u32,
}

/// Records a copy of an `Rgba16Float` texture into a mappable buffer.
pub fn copy_to_buffer(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
) -> Staging {
    let bytes_per_row = (texture.width() * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("viewport readback"),
        size: u64::from(bytes_per_row) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    Staging {
        buffer,
        bytes_per_row,
    }
}

/// Maps a submitted copy and unpacks it into tightly packed RGBA f16.
///
/// # Errors
///
/// Fails when the device cannot be polled, the buffer cannot be mapped, or it is shorter than the image.
pub fn read_staging(
    device: &wgpu::Device,
    staging: &Staging,
    width: u32,
    height: u32,
) -> Result<Snapshot, ReadbackError> {
    let slice = staging.buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let data = slice.get_mapped_range()?;
    let row_bytes = usize::try_from(width)? * 8;
    let stride = usize::try_from(staging.bytes_per_row)?;
    let rows = usize::try_from(height)?;
    let mut rgba = Vec::with_capacity(row_bytes / 2 * rows);
    for row in 0..rows {
        let start = row * stride;
        let bytes = data
            .get(start..start + row_bytes)
            .ok_or(ReadbackError::RowOutOfRange(row))?;
        rgba.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| half::f16::from_le_bytes([pair[0], pair[1]])),
        );
    }
    drop(data);
    staging.buffer.unmap();
    Ok(Snapshot { width, height, rgba })
}
