//! The image pass on the real GPU, rendered offscreen and read back, against CPU references: the conformance
//! charts of phase 2 at criterion 3's thresholds, the BT.2390 curve of `color-core`, and the gain map reference of
//! `decoded-image`. Each test passes vacuously only when the machine has no GPU adapter at all, and says so.

#![recursion_limit = "256"]

use std::error::Error;
use std::sync::Arc;

use atlas_color_core::eetf::{Bt2390Eetf, soft_clip};
use atlas_color_core::matrix::{Rgb, mul_vec};
use atlas_color_core::primaries::{Primaries, conversion};
use atlas_color_core::transfer::{REFERENCE_WHITE_NITS, pq_inverse_eotf, srgb_oetf};
use decoded_image::{
    AssumedColor, ColorSignal, DecodedImage, GainMap, GainMapChannel, GainMapMetadata, SourceEncoding, f16,
};
use v2_conformance::fixtures;
use v2_conformance::measure::{WorkingImage, measure};
use v2_conformance::reference;
use viewport_renderer::{ImagePass, Limits, prepare};
use viewport_surface::{Snapshot, wgpu};

type TestResult = Result<(), Box<dyn Error>>;

const LINEAR: wgpu::SurfaceColorSpace = wgpu::SurfaceColorSpace::ExtendedSrgbLinear;
/// The brightest value of the highlight ramp, in times reference white.
const PEAK: f32 = 8.0;
const NO_LIMIT: Limits = Limits {
    max_pixels: u64::MAX,
    max_edge: 16_384,
};

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let found = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok();
    if found.is_none() {
        eprintln!("skipped: no GPU adapter on this machine");
    }
    found
}

/// An opaque working-space image of `pixels`, declared with `peak` times reference white.
fn image(width: u32, height: u32, pixels: &[[f32; 4]], peak: f32) -> Result<DecodedImage, Box<dyn Error>> {
    let samples: Vec<f16> = pixels.iter().flatten().copied().map(f16::from_f32).collect();
    let source = SourceEncoding::new(
        "test",
        16,
        true,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    Ok(DecodedImage::new(
        width,
        height,
        samples,
        source,
        DecodedImage::working_description(peak)?,
        None,
    )?)
}

/// `image` drawn at its own size, so that each output pixel is one texel, for a display of `headroom`.
fn render(
    gpu: &(wgpu::Device, wgpu::Queue),
    image: &DecodedImage,
    color_space: wgpu::SurfaceColorSpace,
    headroom: f32,
) -> Result<Snapshot, Box<dyn Error>> {
    let (device, queue) = gpu;
    let mut pass = ImagePass::new(device, queue);
    pass.set_image(
        device,
        queue,
        &prepare(&Arc::new(image.clone()), headroom, NO_LIMIT)?,
    );
    Ok(pass.render_offscreen(
        device,
        queue,
        (image.width(), image.height()),
        color_space,
        headroom,
    )?)
}

fn rgb_at(snapshot: &Snapshot, x: u32, y: u32) -> Rgb {
    snapshot.rgb(x, y).map(f64::from)
}

fn close(actual: f64, expected: f64, relative: f64, absolute: f64) -> bool {
    (actual - expected).abs() <= absolute.max(expected.abs() * relative)
}

/// Every conformance chart of phase 2, decoded by the reference, drawn at 1:1 on a display with room for it, and
/// measured exactly as criterion 3 measures a decoder: the output pass adds no error above the thresholds.
#[test]
fn the_conformance_charts_keep_criterion_3_through_the_pass() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let to_working = conversion(Primaries::Srgb, Primaries::Rec2020);
    let mut hdr_charts = 0;
    for fixture in fixtures::all()? {
        let decoded = reference::decode(&fixture)?;
        #[allow(clippy::cast_possible_truncation, reason = "chart values are far inside f32")]
        let pixels: Vec<[f32; 4]> = decoded
            .pixels
            .iter()
            .map(|rgb| [rgb[0] as f32, rgb[1] as f32, rgb[2] as f32, 1.0])
            .collect();
        let peak = pixels
            .iter()
            .flat_map(|pixel| &pixel[..3])
            .copied()
            .fold(1.0_f32, f32::max);
        let source = image(decoded.width, decoded.height, &pixels, peak)?;
        // A display brighter than the chart: the pass must be the identity.
        let snapshot = render(&gpu, &source, LINEAR, peak * 1.5)?;
        let shown = WorkingImage {
            width: snapshot.width,
            height: snapshot.height,
            pixels: (0..snapshot.height)
                .flat_map(|y| (0..snapshot.width).map(move |x| (x, y)))
                .map(|(x, y)| mul_vec(&to_working, rgb_at(&snapshot, x, y)))
                .collect(),
        };
        let measured = measure(&fixture, &shown)?;
        assert!(
            measured.passes_delta_e2000,
            "{}: ΔE2000 max {} mean {}",
            fixture.id, measured.max_delta_e2000, measured.mean_delta_e2000
        );
        assert_ne!(
            measured.passes_luminance,
            Some(false),
            "{}: luminance error {:?}",
            fixture.id,
            measured.max_luminance_error
        );
        hdr_charts += usize::from(measured.passes_luminance.is_some());
    }
    assert!(
        hdr_charts >= 2,
        "PQ and HLG charts are measured in luminance: {hdr_charts}"
    );
    Ok(())
}

