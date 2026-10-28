//! The synthetic fixtures hold what their expectations say, and the measures catch the defects they exist for.

use std::error::Error;

use atlas_color_core::matrix::{Rgb, mul_vec};
use atlas_color_core::primaries::Primaries;
use decoded_image::ColorSignal;
use v2_conformance::color_managed;
use v2_conformance::reference::{self, Declared};
use v2_conformance::{
    Container, Declaration, Fixture, FixtureError, IccProfile, SampleType, SourcePrimaries, WorkingImage,
    fixtures, measure,
};

type TestResult = Result<(), Box<dyn Error>>;

fn fixture(id: &str) -> Result<Fixture, Box<dyn Error>> {
    fixtures::all()?
        .into_iter()
        .find(|f| f.id == id)
        .ok_or_else(|| format!("no fixture {id}").into())
}

#[test]
fn fixtures_are_deterministic_and_named_by_container() -> TestResult {
    let (first, second) = (fixtures::all()?, fixtures::all()?);
    assert_eq!(first.len(), 8);
    for (a, b) in first.iter().zip(&second) {
        assert_eq!(a.bytes, b.bytes, "{} differs between two builds", a.id);
        assert!(a.file_name().ends_with(a.container.extension()));
        assert_eq!(a.patches.len(), 32);
    }
    Ok(())
}

#[test]
fn the_bytes_hold_the_stored_samples_and_declarations() -> TestResult {
    for fixture in fixtures::all()? {
        let (signals, declared) = reference::read_signals(&fixture)?;
        assert_eq!(signals, fixture.stored_signals(), "{} samples", fixture.id);
        let expected = match fixture.declaration {
            Declaration::SrgbChunk => Declared {
                srgb_chunk: true,
                ..Declared::default()
            },
            Declaration::Cicp { primaries, transfer } => Declared {
                cicp: Some([primaries, transfer, 0, 1]),
                ..Declared::default()
            },
            Declaration::Icc { profile } => Declared {
                icc_bytes: Some(profile.bytes()?.len()),
                ..Declared::default()
            },
            Declaration::ExrChromaticities { .. } => Declared {
                exr_chromaticities: Some([[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]]),
                ..Declared::default()
            },
        };
        assert_eq!(declared, expected, "{} declarations", fixture.id);
    }
    Ok(())
}

#[test]
fn icc_profiles_carry_a_fixed_date_not_the_encoding_time() -> TestResult {
    // Regression: moxcms writes the current time into the header, which made two builds differ across a second.
    for profile in [
        IccProfile::DisplayP3,
        IccProfile::ProPhoto,
        IccProfile::LinearSrgb,
    ] {
        let bytes = profile.bytes()?;
        assert_eq!(
            bytes[fixtures::ICC_DATE_TIME],
            fixtures::ICC_FIXED_DATE_TIME,
            "{profile:?}"
        );
        assert!(
            bytes[84..100].iter().all(|&b| b == 0),
            "{profile:?}: profile ID must stay zero"
        );
        moxcms::ColorProfile::new_from_slice(&bytes)?;
    }
    Ok(())
}

#[test]
fn the_display_p3_profile_has_no_cicp_shortcut() -> TestResult {
    let profile = moxcms::ColorProfile::new_from_slice(&IccProfile::DisplayP3.bytes()?)?;
    assert!(profile.cicp.is_none());
    Ok(())
}

#[test]
fn the_reference_read_measures_no_error() -> TestResult {
    for fixture in fixtures::all()? {
        let result = measure(&fixture, &reference::decode(&fixture)?)?;
        assert!(
            result.max_delta_e2000 < 1e-9,
            "{}: ΔE {}",
            fixture.id,
            result.max_delta_e2000
        );
        assert!(
            result.max_luminance_error.unwrap_or(0.0) < 1e-12,
            "{}",
            fixture.id
        );
        assert_eq!(result.gradient_levels, fixture.gradient_levels, "{}", fixture.id);
        assert!(result.passes_delta_e2000 && result.keeps_gradient_levels);
    }
    Ok(())
}

