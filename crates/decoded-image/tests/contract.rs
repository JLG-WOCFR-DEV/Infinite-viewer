//! Invariants of the v2 decoding contract (ADR 0035).

use std::error::Error;
use std::sync::Arc;

use atlas_color_core::primaries::Primaries;
use atlas_color_core::transfer::SignalTransfer;
use atlas_color_core::{ColorDescription, ColorPrimaries, DynamicRange, TransferFunction};
use decoded_image::{
    AssumedColor, Chromaticities, ColorSignal, ContractError, DecodedImage, GainMap, GainMapChannel,
    GainMapMetadata, IccSummary, REFERENCE_WHITE_NITS, SampleBuffer, SampleMemory, SourceEncoding, f16,
};

type TestResult = Result<(), Box<dyn Error>>;

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= 1e-9
}

fn halves(values: &[f32]) -> Vec<f16> {
    values.iter().copied().map(f16::from_f32).collect()
}

fn png_source() -> Result<SourceEncoding, ContractError> {
    let signal = ColorSignal::Cicp {
        primaries: 9,
        transfer: 16,
        matrix: 0,
        full_range: true,
    };
    SourceEncoding::new("png", 16, false, signal, Some(1000.0))
}

fn identity_channel() -> Result<GainMapChannel, ContractError> {
    GainMapChannel::new(0.0, 2.0, 1.0, 0.0, 0.0)
}

#[test]
fn reference_white_matches_color_core() {
    assert!(close(
        f64::from(REFERENCE_WHITE_NITS),
        atlas_color_core::transfer::REFERENCE_WHITE_NITS
    ));
}

#[test]
fn working_description_is_sdr_up_to_reference_white_and_hdr_above() -> TestResult {
    for peak in [0.25, 1.0] {
        let sdr = DecodedImage::working_description(peak)?;
        assert_eq!(sdr.dynamic_range, DynamicRange::Sdr);
        assert_eq!(sdr.hdr_headroom, Some(1.0));
        assert_eq!(sdr.maximum_luminance_nits, Some(REFERENCE_WHITE_NITS));
    }
    let hdr = DecodedImage::working_description(4.0)?;
    assert_eq!(hdr.primaries, ColorPrimaries::Rec2020);
    assert_eq!(hdr.transfer, TransferFunction::Linear);
    assert_eq!(hdr.dynamic_range, DynamicRange::Hdr);
    assert_eq!(hdr.hdr_headroom, Some(4.0));
    assert_eq!(hdr.maximum_luminance_nits, Some(4.0 * REFERENCE_WHITE_NITS));
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(DecodedImage::working_description(invalid).is_err(), "{invalid}");
    }
    Ok(())
}

#[test]
fn decoded_image_exposes_pixels_in_rgba_order() -> TestResult {
    let pixels = halves(&[1.0, 0.5, 0.25, 1.0, 4.0, -0.001, 0.0, 0.5]);
    let image = DecodedImage::new(
        2,
        1,
        pixels,
        png_source()?,
        DecodedImage::working_description(4.0)?,
        None,
    )?;
    assert_eq!((image.width(), image.height()), (2, 1));
    assert_eq!(image.byte_len(), 16);
    assert!(DecodedImage::PIXEL_FORMAT.preserves_extended_range());
    assert_eq!(image.pixel(0, 0), Some([1.0, 0.5, 0.25, 1.0]));
    let highlight = image.pixel(1, 0).ok_or("pixel (1, 0) is inside the image")?;
    assert!(
        highlight[0] > 1.0 && highlight[1] < 0.0,
        "extended values were clamped: {highlight:?}"
    );
    assert_eq!(image.pixel(2, 0), None);
    assert_eq!(image.pixel(0, 1), None);
    assert!(image.gain_map().is_none());
    assert_eq!(image.source().codec(), "png");
    assert_eq!(image.into_pixels().len(), 8);
    Ok(())
}

#[test]
fn decoded_image_rejects_bad_dimensions_and_counts() -> TestResult {
    let working = DecodedImage::working_description(1.0)?;
    let zero = DecodedImage::new(0, 1, Vec::new(), png_source()?, working, None);
    assert!(matches!(zero, Err(ContractError::ZeroDimension { .. })));
    let short = DecodedImage::new(2, 2, halves(&[0.0; 12]), png_source()?, working, None);
    assert!(matches!(
        short,
        Err(ContractError::SampleCount {
            expected: 16,
            actual: 12,
            ..
        })
    ));
    let huge = DecodedImage::new(u32::MAX, u32::MAX, Vec::new(), png_source()?, working, None);
    assert!(matches!(huge, Err(ContractError::TooLarge { .. })));
    Ok(())
}