/// A grey ramp from 0 to 8 times reference white, on displays of several headrooms: each value is what
/// `color-core`'s BT.2390 reference gives, and nothing leaves above the display's peak.
#[test]
fn highlights_follow_the_bt2390_reference_and_never_exceed_the_display() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let ramp: Vec<[f32; 4]> = (0..256_u16)
        .map(|index| f32::from(index) / 255.0 * PEAK)
        .map(|value| [value, value, value, 1.0])
        .collect();
    let source = image(256, 1, &ramp, PEAK)?;
    for headroom in [1.0_f32, 2.0, 4.0, 8.0, 16.0] {
        let snapshot = render(&gpu, &source, LINEAR, headroom)?;
        let curve = Bt2390Eetf::new(
            f64::from(PEAK) * REFERENCE_WHITE_NITS,
            f64::from(headroom) * REFERENCE_WHITE_NITS,
        )
        .ok_or("peaks")?;
        let mut previous = 0.0;
        for (x, pixel) in (0..256_u32).zip(&ramp) {
            let shown = rgb_at(&snapshot, x, 0)[0];
            let nits = f64::from(f16::from_f32(pixel[0]).to_f32()) * REFERENCE_WHITE_NITS;
            let expected = curve.apply_nits(nits) / REFERENCE_WHITE_NITS;
            assert!(
                close(shown, expected, 0.01, 2e-3),
                "headroom {headroom}, {}: shown {shown}, reference {expected}",
                pixel[0]
            );
            assert!(
                shown <= f64::from(headroom) + 1e-3,
                "headroom {headroom}: {shown}"
            );
            assert!(
                shown + 1e-3 >= previous,
                "the curve never goes back: {previous} then {shown}"
            );
            previous = shown;
        }
    }
    Ok(())
}

