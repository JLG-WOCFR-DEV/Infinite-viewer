/// Map a displayed photo point back to the oriented source texture. Keep this inverse
/// geometry consistent with the renderer, including crop, straighten and quarter turns.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "Validated normalized f64 coordinates are converted to the GPU's f32 UV representation"
)]
pub fn photo_source_uv(
    local: [f64; 2],
    crop: [f32; 4],
    crop_editing: bool,
    quarter_turns: u8,
    straighten_degrees: f32,
    oriented_aspect: f64,
) -> Option<[f32; 2]> {
    if local
        .iter()
        .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
    {
        return None;
    }
    let display = if crop_editing {
        local
    } else {
        [
            local[0].mul_add(f64::from(crop[2]), f64::from(crop[0])),
            local[1].mul_add(f64::from(crop[3]), f64::from(crop[1])),
        ]
    };
    let aspect = oriented_aspect.clamp(0.1, 10.0);
    let [x, y] = [(display[0] - 0.5) * aspect, display[1] - 0.5];
    let angle = -f64::from(straighten_degrees).to_radians();
    let (sine, cosine) = angle.sin_cos();
    let point = [
        sine.mul_add(-y, cosine * x) / aspect + 0.5,
        cosine.mul_add(y, sine * x) + 0.5,
    ];
    let source = match quarter_turns % 4 {
        1 => [point[1], 1.0 - point[0]],
        2 => [1.0 - point[0], 1.0 - point[1]],
        3 => [1.0 - point[1], point[0]],
        _ => point,
    };
    source
        .iter()
        .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
        .then_some([source[0] as f32, source[1] as f32])
}

#[cfg(test)]
mod tests {
    use super::photo_source_uv;

    #[test]
    fn sampling_tracks_crop_and_all_quarter_turns() {
        let crop = [0.25, 0.125, 0.5, 0.5];
        for (turn, expected) in [
            (0, [0.25, 0.125]),
            (1, [0.125, 0.75]),
            (2, [0.75, 0.875]),
            (3, [0.875, 0.25]),
        ] {
            assert_eq!(
                photo_source_uv([0.0, 0.0], crop, false, turn, 0.0, 2.0),
                Some(expected)
            );
        }
        assert_eq!(
            photo_source_uv([0.0, 0.0], crop, true, 0, 0.0, 2.0),
            Some([0.0, 0.0])
        );
    }

    #[test]
    fn sampling_rejects_outside_and_straightened_empty_corners() {
        let full = [0.0, 0.0, 1.0, 1.0];
        assert_eq!(photo_source_uv([-0.1, 0.5], full, false, 0, 0.0, 1.0), None);
        assert_eq!(photo_source_uv([f64::NAN, 0.5], full, false, 0, 0.0, 1.0), None);
        assert_eq!(photo_source_uv([0.0, 0.0], full, false, 0, 15.0, 2.0), None);
        assert_eq!(
            photo_source_uv([0.5, 0.5], full, false, 3, 15.0, 2.0),
            Some([0.5, 0.5])
        );
    }
}
