//! Conversions into the working space (phase 2, P2.1): chromatic adaptation, ICC tone curves, CICP-style signals
//! and matrix-shaper profiles, checked against published values and against the existing reference math.

use atlas_color_core::adaptation::{ICC_D50_XYZ, bradford, rgb_to_xyz_for};
use atlas_color_core::matrix::{Mat3, Rgb, mul, mul_vec};
use atlas_color_core::primaries::{D65_XY, Primaries, conversion, xy_to_xyz};
use atlas_color_core::tone_curve::{ParametricCurve, ToneCurve};
use atlas_color_core::transfer::{SignalTransfer, srgb_eotf};
use atlas_color_core::working::{
    MatrixShaper, SignalColor, from_chromaticities, from_chromaticities_absolute, from_icc_pcs,
    from_primaries,
};

type TestResult = Result<(), String>;

const ALL_PRIMARIES: [Primaries; 3] = [Primaries::Srgb, Primaries::DisplayP3, Primaries::Rec2020];
const ALL_TRANSFERS: [SignalTransfer; 5] = [
    SignalTransfer::Srgb,
    SignalTransfer::Linear,
    SignalTransfer::Bt1886,
    SignalTransfer::Pq,
    SignalTransfer::Hlg,
];
/// Signals inside and outside [0, 1]: float sources reach both sides.
const SIGNALS: [f64; 9] = [-0.25, 0.0, 0.002, 0.04, 0.2, 0.5, 0.8, 1.0, 4.9];
/// `ProPhoto` RGB (ROMM, ISO 22028-2) chromaticities, white D50.
const PRO_PHOTO: [[f64; 2]; 4] = [
    [0.7347, 0.2653],
    [0.1596, 0.8404],
    [0.0366, 0.0001],
    [0.3457, 0.3585],
];

fn close3(actual: Rgb, expected: Rgb, tolerance: f64) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (a - e).abs() <= tolerance)
}

fn close_matrix(actual: &Mat3, expected: &Mat3, tolerance: f64) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(a, e)| close3(*a, *e, tolerance))
}

/// sRGB as an ICC `para` type 3 curve, the form sRGB profiles store.
fn srgb_parametric() -> Result<ToneCurve, String> {
    ParametricCurve::from_icc(&[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.040_45])
        .map(ToneCurve::Parametric)
        .ok_or_else(|| "sRGB parameters refused".to_owned())
}

/// D50-adapted colorants of `primaries`, as an ICC profile stores them in `rXYZ`, `gXYZ` and `bXYZ`.
fn icc_colorants(to_xyz: &Mat3, white: Rgb) -> Result<[Rgb; 3], String> {
    let adapt = bradford(white, ICC_D50_XYZ).ok_or("no adaptation to D50")?;
    let to_pcs = mul(&adapt, to_xyz);
    Ok([0, 1, 2].map(|column| [to_pcs[0][column], to_pcs[1][column], to_pcs[2][column]]))
}

#[test]
fn bradford_matches_the_published_d50_to_d65_matrix() -> TestResult {
    // Lindbloom's Bradford D50 → D65 matrix, with his whites D50 = (0.96422, 1, 0.82521), D65 = (0.95047, 1, 1.08883).
    let published = [
        [0.955_576_6, -0.023_039_3, 0.063_163_6],
        [-0.028_289_5, 1.009_941_6, 0.021_007_7],
        [0.012_298_2, -0.020_483_0, 1.329_909_8],
    ];
    let lindbloom = bradford([0.964_22, 1.0, 0.825_21], [0.950_47, 1.0, 1.088_83]).ok_or("no adaptation")?;
    assert!(close_matrix(&lindbloom, &published, 1e-6), "{lindbloom:?}");
    let d65 = xy_to_xyz(D65_XY);
    let adapt = bradford(ICC_D50_XYZ, d65).ok_or("no adaptation")?;
    assert!(close3(mul_vec(&adapt, ICC_D50_XYZ), d65, 1e-12));
    assert_eq!(bradford(d65, d65), Some(atlas_color_core::matrix::IDENTITY));
    assert_eq!(bradford([0.0; 3], d65), None);
    assert_eq!(bradford([f64::NAN, 1.0, 1.0], d65), None);
    Ok(())
}

