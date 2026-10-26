use super::{RenderError, RenderInstance, SyntheticRenderer, mem};

impl SyntheticRenderer {
    /// A single native world-space rectangle, independent of residency and image picking.
    /// # Errors
    /// Non-finite, inverted or out-of-range bounds. The previous rectangle stays intact on error.
    pub fn set_marquee(&mut self, queue: &wgpu::Queue, bounds: Option<[f64; 4]>) -> Result<(), RenderError> {
        if bounds.is_some_and(|b| {
            b.iter().any(|v| !v.is_finite() || v.abs() > 1.0e15) || b[0] > b[2] || b[1] > b[3]
        }) {
            return Err(RenderError::InvalidMarquee);
        }
        if self.marquee_bounds != bounds {
            self.marquee_bounds = bounds;
            self.rebuild_marquee(queue);
        }
        Ok(())
    }

    pub const fn clear_marquee(&mut self) {
        self.marquee_bounds = None;
    }

    #[must_use]
    pub const fn marquee_visible(&self) -> bool {
        self.marquee_bounds.is_some()
    }

    pub(super) fn rebuild_marquee(&mut self, queue: &wgpu::Queue) {
        let Some(b) = self.marquee_bounds else {
            return;
        };
        let instance = RenderInstance {
            rect: [
                (b[0] - self.render_origin[0]) as f32,
                (b[1] - self.render_origin[1]) as f32,
                (b[2] - b[0]) as f32,
                (b[3] - b[1]) as f32,
            ],
            color: [1.0; 4],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            texture_info: [0, 1024],
            crop_rect: [0.0, 0.0, 1.0, 1.0],
            geometry_info: [0.0, 1.0, 1.0, 0.0],
        };
        queue.write_buffer(&self.marquee_buffer, 0, bytemuck::bytes_of(&instance));
        self.stats.upload_bytes = self
            .stats
            .upload_bytes
            .saturating_add(mem::size_of::<RenderInstance>() as u64);
    }
}