/// A saturated highlight outside sRGB: in the extended space its largest Rec.2020 component lands on the display's
/// peak and the hue is kept (the channels shrink by one ratio); encoded for an SDR sRGB surface, no channel leaves
/// [0, 1].
#[test]
fn a_saturated_highlight_keeps_its_hue_and_fits_the_display() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let green = [0.2, 6.0, 0.4, 1.0];
    let source = image(4, 4, &[green; 16], 6.0)?;
    let to_srgb = conversion(Primaries::Rec2020, Primaries::Srgb);
    let straight = mul_vec(&to_srgb, [0.2, 6.0, 0.4]);

    let extended = rgb_at(&render(&gpu, &source, LINEAR, 2.0)?, 1, 1);
    let working = mul_vec(&conversion(Primaries::Srgb, Primaries::Rec2020), extended);
    let largest = working.iter().copied().fold(f64::MIN, f64::max);
    assert!(close(largest, 2.0, 0.0, 5e-3), "{working:?}");
    let ratio = extended[1] / straight[1];
    for channel in 0..3 {
        assert!(
            close(extended[channel], straight[channel] * ratio, 0.01, 2e-3),
            "{extended:?} against {straight:?}"
        );
    }

    let sdr = rgb_at(&render(&gpu, &source, wgpu::SurfaceColorSpace::Srgb, 1.0)?, 1, 1);
    assert!(sdr.iter().all(|channel| (0.0..=1.0).contains(channel)), "{sdr:?}");
    let expected_sdr =
        soft_clip(Primaries::Srgb, mul_vec(&to_srgb, [0.2 / 6.0, 1.0, 0.4 / 6.0])).map(srgb_oetf);
    for channel in 0..3 {
        assert!(
            close(sdr[channel], expected_sdr[channel], 0.01, 2e-3),
            "SDR soft_clip channel {channel}: {sdr:?} against {expected_sdr:?}"
        );
    }
    Ok(())
}

/// The encodings of the surface colour spaces, on reference white and a mid grey.
#[test]
fn the_frame_is_encoded_for_the_surface_colour_space() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let source = image(2, 1, &[[1.0, 1.0, 1.0, 1.0], [0.18, 0.18, 0.18, 1.0]], 1.0)?;
    let pq = render(&gpu, &source, wgpu::SurfaceColorSpace::Bt2100Pq, 4.0)?;
    assert!(close(
        rgb_at(&pq, 0, 0)[0],
        pq_inverse_eotf(REFERENCE_WHITE_NITS),
        0.0,
        2e-3
    ));
    assert!(close(
        rgb_at(&pq, 1, 0)[0],
        pq_inverse_eotf(0.18 * REFERENCE_WHITE_NITS),
        0.0,
        2e-3
    ));
    for color_space in [
        wgpu::SurfaceColorSpace::Srgb,
        wgpu::SurfaceColorSpace::ExtendedSrgb,
        wgpu::SurfaceColorSpace::ExtendedDisplayP3,
        wgpu::SurfaceColorSpace::DisplayP3,
    ] {
        let encoded = render(&gpu, &source, color_space, 2.0)?;
        // A grey is the same in every primaries, so only the transfer shows.
        assert!(
            close(rgb_at(&encoded, 0, 0)[1], 1.0, 0.0, 2e-3),
            "{color_space:?}"
        );
        assert!(
            close(rgb_at(&encoded, 1, 0)[1], srgb_oetf(0.18), 0.0, 2e-3),
            "{color_space:?}"
        );
    }
    Ok(())
}

