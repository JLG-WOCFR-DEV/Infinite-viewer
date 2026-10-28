//! ICC profiles: parsed by `moxcms`, converted by `color-core` when the profile is analytic.
//!
//! Precedence follows ICC.1: a supported `cicp` tag first, then the lookup tables (`A2B1`, then `A2B0`) when the
//! profile has them, then the matrix-shaper or gray tags.

use atlas_color_core::matrix::Rgb;
use atlas_color_core::primaries::Primaries;
use atlas_color_core::tone_curve::{ParametricCurve, ToneCurve};
use atlas_color_core::transfer::SignalTransfer;
use atlas_color_core::working::{MatrixShaper, SignalColor};
use moxcms::{ColorProfile, DataColorSpace, Layout, RenderingIntent, ToneReprCurve, TransformOptions, Xyzd};

use crate::{LutConversion, WorkingConversion};

/// The profile cannot convert RGB samples: unreadable, empty, or for another colour space.
pub struct Unusable;

/// The profile's conversion, and whether it is analytic (unclamped) rather than through `moxcms`.
pub fn conversion(bytes: &[u8]) -> Result<(WorkingConversion, bool), Unusable> {
    let profile = ColorProfile::new_from_slice(bytes).map_err(|_| Unusable)?;
    if let Some(colour) = cicp_tag(&profile) {
        return Ok((WorkingConversion::Signal(colour), true));
    }
    match profile.color_space {
        DataColorSpace::Rgb => {
            let table = || lut(&profile).map(|lut| (WorkingConversion::Lut(lut), false));
            let analytic = || {
                matrix_shaper(&profile)
                    .map(|shaper| (WorkingConversion::MatrixShaper(shaper), true))
                    .ok_or(Unusable)
            };
            if has_lookup_tables(&profile) {
                table().or_else(|Unusable| analytic())
            } else {
                analytic().or_else(|Unusable| table())
            }
        }
        DataColorSpace::Gray => {
            let curve = profile.gray_trc.as_ref().and_then(tone_curve).ok_or(Unusable)?;
            Ok((WorkingConversion::MatrixShaper(MatrixShaper::gray(curve)), true))
        }
        _ => Err(Unusable),
    }
}

fn cicp_tag(profile: &ColorProfile) -> Option<SignalColor> {
    let cicp = profile.cicp.as_ref()?;
    let primaries = Primaries::from_cicp(cicp.color_primaries as u8)?;
    let transfer = SignalTransfer::from_cicp(cicp.transfer_characteristics as u8)?;
    Some(SignalColor::new(primaries, transfer))
}

const fn has_lookup_tables(profile: &ColorProfile) -> bool {
    profile.lut_a_to_b_colorimetric.is_some() || profile.lut_a_to_b_perceptual.is_some()
}

fn matrix_shaper(profile: &ColorProfile) -> Option<MatrixShaper> {
    if !profile.is_matrix_shaper() {
        return None;
    }
    let colorants = [
        profile.red_colorant,
        profile.green_colorant,
        profile.blue_colorant,
    ]
    .map(xyz);
    let curves = [&profile.red_trc, &profile.green_trc, &profile.blue_trc];
    let [Some(red), Some(green), Some(blue)] = curves.map(|curve| curve.as_ref().and_then(tone_curve)) else {
        return None;
    };
    MatrixShaper::rgb(colorants, [red, green, blue])
}

const fn xyz(value: Xyzd) -> Rgb {
    [value.x, value.y, value.z]
}

fn tone_curve(curve: &ToneReprCurve) -> Option<ToneCurve> {
    match curve {
        ToneReprCurve::Lut(entries) => Some(ToneCurve::from_curv(entries)),
        ToneReprCurve::Parametric(parameters) => {
            let parameters: Vec<f64> = parameters.iter().copied().map(f64::from).collect();
            ParametricCurve::from_icc(&parameters).map(ToneCurve::Parametric)
        }
    }
}

/// Linear Rec.2020: `moxcms`'s BT.2020 colorants with identity curves and no `cicp` tag to shortcut them.
fn linear_rec2020() -> ColorProfile {
    let mut profile = ColorProfile::new_bt2020();
    for curve in [
        &mut profile.red_trc,
        &mut profile.green_trc,
        &mut profile.blue_trc,
    ] {
        *curve = Some(ToneReprCurve::Lut(Vec::new()));
    }
    profile.cicp = None;
    profile
}

fn lut(profile: &ColorProfile) -> Result<LutConversion, Unusable> {
    let destination = linear_rec2020();
    let options = |rendering_intent| TransformOptions {
        rendering_intent,
        allow_use_cicp_transfer: false,
        prefer_fixed_point: false,
        ..TransformOptions::default()
    };
    // Relative colorimetric keeps in-gamut colours exact; a profile with only a perceptual table uses it.
    [RenderingIntent::RelativeColorimetric, RenderingIntent::Perceptual]
        .into_iter()
        .find_map(|intent| {
            profile
                .create_transform_f32(Layout::Rgb, &destination, Layout::Rgb, options(intent))
                .ok()
        })
        .map(|executor| LutConversion { executor })
        .ok_or(Unusable)
}