#[test]
fn chromaticities_reproduce_the_named_primaries() -> TestResult {
    for primaries in ALL_PRIMARIES {
        let from_xy = rgb_to_xyz_for(primaries.chromaticities()).ok_or("refused")?;
        assert!(
            close_matrix(&from_xy, &primaries.rgb_to_xyz(), 1e-12),
            "{primaries:?}"
        );
        let to_working = from_chromaticities(primaries.chromaticities()).ok_or("refused")?;
        assert!(
            close_matrix(&to_working, &from_primaries(primaries), 1e-12),
            "{primaries:?}"
        );
    }
    let [red, green, _, white] = Primaries::Srgb.chromaticities();
    assert_eq!(
        rgb_to_xyz_for([red, green, red, white]),
        None,
        "dependent primaries"
    );
    assert_eq!(
        rgb_to_xyz_for([red, green, blue_of_srgb(), [0.3, 0.0]]),
        None,
        "white y = 0"
    );
    assert_eq!(rgb_to_xyz_for([red, green, [f64::INFINITY, 0.1], white]), None);
    Ok(())
}

const fn blue_of_srgb() -> [f64; 2] {
    Primaries::Srgb.chromaticities()[2]
}

#[test]
fn xyz_encoded_primaries_with_a_zero_y_are_accepted() -> TestResult {
    // Regression: OpenEXR's XYZ test images declare R, G, B on the X, Y, Z axes, the last at xy (0, 0), with
    // white E. Refusing y = 0 sent them to the Rec.709 default.
    let third = 1.0 / 3.0;
    let xyz = [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [third, third]];
    let to_xyz = rgb_to_xyz_for(xyz).ok_or("XYZ primaries refused")?;
    assert!(
        close_matrix(&to_xyz, &atlas_color_core::matrix::IDENTITY, 1e-12),
        "{to_xyz:?}"
    );
    let to_working = from_chromaticities(xyz).ok_or("refused")?;
    let expected = mul(
        &Primaries::Rec2020.xyz_to_rgb(),
        &bradford(xy_to_xyz([third, third]), xy_to_xyz(D65_XY)).ok_or("no adaptation")?,
    );
    assert!(close_matrix(&to_working, &expected, 1e-12));
    // White E maps to working white.
    assert!(close3(mul_vec(&to_working, [1.0; 3]), [1.0; 3], 1e-12));
    Ok(())
}