/// An SDR base with a gain map: the pass shows what `decoded-image`'s CPU reference gives for the display's
/// headroom, so the same image is brighter on a brighter display.
#[test]
fn a_gain_map_follows_the_display_headroom() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (width, height) = (8_u32, 8_u32);
    let base: Vec<f16> = (0..width * height)
        .flat_map(|_| [0.4, 0.5, 0.3, 1.0])
        .map(f16::from_f32)
        .collect();
    // Two stops of gain at full weight, which a display with two stops of headroom gives.
    let channel = GainMapChannel::new(0.0, 2.0, 1.0, 1.0 / 64.0, 1.0 / 64.0)?;
    let metadata = GainMapMetadata::new(0.0, 2.0, true, vec![channel])?;
    let map = GainMap::new(2, 2, 1, vec![f16::from_f32(1.0); 4], metadata, Primaries::Rec2020)?;
    let source = SourceEncoding::new(
        "test",
        8,
        false,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    let with_map = DecodedImage::new(
        width,
        height,
        base,
        source,
        DecodedImage::working_description(1.0)?,
        Some(map),
    )?;
    let to_srgb = conversion(Primaries::Rec2020, Primaries::Srgb);
    let mut greens = Vec::new();
    for headroom in [1.0_f32, 2.0, 4.0] {
        let prepared = prepare(&Arc::new(with_map.clone()), headroom, NO_LIMIT)?;
        assert!(prepared.follows_headroom());
        let reference = with_map
            .with_gain_map_applied(f64::from(headroom).log2())
            .ok_or("a gain map")?;
        let expected = mul_vec(
            &to_srgb,
            [reference[0], reference[1], reference[2]].map(|sample| f64::from(sample.to_f32())),
        );
        let shown = rgb_at(&render(&gpu, &with_map, LINEAR, headroom)?, 3, 3);
        for channel in 0..3 {
            assert!(
                close(shown[channel], expected[channel], 0.01, 2e-3),
                "headroom {headroom}: {shown:?} against {expected:?}"
            );
        }
        greens.push(shown[1]);
    }
    assert!(greens[0] < greens[1] && greens[1] < greens[2], "{greens:?}");

    // Upload once at SDR headroom and render at 1.0, 2.0, 4.0 without re-uploading:
    // the fragment shader evaluates the ISO 21496-1 gain map dynamically on the GPU.
    let (device, queue) = &gpu;
    let prepared = prepare(&Arc::new(with_map.clone()), 1.0, NO_LIMIT)?;
    assert!(
        prepared.borrows_the_image(),
        "opaque image with gain map stays zero-copy"
    );
    let mut pass = ImagePass::new(device, queue);
    pass.set_image(device, queue, &prepared);
    for headroom in [1.0_f32, 2.0, 4.0] {
        let reference = with_map
            .with_gain_map_applied(f64::from(headroom).log2())
            .ok_or("a gain map")?;
        let expected = mul_vec(
            &to_srgb,
            [reference[0], reference[1], reference[2]].map(|sample| f64::from(sample.to_f32())),
        );
        let snapshot = pass.render_offscreen(device, queue, (width, height), LINEAR, headroom)?;
        let shown = rgb_at(&snapshot, 3, 3);
        for channel in 0..3 {
            assert!(
                close(shown[channel], expected[channel], 0.01, 2e-3),
                "dynamic GPU gain map at headroom {headroom}: {shown:?} against {expected:?}"
            );
        }
    }
    Ok(())
}

/// Transparent pixels of a loud colour beside opaque white, shown at half size over a grey background: the
/// result is between the background and white, and never takes the transparent pixels' colour.
#[test]
fn transparent_pixels_lend_no_colour_to_their_neighbours() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (device, queue) = &gpu;
    let pixels: Vec<[f32; 4]> = (0..8 * 8_u32)
        .map(|index| {
            if (index % 8 + index / 8) % 2 == 0 {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [9.0, 0.0, 0.0, 0.0]
            }
        })
        .collect();
    let source = image(8, 8, &pixels, 1.0)?;
    let mut pass = ImagePass::new(device, queue);
    pass.set_background([0.5, 0.5, 0.5]);
    pass.set_image(device, queue, &prepare(&Arc::new(source), 1.0, NO_LIMIT)?);
    let snapshot = pass.render_offscreen(device, queue, (4, 4), LINEAR, 1.0)?;
    let background = atlas_color_core::transfer::srgb_eotf(0.5);
    for y in 0..4 {
        for x in 0..4 {
            let [red, green, blue] = rgb_at(&snapshot, x, y);
            assert!(
                close(red, green, 0.0, 2e-3) && close(green, blue, 0.0, 2e-3),
                "{red} {green} {blue}"
            );
            // Half white, half background.
            assert!(close(green, f64::midpoint(1.0, background), 0.0, 0.01), "{green}");
        }
    }
    Ok(())
}

