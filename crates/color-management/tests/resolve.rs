//! Each declaration resolves to the expected conversion and signal, unclamped where the plan requires it.

use std::error::Error;

use atlas_color_core::adaptation::{ICC_D50_XYZ, bradford};
use atlas_color_core::lab::{delta_e2000, lab_from_linear};
use atlas_color_core::matrix::{Mat3, Rgb, mul, mul_vec};
use atlas_color_core::primaries::{D65_XY, Primaries, xy_to_xyz};
use atlas_color_core::transfer::SignalTransfer;
use atlas_color_core::working::{SignalColor, from_primaries};
use color_management::{
    ConversionError, Declaration, FormatDefault, WorkingConversion, already_in_working_space, resolve,
};
use decoded_image::{AssumedColor, ColorSignal};
use moxcms::{
    ColorProfile, LutMultidimensionalType, LutStore, LutWarehouse, Matrix3d, ToneReprCurve, Vector3d, Xyzd,
};

type TestResult = Result<(), Box<dyn Error>>;

const SAMPLES: [Rgb; 6] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.2, 0.5, 0.9],
    [1.0, 1.0, 1.0],
    [0.9, 0.1, 0.1],
];

fn close3(actual: Rgb, expected: Rgb, tolerance: f64) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (a - e).abs() <= tolerance)
}

fn assert_converts_like(conversion: &WorkingConversion, expected: SignalColor, tolerance: f64) -> TestResult {
    for signal in SAMPLES {
        let (actual, expected) = (conversion.to_working(signal)?, expected.to_working(signal));
        assert!(
            close3(actual, expected, tolerance),
            "{signal:?}: {actual:?} vs {expected:?}"
        );
    }
    Ok(())
}

/// Largest ΔE2000 between `conversion` and `expected` over the samples and a grey ramp.
fn max_delta_e(conversion: &WorkingConversion, expected: SignalColor) -> Result<f64, Box<dyn Error>> {
    let ramp = (1..=20).map(|step| [f64::from(step) / 20.0; 3]);
    let mut worst = 0.0_f64;
    for signal in SAMPLES.into_iter().chain(ramp) {
        let actual = lab_from_linear(Primaries::Rec2020, conversion.to_working(signal)?);
        let reference = lab_from_linear(Primaries::Rec2020, expected.to_working(signal));
        worst = worst.max(delta_e2000(actual, reference));
    }
    Ok(worst)
}

fn encoded(profile: &ColorProfile) -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(profile.encode()?)
}

/// Display P3 without its `cicp` tag, so the curves and colorants are what converts.
fn display_p3_profile() -> ColorProfile {
    let mut profile = ColorProfile::new_display_p3();
    profile.cicp = None;
    profile
}

#[test]
fn cicp_code_points_convert_analytically() -> TestResult {
    let resolved = resolve(Declaration::Cicp {
        primaries: 9,
        transfer: 16,
        matrix: 0,
        full_range: true,
    });
    assert!(matches!(resolved.conversion(), WorkingConversion::Signal(_)));
    assert_eq!(
        resolved.signal(),
        ColorSignal::Cicp {
            primaries: 9,
            transfer: 16,
            matrix: 0,
            full_range: true
        }
    );
    assert_converts_like(
        resolved.conversion(),
        SignalColor::new(Primaries::Rec2020, SignalTransfer::Pq),
        1e-12,
    )?;
    // PQ highlights are not clipped: a 1000 cd/m² signal stays near 1000 / 203.
    let highlight = resolved.conversion().to_working([0.751_827; 3])?;
    assert!((highlight[1] - 1000.0 / 203.0).abs() < 0.01, "{highlight:?}");

    // "Unspecified" reads as sRGB for that component; the signal keeps what the file said.
    let unspecified = resolve(Declaration::Cicp {
        primaries: 2,
        transfer: 18,
        matrix: 0,
        full_range: true,
    });
    assert!(matches!(
        unspecified.signal(),
        ColorSignal::Cicp { primaries: 2, .. }
    ));
    assert_converts_like(
        unspecified.conversion(),
        SignalColor::new(Primaries::Srgb, SignalTransfer::Hlg),
        1e-12,
    )?;

    let unsupported = resolve(Declaration::Cicp {
        primaries: 5,
        transfer: 13,
        matrix: 0,
        full_range: true,
    });
    assert_eq!(
        unsupported.signal(),
        ColorSignal::Assumed(AssumedColor::UnsupportedCicp)
    );
    assert_converts_like(
        unsupported.conversion(),
        SignalColor::new(Primaries::Srgb, SignalTransfer::Srgb),
        1e-12,
    )
}