#[test]
fn absolute_chromaticities_keep_the_scene_white() -> TestResult {
    // OpenEXR semantics: XYZ-encoded data under a nominal white E is the absolute XYZ of the scene, so D65 white
    // stays working white and no adaptation tints it.
    let third = 1.0 / 3.0;
    let xyz = from_chromaticities_absolute([[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [third, third]])
        .ok_or("refused")?;
    assert!(close_matrix(&xyz, &Primaries::Rec2020.xyz_to_rgb(), 1e-12));
    assert!(close3(mul_vec(&xyz, xy_to_xyz(D65_XY)), [1.0; 3], 1e-12));
    for primaries in ALL_PRIMARIES {
        let absolute = from_chromaticities_absolute(primaries.chromaticities()).ok_or("refused")?;
        assert!(
            close_matrix(&absolute, &from_primaries(primaries), 1e-12),
            "{primaries:?}"
        );
    }
    Ok(())
}

#[test]
fn a_d50_white_is_adapted_to_working_white() -> TestResult {
    // ProPhoto white is D50: its RGB white must land on working white, not on a yellowish D50 white.
    let to_working = from_chromaticities(PRO_PHOTO).ok_or("refused")?;
    let white = mul_vec(&to_working, [1.0; 3]);
    assert!(close3(white, [1.0; 3], 1e-12), "{white:?}");
    // The ICC connection space white maps to working white too.
    let pcs_white = mul_vec(&from_icc_pcs(), ICC_D50_XYZ);
    assert!(close3(pcs_white, [1.0; 3], 1e-12), "{pcs_white:?}");
    Ok(())
}

#[test]
fn parametric_curves_cover_the_five_icc_function_types() -> TestResult {
    let srgb = srgb_parametric()?;
    for signal in SIGNALS {
        assert!(
            (srgb.eval(signal) - srgb_eotf(signal)).abs() < 1e-12,
            "sRGB at {signal}"
        );
    }
    let gamma = ParametricCurve::from_icc(&[2.2])
        .map(ToneCurve::Parametric)
        .ok_or("type 0")?;
    assert!((gamma.eval(0.5) - 0.5_f64.powf(2.2)).abs() < 1e-15);
    assert!(
        (gamma.eval(3.0) - 3.0_f64.powf(2.2)).abs() < 1e-12,
        "extended above 1"
    );
    assert!(
        (gamma.eval(-0.5) + 0.5_f64.powf(2.2)).abs() < 1e-15,
        "mirrored below 0"
    );
    // Type 1: zero below -b/a. Type 2: offset c on both sides.
    let type1 = ParametricCurve::from_icc(&[2.0, 2.0, -0.5])
        .map(ToneCurve::Parametric)
        .ok_or("type 1")?;
    assert!(type1.eval(0.1).abs() < 1e-15);
    assert!((type1.eval(0.5) - 0.25).abs() < 1e-15);
    let type2 = ParametricCurve::from_icc(&[2.0, 2.0, -0.5, 0.1])
        .map(ToneCurve::Parametric)
        .ok_or("type 2")?;
    assert!((type2.eval(0.1) - 0.1).abs() < 1e-15);
    assert!((type2.eval(0.5) - 0.35).abs() < 1e-15);
    // Type 4: offsets e and f.
    let type4 = ParametricCurve::from_icc(&[1.0, 1.0, 0.0, 2.0, 0.5, 0.25, 0.0])
        .map(ToneCurve::Parametric)
        .ok_or("type 4")?;
    assert!((type4.eval(0.25) - 0.5).abs() < 1e-15);
    assert!((type4.eval(0.75) - 1.0).abs() < 1e-15);
    for refused in [&[][..], &[1.0, 2.0], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[f64::NAN]] {
        assert_eq!(ParametricCurve::from_icc(refused), None, "{refused:?}");
    }
    assert_eq!(ParametricCurve::from_icc(&[2.0, 0.0, 1.0]), None, "a = 0");
    Ok(())
}

#[test]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the table entries are rounded values in [0, 65535]"
)]
fn sampled_curves_interpolate_and_extend_past_white() {
    assert_eq!(ToneCurve::from_curv(&[]), ToneCurve::Identity);
    assert_eq!(ToneCurve::from_curv(&[0x01CD]), ToneCurve::Gamma(461.0 / 256.0));
    // A 256-entry linear table, as a linear-light profile stores it: highlights stay linear instead of clipping.
    let linear: Vec<u16> = (0..=255_u16).map(|v| v * 257).collect();
    let linear = ToneCurve::from_curv(&linear);
    for signal in SIGNALS {
        assert!(
            (linear.eval(signal) - signal).abs() < 1e-12,
            "linear table at {signal}"
        );
    }
    // A 1024-entry sRGB table interpolates within 16-bit precision.
    let entries: Vec<u16> = (0..1024_u32)
        .map(|i| {
            let v = srgb_eotf(f64::from(i) / 1023.0) * f64::from(u16::MAX);
            v.round() as u16
        })
        .collect();
    let srgb = ToneCurve::from_curv(&entries);
    for signal in [0.003, 0.2, 0.5, 0.97] {
        assert!((srgb.eval(signal) - srgb_eotf(signal)).abs() < 3e-5, "{signal}");
    }
}