#[test]
fn decoded_image_rejects_any_other_working_space() -> TestResult {
    let valid = DecodedImage::working_description(1.0)?;
    let others = [
        ColorDescription {
            primaries: ColorPrimaries::Srgb,
            ..valid
        },
        ColorDescription {
            transfer: TransferFunction::Pq,
            ..valid
        },
        ColorDescription {
            reference_white_nits: Some(80.0),
            maximum_luminance_nits: Some(80.0),
            ..valid
        },
        ColorDescription {
            reference_white_nits: None,
            ..valid
        },
    ];
    for working in others {
        let result = DecodedImage::new(1, 1, halves(&[0.0; 4]), png_source()?, working, None);
        assert!(matches!(result, Err(ContractError::WorkingSpace)), "{working:?}");
    }
    let invalid = ColorDescription {
        dynamic_range: DynamicRange::Hdr,
        hdr_headroom: Some(0.5),
        ..valid
    };
    let result = DecodedImage::new(1, 1, halves(&[0.0; 4]), png_source()?, invalid, None);
    assert!(matches!(result, Err(ContractError::WorkingDescription(_))));
    Ok(())
}

#[test]
fn source_encoding_accepts_supported_depths_only() -> TestResult {
    let srgb = ColorSignal::Assumed(AssumedColor::SrgbDefault);
    for bits in [1, 8, 10, 12, 16, 24, 32] {
        let source = SourceEncoding::new("png", bits, false, srgb, None)?;
        assert_eq!(source.is_deep(), bits > 8, "{bits}");
    }
    for bits in [16, 32] {
        assert!(SourceEncoding::new("exr", bits, true, srgb, None)?.is_deep());
    }
    for (bits, float) in [(0, false), (33, false), (8, true), (64, true)] {
        let result = SourceEncoding::new("png", bits, float, srgb, None);
        assert!(
            matches!(result, Err(ContractError::BitDepth { .. })),
            "{bits} {float}"
        );
    }
    assert!(matches!(
        SourceEncoding::new("", 8, false, srgb, None),
        Err(ContractError::Empty { .. })
    ));
    for peak in [0.0, -5.0, f32::NAN, f32::INFINITY] {
        assert!(
            SourceEncoding::new("avif", 10, false, srgb, Some(peak)).is_err(),
            "{peak}"
        );
    }
    let source = png_source()?;
    assert_eq!(source.bits_per_sample(), 16);
    assert!(!source.float_samples());
    assert_eq!(source.content_peak_nits(), Some(1000.0));
    Ok(())
}

#[test]
fn cicp_signal_maps_through_color_core() -> TestResult {
    let source = png_source()?;
    assert_eq!(source.signal().cicp_primaries(), Some(Primaries::Rec2020));
    assert_eq!(source.signal().cicp_transfer(), Some(SignalTransfer::Pq));
    let unsupported = ColorSignal::Cicp {
        primaries: 2,
        transfer: 2,
        matrix: 0,
        full_range: false,
    };
    assert_eq!(unsupported.cicp_primaries(), None);
    assert_eq!(unsupported.cicp_transfer(), None);
    let assumed = ColorSignal::Assumed(AssumedColor::LinearRec709Default);
    assert_eq!(assumed.cicp_primaries(), None);
    Ok(())
}

#[test]
fn chromaticities_keep_the_stored_values_and_refuse_invalid_ones() -> TestResult {
    let p3 = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]];
    let signal = ColorSignal::Chromaticities(Chromaticities::new(p3)?);
    let ColorSignal::Chromaticities(stored) = signal else {
        return Err("not chromaticities".into());
    };
    assert_eq!(stored.xy(), p3);
    assert_eq!(signal.cicp_primaries(), None);
    assert_eq!(ColorSignal::NamedSrgb.cicp_transfer(), None);
    // -0.0 and 0.0 are one value.
    let mut zero = p3;
    zero[2][0] = 0.0;
    let mut negative_zero = p3;
    negative_zero[2][0] = -0.0;
    assert_eq!(Chromaticities::new(zero)?, Chromaticities::new(negative_zero)?);
    // XYZ-encoded files put a primary at (0, 0); only the white needs y > 0.
    let xyz = [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [1.0 / 3.0, 1.0 / 3.0]];
    assert_eq!(Chromaticities::new(xyz)?.xy(), xyz);
    let mut flat = p3;
    flat[3][1] = 0.0;
    assert!(matches!(
        Chromaticities::new(flat),
        Err(ContractError::NotPositive { .. })
    ));
    let mut nan = p3;
    nan[0][0] = f32::NAN;
    assert!(matches!(
        Chromaticities::new(nan),
        Err(ContractError::NotFinite { .. })
    ));
    Ok(())
}