/// The app memory lot uploads an image a band of rows at a time, so that the staging memory stays small, and
/// off the UI thread, where it can wait for the GPU. An image of several bands, the last one short, arrives
/// whole: every row is its own, on both sides of each band's edge. A texture uploaded for another pass is refused.
#[test]
fn an_image_uploaded_in_several_bands_arrives_whole() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (device, queue) = &gpu;
    // 1024 pixels of 8 bytes: with bands of 8 MiB, 1024 rows fill one. Two full bands and a short one.
    let (width, height) = (1024_u32, 2300_u32);
    // A grey, which the conversion to the surface's primaries keeps, that tells each row from its neighbours and
    // from the row a band further, and each column from the next.
    #[allow(clippy::cast_precision_loss, reason = "small integers, exact in f32")]
    let grey = |x: u32, y: u32| (y % 251) as f32 / 300.0 + (x % 5) as f32 / 100.0;
    let pixels: Vec<[f32; 4]> = (0..height)
        .flat_map(|y| (0..width).map(move |x| [grey(x, y), grey(x, y), grey(x, y), 1.0]))
        .collect();
    let source = Arc::new(image(width, height, &pixels, 1.0)?);
    let prepared = prepare(&source, 1.0, NO_LIMIT)?;
    let mut pass = ImagePass::new(device, queue);
    // As the app does it: uploaded on another thread, then swapped in.
    let bands = pass.uploader(device, queue).with_band_bytes(8 * 1024 * 1024);
    let texture = std::thread::scope(|scope| scope.spawn(|| bands.upload(&prepared)).join());
    let Ok(texture) = texture else {
        return Err("the upload thread panicked".into());
    };
    assert!(pass.show(texture));
    let snapshot = pass.render_offscreen(device, queue, (width, height), LINEAR, 1.0)?;
    let mut other = ImagePass::new(device, queue);
    assert!(
        !other.show(pass.uploader(device, queue).upload(&prepared)) && !other.has_image(),
        "a texture uploaded for another pass is refused"
    );
    for y in [0, 1, 1022, 1023, 1024, 1025, 2046, 2047, 2048, 2049, 2298, 2299] {
        for x in [0, 1, 511, 1022, 1023] {
            let shown = rgb_at(&snapshot, x, y);
            for (channel, value) in shown.iter().enumerate() {
                assert!(
                    close(*value, f64::from(grey(x, y)), 0.0, 0.001),
                    "({x}, {y}) channel {channel}: {value} for {}",
                    grey(x, y)
                );
            }
        }
    }
    Ok(())
}

/// A one-pixel checkerboard shown eight times smaller is its average: the mipmaps are built and used.
#[test]
fn a_reduced_image_is_averaged_by_its_mipmaps() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (device, queue) = &gpu;
    let pixels: Vec<[f32; 4]> = (0..64 * 64_u32)
        .map(|index| {
            if (index % 64 + index / 64) % 2 == 0 {
                4.0
            } else {
                0.0
            }
        })
        .map(|value| [value, value, value, 1.0])
        .collect();
    let source = image(64, 64, &pixels, 4.0)?;
    let mut pass = ImagePass::new(device, queue);
    pass.set_image(device, queue, &prepare(&Arc::new(source), 4.0, NO_LIMIT)?);
    let snapshot = pass.render_offscreen(device, queue, (8, 8), LINEAR, 4.0)?;
    for y in 0..8 {
        for x in 0..8 {
            assert!(close(rgb_at(&snapshot, x, y)[0], 2.0, 0.0, 0.01), "({x}, {y})");
        }
    }
    Ok(())
}

/// The image sits whole and centred in a larger target, at its own size, and the background fills the rest. With
/// no image, the background fills everything.
#[test]
fn the_image_is_centred_over_the_background() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (device, queue) = &gpu;
    let source = image(4, 2, &[[0.25, 0.5, 0.75, 1.0]; 8], 1.0)?;
    let mut pass = ImagePass::new(device, queue);
    pass.set_background([1.0, 1.0, 1.0]);
    let empty = pass.render_offscreen(device, queue, (8, 6), LINEAR, 1.0)?;
    assert!(!pass.has_image());
    assert!(close(rgb_at(&empty, 4, 3)[0], 1.0, 0.0, 2e-3));

    pass.set_image(device, queue, &prepare(&Arc::new(source), 1.0, NO_LIMIT)?);
    let snapshot = pass.render_offscreen(device, queue, (8, 6), LINEAR, 1.0)?;
    let expected = mul_vec(
        &conversion(Primaries::Rec2020, Primaries::Srgb),
        [0.25, 0.5, 0.75],
    );
    for y in 0..6 {
        for x in 0..8 {
            let inside = (2..6).contains(&x) && (2..4).contains(&y);
            let wanted = if inside { expected } else { [1.0; 3] };
            let shown = rgb_at(&snapshot, x, y);
            for channel in 0..3 {
                assert!(
                    close(shown[channel], wanted[channel], 0.0, 2e-3),
                    "({x}, {y}): {shown:?}"
                );
            }
        }
    }
    pass.clear_image();
    assert!(!pass.has_image());
    Ok(())
}