#[test]
fn named_and_default_colours_resolve_to_srgb_or_linear_rec709() -> TestResult {
    let named = resolve(Declaration::NamedSrgb);
    assert_eq!(named.signal(), ColorSignal::NamedSrgb);
    assert_converts_like(
        named.conversion(),
        SignalColor::new(Primaries::Srgb, SignalTransfer::Srgb),
        1e-12,
    )?;
    let default = resolve(Declaration::Absent(FormatDefault::Srgb));
    assert_eq!(default.signal(), ColorSignal::Assumed(AssumedColor::SrgbDefault));
    let exr = resolve(Declaration::Absent(FormatDefault::LinearRec709));
    assert_eq!(
        exr.signal(),
        ColorSignal::Assumed(AssumedColor::LinearRec709Default)
    );
    assert_converts_like(
        exr.conversion(),
        SignalColor::new(Primaries::Srgb, SignalTransfer::Linear),
        1e-12,
    )
}

#[test]
fn chromaticities_convert_linear_samples() -> TestResult {
    let p3 = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]];
    let resolved = resolve(Declaration::Chromaticities(p3));
    let ColorSignal::Chromaticities(stored) = resolved.signal() else {
        return Err(format!("{:?}", resolved.signal()).into());
    };
    assert_eq!(stored.xy(), p3);
    // The f32 chromaticities differ from color-core's f64 constants by rounding only.
    assert_converts_like(
        resolved.conversion(),
        SignalColor::new(Primaries::DisplayP3, SignalTransfer::Linear),
        1e-6,
    )?;
    // HDR values above 1 and negative values are kept.
    let bright = resolved.conversion().to_working([4.0, 4.0, 4.0])?;
    assert!(close3(bright, [4.0; 3], 1e-5), "{bright:?}");
    let negative = resolved.conversion().to_working([-0.1, 0.2, 0.3])?;
    assert!(negative[0] < 0.0, "{negative:?}");

    // Regression: XYZ-encoded primaries put blue at (0, 0); they resolve instead of falling back.
    let xyz = [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [1.0 / 3.0, 1.0 / 3.0]];
    let resolved = resolve(Declaration::Chromaticities(xyz));
    assert!(matches!(resolved.signal(), ColorSignal::Chromaticities(_)));
    // OpenEXR colorimetry is absolute: the scene's D65 white, stored as XYZ, is working white, not adapted from E.
    let white = resolved.conversion().to_working(xy_to_xyz(D65_XY))?;
    assert!(close3(white, [1.0; 3], 1e-6), "{white:?}");

    let mut flat = p3;
    flat[3][1] = 0.0;
    assert_eq!(
        resolve(Declaration::Chromaticities(flat)).signal(),
        ColorSignal::Assumed(AssumedColor::LinearRec709Default)
    );
    Ok(())
}

#[test]
fn matrix_shaper_profiles_convert_without_clipping() -> TestResult {
    let bytes = encoded(&display_p3_profile())?;
    let resolved = resolve(Declaration::Icc(&bytes));
    assert!(matches!(
        resolved.conversion(),
        WorkingConversion::MatrixShaper(_)
    ));
    let ColorSignal::Icc(summary) = resolved.signal() else {
        return Err(format!("{:?}", resolved.signal()).into());
    };
    assert_eq!(summary.byte_len(), bytes.len());
    assert!(summary.matrix_shaper());
    // moxcms derives the colorants with its own D50 and stores them in s15Fixed16: a few 1e-4 from the analytic
    // matrix, a negligible colour difference.
    let worst = max_delta_e(
        resolved.conversion(),
        SignalColor::new(Primaries::DisplayP3, SignalTransfer::Srgb),
    )?;
    assert!(worst < 0.05, "ΔE2000 {worst}");

    // ProPhoto green lies outside Rec.2020: the profile path keeps the negative component.
    let mut pro_photo = ColorProfile::new_pro_photo_rgb();
    pro_photo.cicp = None;
    let bytes = encoded(&pro_photo)?;
    let resolved = resolve(Declaration::Icc(&bytes));
    assert!(matches!(
        resolved.conversion(),
        WorkingConversion::MatrixShaper(_)
    ));
    let green = resolved.conversion().to_working([0.0, 1.0, 0.0])?;
    assert!(green.iter().any(|&c| c < -0.01), "{green:?}");
    let white = resolved.conversion().to_working([1.0; 3])?;
    assert!(close3(white, [1.0; 3], 1e-3), "{white:?}");
    Ok(())
}

#[test]
fn a_cicp_tag_takes_precedence_over_the_curves() -> TestResult {
    let bytes = encoded(&ColorProfile::new_bt2020_pq())?;
    let resolved = resolve(Declaration::Icc(&bytes));
    assert!(matches!(resolved.conversion(), WorkingConversion::Signal(_)));
    assert!(matches!(resolved.signal(), ColorSignal::Icc(_)));
    assert_converts_like(
        resolved.conversion(),
        SignalColor::new(Primaries::Rec2020, SignalTransfer::Pq),
        1e-12,
    )
}