#[test]
fn color_management_meets_criterion_three_on_every_fixture() -> TestResult {
    for fixture in fixtures::all()? {
        let result = measure(&fixture, &color_managed::decode(&fixture)?)?;
        // ICC colorants are s15Fixed16 and the profiles adapt through ICC's rounded D50, hence not exactly zero.
        assert!(
            result.max_delta_e2000 < 0.05,
            "{}: ΔE {}",
            fixture.id,
            result.max_delta_e2000
        );
        assert!(
            result.max_luminance_error.unwrap_or(0.0) < 1e-3,
            "{}: {:?}",
            fixture.id,
            result.max_luminance_error
        );
        assert_eq!(result.gradient_levels, fixture.gradient_levels, "{}", fixture.id);
        assert!(result.passes_delta_e2000 && result.passes_luminance != Some(false));
    }
    Ok(())
}

#[test]
fn v2_decoders_meet_criterion_three_on_every_fixture() -> TestResult {
    for fixture in fixtures::all()? {
        let decoded = media_decode::decode_working(&fixture.bytes, media_decode::Limits::default())?;
        assert!(
            decoded.source().is_deep() || fixture.sample_type == SampleType::U8,
            "{}",
            fixture.id
        );
        let result = measure(&fixture, &WorkingImage::from_decoded(&decoded))?;
        // f16 rounding adds to the ICC colorant rounding, both far below ΔE 1 and 1 %.
        assert!(
            result.max_delta_e2000 < 0.1,
            "{}: ΔE {}",
            fixture.id,
            result.max_delta_e2000
        );
        assert!(
            result.max_luminance_error.unwrap_or(0.0) < 2e-3,
            "{}: {:?}",
            fixture.id,
            result.max_luminance_error
        );
        assert!(result.keeps_gradient_levels, "{}: {result:?}", fixture.id);
        assert!(result.passes_delta_e2000 && result.passes_luminance != Some(false));
    }
    Ok(())
}

#[test]
fn color_management_reads_each_declaration_kind() -> TestResult {
    let signal = |id: &str| -> Result<ColorSignal, Box<dyn Error>> {
        Ok(color_managed::resolved(&fixture(id)?)?.1.signal())
    };
    assert_eq!(signal("png16-srgb")?, ColorSignal::NamedSrgb);
    assert!(matches!(
        signal("png16-rec2020-pq-cicp")?,
        ColorSignal::Cicp {
            primaries: 9,
            transfer: 16,
            ..
        }
    ));
    for id in [
        "png16-display-p3-icc",
        "tiff16-prophoto-icc",
        "tiff32f-linear-srgb-icc",
    ] {
        let ColorSignal::Icc(summary) = signal(id)? else {
            return Err(format!("{id} is not read as ICC").into());
        };
        assert!(summary.matrix_shaper(), "{id}");
    }
    assert!(matches!(
        signal("exr16f-display-p3")?,
        ColorSignal::Chromaticities(_)
    ));
    Ok(())
}

#[test]
fn gradient_levels_follow_the_sample_depth() -> TestResult {
    for fixture in fixtures::all()? {
        let levels = fixture.gradient_levels;
        match fixture.sample_type {
            SampleType::U8 => assert!((10..=16).contains(&levels), "{}: {levels}", fixture.id),
            SampleType::U16 | SampleType::F32 => assert_eq!(levels, 256, "{}", fixture.id),
            SampleType::F16 => assert!(levels > 100, "{}: {levels}", fixture.id),
        }
    }
    Ok(())
}