#[test]
fn icc_summary_keeps_a_digest_not_the_profile() -> TestResult {
    let profile = b"private-profile-marker: Display P3 test profile";
    let summary = IccSummary::new(profile, true)?;
    assert_eq!(summary.byte_len(), profile.len());
    assert!(summary.matrix_shaper());
    assert_eq!(summary, IccSummary::new(profile, true)?);
    assert_ne!(
        summary.blake3(),
        IccSummary::new(b"another profile", true)?.blake3()
    );
    let debug = format!("{:?}", ColorSignal::Icc(summary));
    assert!(!debug.contains("private-profile-marker"), "{debug}");
    assert!(matches!(
        IccSummary::new(&[], false),
        Err(ContractError::Empty { .. })
    ));
    Ok(())
}

#[test]
fn gain_map_channel_rejects_invalid_parameters() {
    assert!(matches!(
        GainMapChannel::new(2.0, 1.0, 1.0, 0.0, 0.0),
        Err(ContractError::GainRange { .. })
    ));
    assert!(matches!(
        GainMapChannel::new(0.0, 1.0, 0.0, 0.0, 0.0),
        Err(ContractError::NotPositive { .. })
    ));
    for value in [f64::NAN, f64::INFINITY] {
        assert!(GainMapChannel::new(value, 1.0, 1.0, 0.0, 0.0).is_err());
        assert!(GainMapChannel::new(0.0, 1.0, 1.0, value, 0.0).is_err());
        assert!(GainMapChannel::new(0.0, 1.0, 1.0, 0.0, value).is_err());
    }
}

#[test]
fn gain_map_metadata_requires_one_or_three_channels() -> TestResult {
    let channel = identity_channel()?;
    for count in [0, 2, 4] {
        let result = GainMapMetadata::new(0.0, 2.0, true, vec![channel; count]);
        assert!(matches!(result, Err(ContractError::GainMapChannels(n)) if n == count));
    }
    assert!(GainMapMetadata::new(f64::NAN, 2.0, true, vec![channel]).is_err());
    assert!(GainMapMetadata::new(0.0, f64::INFINITY, true, vec![channel]).is_err());
    let metadata = GainMapMetadata::new(0.0, 2.0, false, vec![channel; 3])?;
    assert_eq!(metadata.channels().len(), 3);
    assert!(!metadata.use_base_color_space());
    Ok(())
}

#[test]
fn weight_follows_display_headroom_in_both_directions() -> TestResult {
    let channel = identity_channel()?;
    let sdr_base = GainMapMetadata::new(0.0, 2.0, true, vec![channel])?;
    for (display, expected) in [(-1.0, 0.0), (0.0, 0.0), (1.0, 0.5), (2.0, 1.0), (3.0, 1.0)] {
        assert!(close(sdr_base.weight(display), expected), "{display}");
    }
    assert!(close(sdr_base.weight(f64::NAN), 0.0));
    let hdr_base = GainMapMetadata::new(2.0, 0.0, true, vec![channel])?;
    assert!(close(hdr_base.weight(2.0), 0.0));
    // Stored gains run towards the greater headroom, so an HDR base takes them negatively.
    assert!(close(hdr_base.weight(1.0), -0.5));
    assert!(close(hdr_base.weight(0.0), -1.0));
    let flat = GainMapMetadata::new(1.0, 1.0, true, vec![channel])?;
    assert!(close(flat.weight(1.0), 0.0));
    Ok(())
}