#[test]
fn gray_profiles_apply_their_curve_to_each_channel() -> TestResult {
    let bytes = encoded(&ColorProfile::new_gray_with_gamma(2.2))?;
    let resolved = resolve(Declaration::Icc(&bytes));
    assert!(matches!(
        resolved.conversion(),
        WorkingConversion::MatrixShaper(_)
    ));
    let mid = resolved.conversion().to_working([0.5; 3])?;
    // The gamma is stored as u8.8: 2.2 becomes 563 / 256.
    assert!(close3(mid, [0.5_f64.powf(563.0 / 256.0); 3], 1e-12), "{mid:?}");
    Ok(())
}

#[test]
fn unusable_profiles_fall_back_to_srgb() -> TestResult {
    for bytes in [&b""[..], b"not an ICC profile", &[0; 200]] {
        let resolved = resolve(Declaration::Icc(bytes));
        assert_eq!(resolved.signal(), ColorSignal::Assumed(AssumedColor::UnusableIcc));
        assert_converts_like(
            resolved.conversion(),
            SignalColor::new(Primaries::Srgb, SignalTransfer::Srgb),
            1e-12,
        )?;
    }
    let lab = encoded(&ColorProfile::new_lab())?;
    assert_eq!(
        resolve(Declaration::Icc(&lab)).signal(),
        ColorSignal::Assumed(AssumedColor::UnusableIcc)
    );
    Ok(())
}

/// Display P3 linear RGB → D50 connection space XYZ, as an ICC profile's colorants hold it.
fn display_p3_to_pcs() -> Result<Mat3, Box<dyn Error>> {
    let adapt = bradford(xy_to_xyz(D65_XY), ICC_D50_XYZ).ok_or("no adaptation")?;
    Ok(mul(&adapt, &Primaries::DisplayP3.rgb_to_xyz()))
}

/// A Display P3 profile built only on an `A2B1` table: sRGB `A` curves, a 2×2×2 grid holding the colorant matrix
/// (trilinear and tetrahedral interpolation reproduce a linear map exactly) and identity `B` curves.
fn display_p3_lut_profile() -> Result<ColorProfile, Box<dyn Error>> {
    let to_pcs = display_p3_to_pcs()?;
    let mut clut = Vec::with_capacity(24);
    for red in [0.0, 1.0] {
        for green in [0.0, 1.0] {
            for blue in [0.0, 1.0] {
                for value in mul_vec(&to_pcs, [red, green, blue]) {
                    // A lookup table encodes PCS XYZ with 1.0 at 32768 (ICC.1 6.3.4.2).
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "the D50 XYZ of P3 corners lies in [0, 1], so the encoded value fits in u16"
                    )]
                    let encoded = (value * 32_768.0).round() as u16;
                    clut.push(encoded);
                }
            }
        }
    }
    let srgb = ToneReprCurve::Parametric(vec![2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.040_45]);
    let identity = ToneReprCurve::Lut(Vec::new());
    let mut grid_points = [0; 16];
    grid_points[..3].copy_from_slice(&[2, 2, 2]);
    let table = LutMultidimensionalType {
        num_input_channels: 3,
        num_output_channels: 3,
        grid_points,
        clut: Some(LutStore::Store16(clut)),
        a_curves: vec![srgb.clone(), srgb.clone(), srgb],
        b_curves: vec![identity.clone(), identity.clone(), identity],
        m_curves: Vec::new(),
        matrix: Matrix3d::IDENTITY,
        bias: Vector3d::default(),
    };
    let mut profile = display_p3_profile();
    for colorant in [
        &mut profile.red_colorant,
        &mut profile.green_colorant,
        &mut profile.blue_colorant,
    ] {
        *colorant = Xyzd::default();
    }
    profile.red_trc = None;
    profile.green_trc = None;
    profile.blue_trc = None;
    profile.lut_a_to_b_colorimetric = Some(LutWarehouse::Multidimensional(table));
    Ok(profile)
}