/// The camera's placement: the image enlarged twice at a chosen place, then partly outside the target. Pixels
/// inside the rectangle show the image, the others the background.
#[test]
fn the_image_is_drawn_where_the_camera_places_it() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (device, queue) = &gpu;
    let source = image(4, 2, &[[0.25, 0.5, 0.75, 1.0]; 8], 1.0)?;
    let mut pass = ImagePass::new(device, queue);
    pass.set_background([1.0, 1.0, 1.0]);
    pass.set_image(device, queue, &prepare(&Arc::new(source), 1.0, NO_LIMIT)?);
    let expected = mul_vec(
        &conversion(Primaries::Rec2020, Primaries::Srgb),
        [0.25, 0.5, 0.75],
    );
    for placement in [
        [3.0_f32, 1.0, 8.0, 4.0],
        [-4.0, -2.0, 8.0, 4.0],
        [9.0, 5.0, 8.0, 4.0],
    ] {
        pass.set_placement(Some(placement));
        let snapshot = pass.render_offscreen(device, queue, (12, 8), LINEAR, 1.0)?;
        let [left, top, width, height] = placement;
        for y in 0..8_u16 {
            for x in 0..12_u16 {
                let centre = (f32::from(x) + 0.5, f32::from(y) + 0.5);
                let inside =
                    centre.0 >= left && centre.0 < left + width && centre.1 >= top && centre.1 < top + height;
                let wanted = if inside { expected } else { [1.0; 3] };
                let shown = rgb_at(&snapshot, u32::from(x), u32::from(y));
                for channel in 0..3 {
                    assert!(
                        close(shown[channel], wanted[channel], 0.0, 2e-3),
                        "{placement:?} at ({x}, {y}): {shown:?}"
                    );
                }
            }
        }
    }
    // Without a placement the image is fitted again.
    pass.set_placement(None);
    let fitted = pass.render_offscreen(device, queue, (12, 8), LINEAR, 1.0)?;
    assert!(close(rgb_at(&fitted, 5, 3)[1], expected[1], 0.0, 2e-3));
    assert!(close(rgb_at(&fitted, 1, 1)[1], 1.0, 0.0, 2e-3));
    Ok(())
}