#[test]
fn signal_colour_matches_the_reference_transfers() {
    for primaries in ALL_PRIMARIES {
        for transfer in ALL_TRANSFERS {
            // `SignalTransfer::to_linear` converts HLG signals between primaries; only Rec.2020 HLG is comparable.
            if transfer == SignalTransfer::Hlg && primaries != Primaries::Rec2020 {
                continue;
            }
            let colour = SignalColor::new(primaries, transfer);
            assert_eq!(colour.transfer(), transfer);
            for signal in SIGNALS {
                let signal = [signal, 0.3, 0.9_f64.min(signal.abs())];
                let expected = mul_vec(
                    &conversion(primaries, Primaries::Rec2020),
                    transfer.to_linear(primaries, signal),
                );
                let actual = colour.to_working(signal);
                let scale = expected.iter().fold(1.0_f64, |m, v| m.max(v.abs()));
                assert!(
                    close3(actual, expected, 1e-9 * scale),
                    "{primaries:?} {transfer:?} {signal:?}: {actual:?} vs {expected:?}"
                );
            }
        }
    }
}

#[test]
fn matrix_shaper_profiles_convert_without_clipping() -> TestResult {
    // A Display P3 profile: D50-adapted colorants and sRGB curves, as Apple's profile stores them.
    let p3 = MatrixShaper::rgb(
        icc_colorants(&Primaries::DisplayP3.rgb_to_xyz(), xy_to_xyz(D65_XY))?,
        [srgb_parametric()?, srgb_parametric()?, srgb_parametric()?],
    )
    .ok_or("P3 refused")?;
    let reference = SignalColor::new(Primaries::DisplayP3, SignalTransfer::Srgb);
    for signal in [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.2, 0.5, 0.9],
        [1.0; 3],
        [2.0, 1.0, 0.5],
    ] {
        let (actual, expected) = (p3.to_working(signal), reference.to_working(signal));
        assert!(
            close3(actual, expected, 1e-12),
            "{signal:?}: {actual:?} vs {expected:?}"
        );
    }

    // ProPhoto green lies outside Rec.2020: the working value keeps its negative component.
    let pro_photo_to_xyz = rgb_to_xyz_for(PRO_PHOTO).ok_or("ProPhoto refused")?;
    let pro_photo = MatrixShaper::rgb(
        icc_colorants(&pro_photo_to_xyz, xy_to_xyz(PRO_PHOTO[3]))?,
        [
            ToneCurve::Gamma(1.8),
            ToneCurve::Gamma(1.8),
            ToneCurve::Gamma(1.8),
        ],
    )
    .ok_or("ProPhoto refused")?;
    let green = pro_photo.to_working([0.0, 1.0, 0.0]);
    let expected = mul_vec(&from_chromaticities(PRO_PHOTO).ok_or("refused")?, [0.0, 1.0, 0.0]);
    // The profile adapts through ICC's rounded D50, the chromaticities through ROMM's exact D50 xy.
    assert!(close3(green, expected, 1e-3), "{green:?} vs {expected:?}");
    assert!(green.iter().any(|&c| c < -0.01), "{green:?}");
    assert!(close3(pro_photo.to_working([1.0; 3]), [1.0; 3], 1e-12));

    let gray = MatrixShaper::gray(ToneCurve::Gamma(2.2));
    assert!(close3(gray.to_working([1.0; 3]), [1.0; 3], 1e-15));
    assert!(close3(gray.to_working([0.5; 3]), [0.5_f64.powf(2.2); 3], 1e-15));

    let identity = [ToneCurve::Identity, ToneCurve::Identity, ToneCurve::Identity];
    assert_eq!(
        MatrixShaper::rgb([[0.4, 0.2, 0.0]; 3], identity.clone()),
        None,
        "singular"
    );
    assert_eq!(
        MatrixShaper::rgb([[f64::NAN, 0.2, 0.0], [0.3, 0.6, 0.1], [0.1, 0.1, 0.7]], identity),
        None
    );
    Ok(())
}