#[test]
fn lookup_table_profiles_convert_through_moxcms_into_rec2020_without_clipping() -> TestResult {
    let bytes = encoded(&display_p3_lut_profile()?)?;
    let parsed = ColorProfile::new_from_slice(&bytes)?;
    assert!(!parsed.is_matrix_shaper() && parsed.lut_a_to_b_colorimetric.is_some());
    let resolved = resolve(Declaration::Icc(&bytes));
    assert!(matches!(resolved.conversion(), WorkingConversion::Lut(_)));
    let ColorSignal::Icc(summary) = resolved.signal() else {
        return Err(format!("{:?}", resolved.signal()).into());
    };
    assert!(!summary.matrix_shaper());
    // moxcms bakes the whole A → CLUT → B chain into a 33-point grid, so the sRGB curve is interpolated in pieces:
    // ΔE2000 0.66 at worst, near black where the curve bends, with moxcms 0.8.1. Exit criterion 3 allows 1.
    let worst = max_delta_e(
        resolved.conversion(),
        SignalColor::new(Primaries::DisplayP3, SignalTransfer::Srgb),
    )?;
    assert!(worst < 0.75, "ΔE2000 {worst}");
    // Saturated P3 colours lie outside sRGB but inside Rec.2020: the conversion keeps them.
    let red = resolved.conversion().to_working([1.0, 0.0, 0.0])?;
    let in_srgb = mul_vec(
        &atlas_color_core::primaries::conversion(Primaries::Rec2020, Primaries::Srgb),
        red,
    );
    assert!(
        in_srgb[0] > 1.2 && in_srgb[1] < -0.03,
        "{in_srgb:?}: P3 red is outside sRGB"
    );
    Ok(())
}

#[test]
fn slices_convert_like_single_pixels() -> TestResult {
    let resolved = resolve(Declaration::NamedSrgb);
    let mut pixels: Vec<f32> = [[0.2_f32, 0.5, 0.9], [1.0, 0.0, 0.0]].concat();
    resolved.conversion().convert(&mut pixels)?;
    let expected = mul_vec(
        &from_primaries(Primaries::Srgb),
        [0.2, 0.5, 0.9].map(atlas_color_core::transfer::srgb_eotf),
    );
    assert!(close3(
        [pixels[0], pixels[1], pixels[2]].map(f64::from),
        expected,
        1e-6
    ));
    assert_eq!(
        resolved.conversion().convert(&mut [0.0; 4]),
        Err(ConversionError::Layout(4))
    );
    let bytes = encoded(&display_p3_lut_profile()?)?;
    let lut = resolve(Declaration::Icc(&bytes));
    let mut pixels = vec![0.2_f32, 0.5, 0.9, 1.0, 1.0, 1.0];
    lut.conversion().convert(&mut pixels)?;
    let single = lut.conversion().to_working([0.2, 0.5, 0.9])?;
    assert!(close3(
        [pixels[0], pixels[1], pixels[2]].map(f64::from),
        single,
        1e-6
    ));
    Ok(())
}

#[test]
fn platform_converted_samples_pass_through_unchanged() -> TestResult {
    let resolved = already_in_working_space(ColorSignal::NamedSrgb);
    assert_eq!(resolved.signal(), ColorSignal::NamedSrgb);
    for signal in [[0.2, 0.5, 0.9], [4.0, -0.1, 1.0]] {
        assert!(close3(resolved.conversion().to_working(signal)?, signal, 1e-15));
    }
    Ok(())
}

#[test]
fn prepared_lookup_tables_match_the_single_pixel_path() -> TestResult {
    let bytes = encoded(&display_p3_lut_profile()?)?;
    let resolved = resolve(Declaration::Icc(&bytes));
    let codes: Vec<u16> = vec![0, 0, 0, 65_535, 0, 0, 13_000, 40_000, 60_000];
    let mut out = vec![0.0; codes.len()];
    resolved
        .conversion()
        .prepare(color_management::SampleKind::U16)
        .convert_row(color_management::Row::U16(&codes), 3, &mut out)?;
    for (pixel, rgb) in codes.as_chunks::<3>().0.iter().zip(out.as_chunks::<3>().0.iter()) {
        let single = resolved
            .conversion()
            .to_working([pixel[0], pixel[1], pixel[2]].map(|c| f64::from(c) / 65_535.0))?;
        assert!(
            close3([rgb[0], rgb[1], rgb[2]].map(f64::from), single, 1e-6),
            "{pixel:?}"
        );
    }
    Ok(())
}

#[test]
fn a_source_names_its_standard_primaries() -> TestResult {
    let cicp = |primaries| Declaration::Cicp {
        primaries,
        transfer: 16,
        matrix: 0,
        full_range: true,
    };
    assert_eq!(resolve(cicp(9)).primaries(), Some(Primaries::Rec2020));
    assert_eq!(resolve(cicp(12)).primaries(), Some(Primaries::DisplayP3));
    assert_eq!(resolve(cicp(2)).primaries(), Some(Primaries::Srgb));
    assert_eq!(resolve(Declaration::NamedSrgb).primaries(), Some(Primaries::Srgb));
    let p3 = encoded(&display_p3_profile())?;
    assert_eq!(
        resolve(Declaration::Icc(&p3)).primaries(),
        Some(Primaries::DisplayP3)
    );
    // A gamut that is none of the three.
    let xyz = Declaration::Chromaticities([[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [0.3127, 0.329]]);
    assert_eq!(resolve(xyz).primaries(), None);
    Ok(())
}