/// Read the actual f16 drawable. The frame, ring and eased reveal are mixed before output encoding.
#[test]
fn fitted_surface_composites_in_hdr_and_inspection_keeps_exact_pixels() -> TestResult {
    let Some((device, queue)) = device() else {
        return Ok(());
    };
    let pixels = vec![[4.0, 4.0, 4.0, 1.0]; 96 * 96];
    let source = image(96, 96, &pixels, 4.0)?;
    let mut pass = ImagePass::new(&device, &queue);
    pass.set_background([0.5; 3]);
    pass.set_image(&device, &queue, &prepare(&Arc::new(source), 4.0, NO_LIMIT)?);
    let style = viewport_renderer::PhotoSurface {
        scale: 1.0,
        shadow_opacity: 0.55,
        hover: 0.0,
        lift: true,
        focused: false,
        focus_srgb: [1.0; 3],
    };
    let draw = |pass: &mut ImagePass, style, opacity, space| -> Result<Snapshot, Box<dyn Error>> {
        pass.set_surface(style, opacity);
        Ok(pass.render_offscreen(&device, &queue, (128, 128), space, 4.0)?)
    };
    let rest = draw(&mut pass, style, 1.0, LINEAR)?;
    let bg = rgb_at(&rest, 0, 0)[0];
    assert!(close(rgb_at(&rest, 64, 64)[0], 4.0, 0.0, 0.004));
    assert!(rgb_at(&rest, 16, 16)[0] <= bg);
    assert!(rgb_at(&rest, 17, 17)[0] > bg && rgb_at(&rest, 17, 17)[0] < 4.0);
    let shadow = rgb_at(&rest, 64, 113)[0];
    assert!(shadow < bg && shadow > 0.0);
    let hovered = viewport_renderer::PhotoSurface { hover: 1.0, ..style };
    let raised = draw(&mut pass, hovered, 1.0, LINEAR)?;
    assert!(rgb_at(&raised, 64, 14)[0] > 3.99 && rgb_at(&rest, 64, 14)[0] < 1.0);
    let reduced = draw(
        &mut pass,
        viewport_renderer::PhotoSurface {
            lift: false,
            ..hovered
        },
        1.0,
        LINEAR,
    )?;
    assert!(rgb_at(&reduced, 64, 14)[0] < 1.0 && rgb_at(&reduced, 64, 113)[0] < shadow);
    let ring = draw(
        &mut pass,
        viewport_renderer::PhotoSurface {
            focused: true,
            ..style
        },
        1.0,
        LINEAR,
    )?;
    assert!(close(rgb_at(&ring, 64, 16)[0], 1.0, 0.0, 0.002));
    let fade = draw(&mut pass, style, 0.5, wgpu::SurfaceColorSpace::Bt2100Pq)?;
    let expected = pq_inverse_eotf(f64::midpoint(4.0, bg) * REFERENCE_WHITE_NITS);
    assert!(close(rgb_at(&fade, 64, 64)[0], expected, 0.0, 0.001));
    let exact = draw(&mut pass, viewport_renderer::PhotoSurface::default(), 1.0, LINEAR)?;
    assert!(rgb_at(&exact, 16, 16)[0] > 3.99);
    pass.clear_image();
    let empty = draw(&mut pass, hovered, 0.5, LINEAR)?;
    assert!(close(rgb_at(&empty, 64, 64)[0], bg, 0.0, 0.001));
    Ok(())
}

#[test]
fn scene_blends_hdr_before_encoding_the_drawable() -> TestResult {
    use viewport_renderer::SceneTile;
    let Some((device, queue)) = device() else {
        return Ok(());
    };
    let mut pass = ImagePass::new(&device, &queue);
    let upload = pass.uploader(&device, &queue);
    let tex = |v: f32| -> Result<_, Box<dyn Error>> {
        let source = image(1, 1, &[[v, v, v, 1.0]], v)?;
        Ok(upload.upload(&prepare(&Arc::new(source), 8.0, NO_LIMIT)?))
    };
    let bright = tex(4.0)?;
    pass.set_scene(Some(vec![
        SceneTile {
            texture: Some(tex(1.0)?),
            rect: [0.0, 0.0, 48.0, 16.0],
            opacity: 1.0,
            active: false,
        },
        SceneTile {
            texture: Some(bright.clone()),
            rect: [16.0, 0.0, 16.0, 16.0],
            opacity: 0.5,
            active: false,
        },
        SceneTile {
            texture: Some(bright),
            rect: [32.0, 0.0, 16.0, 16.0],
            opacity: 1.0,
            active: false,
        },
    ]));
    for space in [LINEAR, wgpu::SurfaceColorSpace::Bt2100Pq] {
        let rendered = pass.render_offscreen(&device, &queue, (48, 16), space, 8.0)?;
        for (x, value) in [(8, 1.0), (24, 2.5), (40, 4.0)] {
            let expected = if space == LINEAR {
                value
            } else {
                pq_inverse_eotf(value * REFERENCE_WHITE_NITS)
            };
            let actual = rgb_at(&rendered, x, 8)[0];
            assert!(
                close(actual, expected, 0.002, 0.002),
                "{space:?} at {x}: {actual} expected {expected}"
            );
        }
    }
    Ok(())
}

