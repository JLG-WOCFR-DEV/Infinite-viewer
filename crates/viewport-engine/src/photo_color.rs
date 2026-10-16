//! Photo adjustments shared by native export and the renderer's linear-light shader.

#[must_use]
pub const fn valid_photo_color(color: [i16; 3]) -> bool {
    color[0] >= -4_000
        && color[0] <= 4_000
        && color[1] >= 0
        && color[1] <= 2_000
        && color[2] >= 0
        && color[2] <= 2_000
}
#[must_use]
pub fn photo_color_uniform(color: [i16; 3]) -> [f32; 4] {
    [
        (f32::from(color[0]) / 1_000.0).exp2(),
        f32::from(color[1]) / 1_000.0,
        f32::from(color[2]) / 1_000.0,
        1.0,
    ]
}
#[must_use]
pub fn srgb_channel_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
#[must_use]
pub fn linear_channel_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055_f32.mul_add(value.powf(1.0 / 2.4), -0.055)
    }
}
#[must_use]
pub fn adjust_photo_linear(rgb: [f32; 3], color: [i16; 3]) -> [f32; 3] {
    let uniform = photo_color_uniform(color);
    let exposed = rgb.map(|channel| {
        channel
            .mul_add(uniform[0], -0.18)
            .mul_add(uniform[1], 0.18)
            .max(0.0)
    });
    let luma = exposed[0].mul_add(0.2126, exposed[1].mul_add(0.7152, exposed[2] * 0.0722));
    exposed.map(|channel| (channel - luma).mul_add(uniform[2], luma).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjustments_use_linear_exposure_and_keep_neutral_and_grayscale() {
        for value in adjust_photo_linear([0.18; 3], [0, 1_000, 1_000]) {
            assert!((value - 0.18).abs() < 0.000_01);
        }
        for value in adjust_photo_linear([0.18; 3], [1_000, 1_000, 1_000]) {
            assert!((value - 0.36).abs() < 0.000_01);
        }
        let gray = adjust_photo_linear([0.6, 0.2, 0.1], [0, 1_000, 0]);
        assert!((gray[0] - gray[1]).abs() < 0.000_01);
        assert!((gray[1] - gray[2]).abs() < 0.000_01);
        assert!(!valid_photo_color([4_001, 1_000, 1_000]));
        assert!(!valid_photo_color([0, -1, 1_000]));
        assert!(valid_photo_color([-4_000, 0, 2_000]));
    }
}