#[test]
fn hdr_and_float_charts_go_above_reference_white() -> TestResult {
    let pq = fixture("png16-rec2020-pq-cicp")?;
    let peak = pq
        .patches
        .iter()
        .map(|p| Primaries::Rec2020.luminance(p.working))
        .fold(0.0, f64::max);
    assert!((peak - 40.0).abs() < 0.01, "PQ peak {peak}");
    for id in [
        "png16-rec2020-hlg-cicp",
        "tiff32f-linear-srgb-icc",
        "exr16f-display-p3",
    ] {
        assert!(fixture(id)?.patches.iter().filter(|p| p.hdr).count() >= 8, "{id}");
    }
    let float = fixture("tiff32f-linear-srgb-icc")?;
    assert!(
        float.stored_signals().iter().flatten().any(|&v| v < 0.0),
        "negative components are stored"
    );
    assert!(fixture("png16-srgb")?.patches.iter().all(|p| !p.hdr));
    Ok(())
}

#[test]
fn pro_photo_white_maps_to_working_white() -> TestResult {
    let white = mul_vec(&SourcePrimaries::ProPhoto.to_working()?, [1.0; 3]);
    for channel in white {
        assert!((channel - 1.0).abs() < 2e-4, "{white:?}");
    }
    let tiff = fixture("tiff16-prophoto-icc")?;
    assert_eq!(tiff.container, Container::Tiff);
    // A saturated ProPhoto green lies outside Rec.2020: the working value keeps a negative component.
    // Patch 17: full green, after the sixteen greys and full red.
    let green = tiff
        .patches
        .iter()
        .find(|p| p.index == 17)
        .ok_or("no green patch")?;
    assert!(green.working.iter().any(|&c| c < 0.0), "{:?}", green.working);
    Ok(())
}

fn map(image: &WorkingImage, f: impl Fn(Rgb) -> Rgb) -> WorkingImage {
    WorkingImage {
        pixels: image.pixels.iter().copied().map(f).collect(),
        ..image.clone()
    }
}

#[test]
fn eight_bit_decoding_loses_gradient_levels() -> TestResult {
    let fixture = fixture("png16-srgb")?;
    let exact = reference::decode(&fixture)?;
    let to_rec2020 = atlas_color_core::primaries::conversion(Primaries::Srgb, Primaries::Rec2020);
    let from_rec2020 = atlas_color_core::primaries::conversion(Primaries::Rec2020, Primaries::Srgb);
    let eight_bit = map(&exact, |rgb| {
        let srgb = mul_vec(&from_rec2020, rgb)
            .map(|c| atlas_color_core::transfer::srgb_oetf(c.clamp(0.0, 1.0)))
            .map(|v| (v * 255.0).round() / 255.0)
            .map(atlas_color_core::transfer::srgb_eotf);
        mul_vec(&to_rec2020, srgb)
    });
    let result = measure(&fixture, &eight_bit)?;
    assert!(!result.keeps_gradient_levels);
    assert!(result.gradient_levels < 20, "{}", result.gradient_levels);
    assert!(
        result.passes_delta_e2000,
        "8-bit rounding alone stays under ΔE 1: {}",
        result.max_delta_e2000
    );
    Ok(())
}

#[test]
fn clipping_highlights_fails_the_luminance_check() -> TestResult {
    let fixture = fixture("png16-rec2020-pq-cicp")?;
    let clipped = map(&reference::decode(&fixture)?, |rgb| rgb.map(|c| c.min(1.0)));
    let result = measure(&fixture, &clipped)?;
    assert_eq!(result.passes_luminance, Some(false));
    assert!(result.max_luminance_error.unwrap_or(0.0) > 0.9);
    Ok(())
}

#[test]
fn a_wrong_size_is_an_error() -> TestResult {
    let fixture = fixture("png8-srgb")?;
    let image = WorkingImage {
        width: 2,
        height: 2,
        pixels: vec![[0.0; 3]; 4],
    };
    assert!(matches!(
        measure(&fixture, &image),
        Err(FixtureError::Dimensions { .. })
    ));
    Ok(())
}