#[test]
fn apply_pixel_follows_iso_21496_gain_formula() -> TestResult {
    let single = GainMapMetadata::new(0.0, 2.0, true, vec![identity_channel()?])?;
    let base = [0.2, 0.4, 0.8];
    // Weight 0 leaves the base rendition.
    let unchanged = single.apply_pixel(base, [1.0, 0.0, 0.0], 0.0);
    assert!(unchanged.iter().zip(base).all(|(a, b)| close(*a, b)));
    // Full weight, full encoded sample: gain 2^2 = 4 on every channel, from the single channel's sample only.
    let boosted = single.apply_pixel(base, [1.0, 0.0, 0.0], 1.0);
    assert!(
        boosted.iter().zip(base).all(|(a, b)| close(*a, 4.0 * b)),
        "{boosted:?}"
    );
    // Half weight: gain 2^1.
    let half = single.apply_pixel(base, [1.0; 3], 0.5);
    assert!(half.iter().zip(base).all(|(a, b)| close(*a, 2.0 * b)), "{half:?}");

    let offsets = GainMapChannel::new(0.0, 1.0, 1.0, 0.1, 0.05)?;
    let per_channel = GainMapMetadata::new(0.0, 1.0, true, vec![offsets, identity_channel()?, offsets])?;
    let out = per_channel.apply_pixel(base, [1.0, 0.5, 0.0], 1.0);
    assert!(close(out[0], 0.55), "{out:?}");
    assert!(close(out[1], 0.4 * 2.0), "{out:?}");
    assert!(close(out[2], (0.8 + 0.1) - 0.05), "{out:?}");
    // Encoded samples are clamped to [0, 1] and gamma shapes them.
    let gamma = GainMapMetadata::new(
        0.0,
        2.0,
        true,
        vec![GainMapChannel::new(0.0, 2.0, 2.0, 0.0, 0.0)?],
    )?;
    let shaped = gamma.apply_pixel([1.0; 3], [0.25, 0.0, 0.0], 1.0);
    assert!(close(shaped[0], 2.0), "{shaped:?}");
    let clamped = gamma.apply_pixel([1.0; 3], [7.0, 0.0, 0.0], 1.0);
    assert!(close(clamped[0], 4.0), "{clamped:?}");
    Ok(())
}

#[test]
fn gain_map_checks_shape_and_encoded_range() -> TestResult {
    let metadata = GainMapMetadata::new(0.0, 2.0, true, vec![identity_channel()?])?;
    let valid = GainMap::new(
        2,
        1,
        1,
        halves(&[0.0, 1.0]),
        metadata.clone(),
        Primaries::DisplayP3,
    )?;
    assert_eq!((valid.width(), valid.height(), valid.channels()), (2, 1, 1));
    assert_eq!(valid.application_primaries(), Primaries::DisplayP3);
    assert_eq!(valid.samples().len(), 2);
    assert_eq!(valid.metadata(), &metadata);

    let two_channels = GainMap::new(1, 1, 2, halves(&[0.0, 0.0]), metadata.clone(), Primaries::Srgb);
    assert!(matches!(two_channels, Err(ContractError::GainMapChannels(2))));
    let short = GainMap::new(2, 2, 3, halves(&[0.0; 6]), metadata.clone(), Primaries::Srgb);
    assert!(matches!(
        short,
        Err(ContractError::SampleCount {
            expected: 12,
            actual: 6,
            ..
        })
    ));
    for bad in [1.5, -0.25, f32::NAN] {
        let result = GainMap::new(2, 1, 1, halves(&[0.5, bad]), metadata.clone(), Primaries::Srgb);
        assert!(
            matches!(result, Err(ContractError::GainSampleOutOfRange { index: 1, .. })),
            "{bad}"
        );
    }
    let zero = GainMap::new(0, 4, 1, Vec::new(), metadata, Primaries::Srgb);
    assert!(matches!(zero, Err(ContractError::ZeroDimension { .. })));
    Ok(())
}

#[test]
fn decoded_image_keeps_its_gain_map_separate() -> TestResult {
    let metadata = GainMapMetadata::new(0.0, 2.0, true, vec![identity_channel()?])?;
    let map = GainMap::new(1, 1, 1, halves(&[1.0]), metadata, Primaries::Rec2020)?;
    let image = DecodedImage::new(
        2,
        2,
        halves(&[0.5; 16]),
        png_source()?,
        DecodedImage::working_description(1.0)?,
        Some(map.clone()),
    )?;
    assert_eq!(image.gain_map(), Some(&map));
    // The base rendition is stored untouched; the output pass applies the map for the display.
    assert_eq!(image.pixel(1, 1), Some([0.5; 4]));
    Ok(())
}

fn working_image(
    width: u32,
    height: u32,
    rgb: [f32; 3],
    gain_map: GainMap,
) -> Result<DecodedImage, ContractError> {
    let pixel = [rgb[0], rgb[1], rgb[2], 0.5].map(f16::from_f32);
    let pixels = pixel.repeat(width as usize * height as usize);
    DecodedImage::new(
        width,
        height,
        pixels,
        SourceEncoding::new(
            "avif",
            10,
            false,
            ColorSignal::Assumed(AssumedColor::SrgbDefault),
            None,
        )?,
        DecodedImage::working_description(1.0)?,
        Some(gain_map),
    )
}