/// Out-of-gamut Rec.2020 colours on an SDR surface desaturate towards luminance (`color-core::eetf::soft_clip`)
/// instead of hard-clipping negative channels to zero.
#[test]
fn sdr_soft_clip_matches_color_core_for_out_of_gamut_rec2020_colors() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (device, queue) = &gpu;
    // Pure Rec.2020 primary green has negative red and blue in linear sRGB.
    let rec2020_green = [0.0_f32, 0.5, 0.0];
    let source = SourceEncoding::new(
        "wide-gamut",
        16,
        false,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    let pixels: Vec<f16> = (0..16)
        .flat_map(|_| [rec2020_green[0], rec2020_green[1], rec2020_green[2], 1.0].map(f16::from_f32))
        .collect();
    let img = Arc::new(DecodedImage::new(
        4,
        4,
        pixels,
        source,
        DecodedImage::working_description(1.0)?,
        None,
    )?);
    let prepared = prepare(&img, 1.0, NO_LIMIT)?;
    let mut pass = ImagePass::new(device, queue);
    pass.set_image(device, queue, &prepared);
    let snapshot = pass.render_offscreen(device, queue, (4, 4), wgpu::SurfaceColorSpace::Srgb, 1.0)?;
    let actual = rgb_at(&snapshot, 2, 2);

    let in_srgb = mul_vec(
        &conversion(Primaries::Rec2020, Primaries::Srgb),
        rec2020_green.map(f64::from),
    );
    let expected = soft_clip(Primaries::Srgb, in_srgb).map(srgb_oetf);
    // Hard clipping would clamp negative blue to 0; soft_clip desaturates towards luminance instead.
    assert!(
        actual[2] > 0.3,
        "soft_clip must desaturate towards luminance instead of hard-clipping negative blue to 0: {actual:?}"
    );
    for channel in 0..3 {
        assert!(
            close(actual[channel], expected[channel], 0.01, 2e-3),
            "channel {channel}: {actual:?} against {expected:?}"
        );
    }
    Ok(())
}

/// Above 200% zoom, `fs_main` switches to nearest-texel sampling for crisp pixel inspection.
#[test]
fn magnified_view_above_two_hundred_percent_renders_crisp_texels() -> TestResult {
    let Some(gpu) = device() else {
        return Ok(());
    };
    let (device, queue) = &gpu;
    let source = SourceEncoding::new(
        "checker",
        16,
        false,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    let pixels: Vec<f16> = [
        [0.0_f32, 0.0, 0.0, 1.0],
        [1.0, 1.0, 1.0, 1.0],
        [1.0, 1.0, 1.0, 1.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
    .into_iter()
    .flatten()
    .map(f16::from_f32)
    .collect();
    let img = Arc::new(DecodedImage::new(
        2,
        2,
        pixels,
        source,
        DecodedImage::working_description(1.0)?,
        None,
    )?);
    let prepared = prepare(&img, 1.0, NO_LIMIT)?;
    let mut pass = ImagePass::new(device, queue);
    pass.set_image(device, queue, &prepared);
    // 400% zoom: 2x2 image placed across 8x8 physical pixels.
    pass.set_placement(Some([0.0, 0.0, 8.0, 8.0]));
    let snapshot = pass.render_offscreen(device, queue, (8, 8), LINEAR, 1.0)?;
    // Pixel (3, 1) is right next to the centre boundary: bilinear would bleed > 0.2, nearest stays 0.0.
    let left_of_seam = rgb_at(&snapshot, 3, 1)[0];
    let right_of_seam = rgb_at(&snapshot, 4, 1)[0];
    assert!(
        left_of_seam < 0.01,
        "expected crisp black texel, got {left_of_seam}"
    );
    assert!(
        (right_of_seam - 1.0).abs() < 0.01,
        "expected crisp white texel, got {right_of_seam}"
    );
    Ok(())
}
