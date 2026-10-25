//! Surface negotiation and geometry, without a window or GPU.

use viewport_surface::wgpu::{
    CompositeAlphaMode, SurfaceCapabilities, SurfaceColorSpace, SurfaceColorSpaces,
    SurfaceFormatCapabilities, TextureFormat, TextureUsages,
};
use viewport_surface::{DisplayHeadroom, LogicalRect, MAX_DEVICE_EDGE, device_px, negotiate, shader_mode};

fn capabilities(formats: &[(TextureFormat, SurfaceColorSpaces)]) -> SurfaceCapabilities {
    SurfaceCapabilities {
        formats: formats.iter().map(|(format, _)| *format).collect(),
        format_capabilities: formats
            .iter()
            .map(|(format, color_spaces)| SurfaceFormatCapabilities {
                format: *format,
                color_spaces: *color_spaces,
            })
            .collect(),
        alpha_modes: vec![CompositeAlphaMode::Opaque, CompositeAlphaMode::PostMultiplied],
        usages: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        ..SurfaceCapabilities::default()
    }
}

#[test]
fn metal_edr_surface_gets_linear_extended_srgb_on_f16() {
    let metal = capabilities(&[
        (TextureFormat::Bgra8Unorm, SurfaceColorSpaces::SRGB),
        (
            TextureFormat::Rgba16Float,
            SurfaceColorSpaces::SRGB
                | SurfaceColorSpaces::EXTENDED_SRGB_LINEAR
                | SurfaceColorSpaces::EXTENDED_DISPLAY_P3
                | SurfaceColorSpaces::BT2100_PQ,
        ),
    ]);
    let choice = negotiate(&metal);
    assert_eq!(choice.format, TextureFormat::Rgba16Float);
    assert_eq!(choice.color_space, SurfaceColorSpace::ExtendedSrgbLinear);
    assert!(choice.is_hdr());
    assert_eq!(choice.alpha_mode, CompositeAlphaMode::Opaque);
    assert!(choice.copy_src);
    assert!(choice.usages().contains(TextureUsages::COPY_SRC));
}

#[test]
fn f16_preference_order_is_respected() {
    let p3_only = capabilities(&[(
        TextureFormat::Rgba16Float,
        SurfaceColorSpaces::EXTENDED_DISPLAY_P3,
    )]);
    assert_eq!(
        negotiate(&p3_only).color_space,
        SurfaceColorSpace::ExtendedDisplayP3
    );
    let f16_pq = capabilities(&[(TextureFormat::Rgba16Float, SurfaceColorSpaces::BT2100_PQ)]);
    let choice = negotiate(&f16_pq);
    assert_eq!(
        (choice.format, choice.color_space),
        (TextureFormat::Rgba16Float, SurfaceColorSpace::Bt2100Pq)
    );
}

#[test]
fn ten_bit_pq_is_the_hdr_fallback_without_f16() {
    let wayland = capabilities(&[
        (TextureFormat::Bgra8UnormSrgb, SurfaceColorSpaces::SRGB),
        (
            TextureFormat::Rgb10a2Unorm,
            SurfaceColorSpaces::SRGB | SurfaceColorSpaces::BT2100_PQ,
        ),
        (TextureFormat::Rgba16Float, SurfaceColorSpaces::SRGB),
    ]);
    let choice = negotiate(&wayland);
    assert_eq!(
        (choice.format, choice.color_space),
        (TextureFormat::Rgb10a2Unorm, SurfaceColorSpace::Bt2100Pq)
    );
}

#[test]
fn sdr_fallback_avoids_srgb_encoded_formats() {
    let sdr = capabilities(&[
        (TextureFormat::Bgra8UnormSrgb, SurfaceColorSpaces::SRGB),
        (TextureFormat::Rgba8Unorm, SurfaceColorSpaces::SRGB),
    ]);
    let choice = negotiate(&sdr);
    assert_eq!(
        (choice.format, choice.color_space),
        (TextureFormat::Rgba8Unorm, SurfaceColorSpace::Srgb)
    );
    assert!(!choice.is_hdr());

    let nothing = SurfaceCapabilities {
        alpha_modes: Vec::new(),
        ..SurfaceCapabilities::default()
    };
    let choice = negotiate(&nothing);
    assert_eq!(choice.format, TextureFormat::Bgra8Unorm);
    assert_eq!(choice.alpha_mode, CompositeAlphaMode::Auto);
    assert!(!choice.copy_src);
    assert_eq!(choice.usages(), TextureUsages::RENDER_ATTACHMENT);
}

#[test]
fn alpha_mode_falls_back_to_the_first_advertised() {
    let inherit_only = SurfaceCapabilities {
        alpha_modes: vec![CompositeAlphaMode::Inherit],
        ..capabilities(&[(TextureFormat::Bgra8Unorm, SurfaceColorSpaces::SRGB)])
    };
    assert_eq!(negotiate(&inherit_only).alpha_mode, CompositeAlphaMode::Inherit);
}

#[test]
fn shader_modes_match_the_pattern_encodings() {
    assert_eq!(shader_mode(SurfaceColorSpace::ExtendedSrgbLinear), 0);
    assert_eq!(shader_mode(SurfaceColorSpace::ExtendedSrgb), 1);
    assert_eq!(shader_mode(SurfaceColorSpace::ExtendedDisplayP3), 2);
    assert_eq!(shader_mode(SurfaceColorSpace::Bt2100Pq), 3);
    assert_eq!(shader_mode(SurfaceColorSpace::Srgb), 4);
    assert_eq!(shader_mode(SurfaceColorSpace::DisplayP3), 5);
}

#[test]
fn device_pixels_round_and_stay_in_range() {
    assert_eq!(device_px(100.0, 2.0), 200);
    assert_eq!(device_px(100.4, 1.0), 100);
    assert_eq!(device_px(100.5, 1.0), 101);
    assert_eq!(device_px(0.0, 2.0), 1);
    assert_eq!(device_px(-50.0, 1.0), 1);
    assert_eq!(device_px(f32::NAN, 2.0), 1);
    assert_eq!(device_px(f32::INFINITY, 2.0), 1);
    assert_eq!(device_px(1.0e6, 2.0), MAX_DEVICE_EDGE);
    let rect = LogicalRect::new(220.0, 40.0, 980.5, 716.25);
    assert_eq!(rect.device_size(2.0), [1961, 1433]);
    assert_eq!(rect.center(), (710.25, 398.125));
}

#[test]
fn effective_headroom_is_at_least_one() {
    let headroom = |value| DisplayHeadroom {
        tone_map_headroom: value,
        ..DisplayHeadroom::default()
    };
    assert!((headroom(None).effective() - 1.0).abs() < f32::EPSILON);
    assert!((headroom(Some(0.5)).effective() - 1.0).abs() < f32::EPSILON);
    assert!((headroom(Some(f32::NAN)).effective() - 1.0).abs() < f32::EPSILON);
    assert!((headroom(Some(3.5)).effective() - 3.5).abs() < f32::EPSILON);
}