#[test]
fn the_cpu_reference_resamples_the_map_and_applies_it_in_the_application_primaries() -> TestResult {
    use atlas_color_core::matrix::mul_vec;
    use atlas_color_core::primaries::conversion;
    let metadata = GainMapMetadata::new(0.0, 2.0, true, vec![identity_channel()?])?;
    // A 2 × 1 map under a 4 × 1 base: sample centres at 0.25 and 0.75 of the map's two pixels, clamped at the ends.
    let map = GainMap::new(
        2,
        1,
        1,
        vec![f16::from_f32(0.0), f16::from_f32(1.0)],
        metadata,
        Primaries::Rec2020,
    )?;
    let image = working_image(4, 1, [0.25, 0.25, 0.25], map)?;
    let gained = image.with_gain_map_applied(2.0).ok_or("no gain map")?;
    let reds: Vec<f32> = gained.as_chunks::<4>().0.iter().map(|p| p[0].to_f32()).collect();
    let expected = [0.0, 0.25, 0.75, 1.0].map(|e: f32| 0.25 * (2.0 * e).exp2());
    for (red, expected) in reds.iter().zip(expected) {
        assert!((red - expected).abs() < 1e-3, "{reds:?}");
    }
    assert!((gained[3].to_f32() - 0.5).abs() < 1e-3, "alpha stays");
    // Display at the base's headroom: the base itself.
    let base = image.with_gain_map_applied(0.0).ok_or("no gain map")?;
    assert!((base[0].to_f32() - 0.25).abs() < 1e-3);

    // An offset applies in the application primaries, not in the working space.
    let offset = GainMapMetadata::new(
        0.0,
        1.0,
        true,
        vec![GainMapChannel::new(1.0, 1.0, 1.0, 0.1, 0.0)?],
    )?;
    let map = GainMap::new(1, 1, 1, vec![f16::from_f32(1.0)], offset, Primaries::Srgb)?;
    let working = [0.3_f32, 0.2, 0.1];
    let image = working_image(1, 1, working, map)?;
    let working = working.map(f64::from);
    let gained = image.with_gain_map_applied(1.0).ok_or("no gain map")?;
    let srgb = mul_vec(&conversion(Primaries::Rec2020, Primaries::Srgb), working);
    let expected = mul_vec(
        &conversion(Primaries::Srgb, Primaries::Rec2020),
        srgb.map(|v| (v + 0.1) * 2.0),
    );
    for (channel, expected) in gained.iter().zip(expected) {
        assert!(
            (f64::from(channel.to_f32()) - expected).abs() < 1e-3,
            "{gained:?} {expected}"
        );
    }
    Ok(())
}

#[test]
fn without_a_gain_map_there_is_nothing_to_apply() -> TestResult {
    let image = DecodedImage::new(
        1,
        1,
        vec![f16::ZERO; 4],
        SourceEncoding::new(
            "png",
            8,
            false,
            ColorSignal::Assumed(AssumedColor::SrgbDefault),
            None,
        )?,
        DecodedImage::working_description(1.0)?,
        None,
    )?;
    assert!(image.with_gain_map_applied(3.0).is_none());
    Ok(())
}

#[derive(Debug)]
struct Region(Vec<f16>);

impl SampleMemory for Region {
    fn samples(&self) -> &[f16] {
        &self.0
    }
}

#[test]
fn an_image_can_read_its_samples_from_shared_memory() -> TestResult {
    let samples: Vec<f16> = (0..8_u8).map(f16::from).collect();
    let memory: Arc<dyn SampleMemory> = Arc::new(Region([samples.clone(), vec![f16::ZERO; 2]].concat()));
    assert!(
        SampleBuffer::shared(Arc::clone(&memory), 8..11).is_none(),
        "past the end"
    );
    let buffer = SampleBuffer::shared(Arc::clone(&memory), 0..8).ok_or("in range")?;
    assert_eq!(buffer.as_slice(), samples.as_slice());
    let source = SourceEncoding::new(
        String::from("avif"),
        10,
        false,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    let shared = DecodedImage::new(
        2,
        1,
        buffer,
        source.clone(),
        DecodedImage::working_description(1.0)?,
        None,
    )?;
    let owned = DecodedImage::new(
        2,
        1,
        samples.clone(),
        source,
        DecodedImage::working_description(1.0)?,
        None,
    )?;
    assert_eq!(shared, owned, "equality reads the samples, wherever they live");
    assert_eq!(shared.pixels(), samples.as_slice());
    assert_eq!(shared.byte_len(), 16);
    assert_eq!(shared.into_pixels(), samples);
    Ok(())
}
