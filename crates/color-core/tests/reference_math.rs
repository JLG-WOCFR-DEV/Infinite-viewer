//! Reference colour math (ADR 0035), checked against published values: IEC 61966-2-1, BT.2100, BT.2408 and the
//! CIEDE2000 test data of Sharma, Wu and Dalal (2005).

use atlas_color_core::ColorPrimaries;
use atlas_color_core::eetf::{Bt2390Eetf, soft_clip};
use atlas_color_core::lab::{delta_e2000, lab_from_linear, xyz_to_lab};
use atlas_color_core::matrix::{IDENTITY, invert, mul, mul_vec};
use atlas_color_core::primaries::{D65_XY, Primaries, conversion, xy_to_xyz};
use atlas_color_core::transfer::{
    HLG_NOMINAL_PEAK_NITS, REFERENCE_WHITE_NITS, SignalTransfer, display_nits_to_hlg, hlg_inverse_oetf,
    hlg_oetf, hlg_system_gamma, hlg_to_display_nits, pq_eotf_nits, pq_inverse_eotf, srgb_eotf, srgb_oetf,
};

const ALL_PRIMARIES: [Primaries; 3] = [Primaries::Srgb, Primaries::DisplayP3, Primaries::Rec2020];

fn close(actual: f64, expected: f64, tolerance: f64) -> bool {
    (actual - expected).abs() <= tolerance
}

fn close3(actual: [f64; 3], expected: [f64; 3], tolerance: f64) -> bool {
    actual.iter().zip(expected).all(|(a, e)| close(*a, e, tolerance))
}

fn eetf(source_peak_nits: f64, target_peak_nits: f64) -> Result<Bt2390Eetf, String> {
    Bt2390Eetf::new(source_peak_nits, target_peak_nits)
        .ok_or_else(|| format!("valid peaks {source_peak_nits} -> {target_peak_nits} were rejected"))
}

#[test]
fn srgb_matrix_matches_iec_61966() {
    let m = Primaries::Srgb.rgb_to_xyz();
    assert!(close(m[0][0], 0.4124, 1e-3));
    assert!(close(m[1][1], 0.7152, 1e-3));
    assert!(close(m[2][2], 0.9505, 1e-3));
}

#[test]
fn every_primaries_matrix_maps_white_to_d65_and_inverts() {
    let d65 = xy_to_xyz(D65_XY);
    for primaries in ALL_PRIMARIES {
        let white = mul_vec(&primaries.rgb_to_xyz(), [1.0; 3]);
        for (channel, expected) in white.iter().zip(d65) {
            assert!(close(*channel, expected, 1e-12), "{primaries:?} white {white:?}");
        }
        assert!(close(primaries.luminance([1.0; 3]), 1.0, 1e-12));
        let product = mul(&primaries.xyz_to_rgb(), &primaries.rgb_to_xyz());
        for (row, identity_row) in product.iter().zip(IDENTITY) {
            for (cell, expected) in row.iter().zip(identity_row) {
                assert!(close(*cell, expected, 1e-12), "{primaries:?} {product:?}");
            }
        }
    }
}

#[test]
fn singular_matrix_has_no_inverse() {
    assert!(invert(&[[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 1.0]]).is_none());
    assert!(invert(&[[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).is_none());
}

#[test]
fn conversion_round_trips_and_keeps_out_of_gamut_values() {
    for from in ALL_PRIMARIES {
        for to in ALL_PRIMARIES {
            let colour = [0.8, 0.3, 0.05];
            let back = mul_vec(&conversion(to, from), mul_vec(&conversion(from, to), colour));
            for (channel, expected) in back.iter().zip(colour) {
                assert!(close(*channel, expected, 1e-12), "{from:?} -> {to:?}: {back:?}");
            }
        }
    }
    // Display P3 red lies just outside Rec.2020 in blue (phase 0 fidelity spike). The conversion must keep the
    // negative component instead of clamping it, which is the moxcms defect the spike found.
    let red = mul_vec(
        &conversion(Primaries::DisplayP3, Primaries::Rec2020),
        [1.0, 0.0, 0.0],
    );
    assert!(red[2] < 0.0 && close(red[2], -0.0012, 5e-4), "{red:?}");
    // sRGB is inside Rec.2020, so no component goes negative.
    let srgb_red = mul_vec(&conversion(Primaries::Srgb, Primaries::Rec2020), [1.0, 0.0, 0.0]);
    assert!(srgb_red.iter().all(|channel| *channel >= 0.0), "{srgb_red:?}");
}

#[test]
fn cicp_primaries_and_metadata_mapping() {
    assert_eq!(Primaries::from_cicp(1), Some(Primaries::Srgb));
    assert_eq!(Primaries::from_cicp(9), Some(Primaries::Rec2020));
    assert_eq!(Primaries::from_cicp(12), Some(Primaries::DisplayP3));
    assert_eq!(Primaries::from_cicp(2), None);
    for primaries in ALL_PRIMARIES {
        assert_eq!(
            Primaries::try_from(ColorPrimaries::from(primaries)),
            Ok(primaries)
        );
    }
    assert_eq!(
        Primaries::try_from(ColorPrimaries::Unknown),
        Err(ColorPrimaries::Unknown)
    );
}

#[test]
fn srgb_transfer_round_trips_and_mirrors_negative_values() {
    for value in [-0.5, -0.01, 0.0, 0.002, 0.04, 0.2, 0.5, 1.0, 2.5] {
        assert!(close(srgb_eotf(srgb_oetf(value)), value, 1e-12), "{value}");
    }
    assert!(close(srgb_eotf(-0.5), -srgb_eotf(0.5), 1e-15));
    assert!(close(srgb_oetf(0.18), 0.4613, 1e-4));
}

#[test]
fn pq_round_trips_and_hits_reference_points() {
    for nits in [0.005, 1.0, 100.0, 203.0, 1000.0, 10_000.0] {
        let back = pq_eotf_nits(pq_inverse_eotf(nits));
        assert!((back - nits).abs() / nits < 1e-9, "{nits} -> {back}");
    }
    // BT.2408: 203 cd/m² is about 58 % PQ.
    assert!(close(pq_inverse_eotf(203.0), 0.5807, 1e-3));
    assert!(close(pq_inverse_eotf(10_000.0), 1.0, 1e-12));
    assert!(close(pq_eotf_nits(0.0), 0.0, 1e-12));
}

#[test]
fn hlg_reference_white_is_203_nits_at_75_percent() {
    assert!(close(hlg_system_gamma(1000.0), 1.2, 1e-12));
    for scene in [0.0, 0.01, 1.0 / 12.0, 0.25, 0.5, 1.0] {
        assert!(close(hlg_inverse_oetf(hlg_oetf(scene)), scene, 1e-12), "{scene}");
    }
    let nits = hlg_to_display_nits([0.75; 3], HLG_NOMINAL_PEAK_NITS)[1];
    assert!(close(nits, 203.0, 2.0), "{nits}");
    let back = display_nits_to_hlg([nits; 3], HLG_NOMINAL_PEAK_NITS);
    assert!(close(back[0], 0.75, 1e-9));
    assert!(close3(
        display_nits_to_hlg([0.0; 3], HLG_NOMINAL_PEAK_NITS),
        [0.0; 3],
        0.0
    ));
}

#[test]
fn cicp_transfer_mapping() {
    assert_eq!(SignalTransfer::from_cicp(13), Some(SignalTransfer::Srgb));
    assert_eq!(SignalTransfer::from_cicp(8), Some(SignalTransfer::Linear));
    for code in [1, 6, 14, 15] {
        assert_eq!(SignalTransfer::from_cicp(code), Some(SignalTransfer::Bt1886));
    }
    assert_eq!(SignalTransfer::from_cicp(16), Some(SignalTransfer::Pq));
    assert_eq!(SignalTransfer::from_cicp(18), Some(SignalTransfer::Hlg));
    assert_eq!(SignalTransfer::from_cicp(2), None);
}

#[test]
fn signal_transfers_place_reference_white_at_one() {
    let pq_white = pq_inverse_eotf(REFERENCE_WHITE_NITS);
    for primaries in ALL_PRIMARIES {
        let pq = SignalTransfer::Pq.to_linear(primaries, [pq_white; 3]);
        let hlg = SignalTransfer::Hlg.to_linear(primaries, [0.75; 3]);
        for channel in pq {
            assert!(close(channel, 1.0, 1e-9), "PQ {primaries:?} {pq:?}");
        }
        for channel in hlg {
            assert!(close(channel, 1.0, 1e-2), "HLG {primaries:?} {hlg:?}");
        }
    }
    assert!(close3(
        SignalTransfer::Linear.to_linear(Primaries::Srgb, [0.2, 1.5, -0.1]),
        [0.2, 1.5, -0.1],
        0.0
    ));
    assert!(close(
        SignalTransfer::Bt1886.to_linear(Primaries::Srgb, [0.5; 3])[0],
        0.5f64.powf(2.4),
        1e-15
    ));
    assert!(close(
        SignalTransfer::Srgb.to_linear(Primaries::Srgb, [1.0; 3])[1],
        1.0,
        1e-12
    ));
}

#[test]
fn ciede2000_matches_sharma_reference_pairs() {
    // Pairs 1, 2, 3, 7, 17, 25 and 34 of the Sharma, Wu and Dalal test data.
    let cases = [
        ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
        ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
        ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
        ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
        ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
        ([60.2574, -34.0099, 36.2677], [60.4626, -34.1751, 39.4387], 1.2644),
        ([2.0776, 0.0795, -1.1350], [0.9033, -0.0636, -0.5514], 0.9082),
    ];
    for (a, b, expected) in cases {
        assert!(
            close(delta_e2000(a, b), expected, 1e-4),
            "{a:?} {b:?}: {}",
            delta_e2000(a, b)
        );
        assert!(
            close(delta_e2000(b, a), expected, 1e-4),
            "not symmetric for {a:?} {b:?}"
        );
    }
    assert!(close(
        delta_e2000([42.0, 10.0, -5.0], [42.0, 10.0, -5.0]),
        0.0,
        1e-12
    ));
}

#[test]
fn reference_white_is_lab_100_neutral() {
    for primaries in ALL_PRIMARIES {
        let lab = lab_from_linear(primaries, [1.0; 3]);
        assert!(
            close(lab[0], 100.0, 1e-9) && close(lab[1], 0.0, 1e-9) && close(lab[2], 0.0, 1e-9),
            "{lab:?}"
        );
    }
    assert!(close(xyz_to_lab([0.0; 3])[0], 0.0, 1e-12));
}

#[test]
fn eetf_rejects_invalid_peaks() {
    assert!(Bt2390Eetf::new(1000.0, 203.0).is_some());
    for (source, target) in [
        (0.0, 203.0),
        (1000.0, -1.0),
        (f64::NAN, 203.0),
        (1000.0, f64::INFINITY),
    ] {
        assert!(Bt2390Eetf::new(source, target).is_none(), "{source} {target}");
    }
}

#[test]
fn eetf_is_identity_below_knee_bounded_and_monotonic() -> Result<(), String> {
    let eetf = eetf(1000.0, 203.0)?;
    assert!(close(eetf.apply_nits(10.0), 10.0, 1e-9));
    assert!(eetf.apply_nits(1000.0) <= 203.0 + 1e-6);
    let mut last = 0.0;
    for nits in 1..=1000 {
        let mapped = eetf.apply_nits(f64::from(nits));
        assert!(mapped >= last, "not monotonic at {nits}");
        last = mapped;
    }
    Ok(())
}

#[test]
fn eetf_is_identity_when_the_target_has_more_headroom() -> Result<(), String> {
    let eetf = eetf(600.0, 1000.0)?;
    assert!(close(eetf.apply_nits(550.0), 550.0, 1e-12));
    Ok(())
}

#[test]
fn eetf_preserves_hue_on_relative_light() -> Result<(), String> {
    let eetf = eetf(1000.0, REFERENCE_WHITE_NITS)?;
    let bright = [3.0, 1.5, 0.6];
    let mapped = eetf.apply_relative(bright);
    assert!(Primaries::Rec2020.luminance(mapped) < Primaries::Rec2020.luminance(bright));
    assert!(close(mapped[0] / mapped[1], bright[0] / bright[1], 1e-12));
    assert!(close(mapped[1] / mapped[2], bright[1] / bright[2], 1e-12));
    assert!(close3(eetf.apply_relative([0.0; 3]), [0.0; 3], 0.0));
    Ok(())
}

#[test]
fn soft_clip_keeps_in_gamut_colours_and_removes_negatives() {
    assert!(close3(
        soft_clip(Primaries::Srgb, [0.2, 0.5, 0.9]),
        [0.2, 0.5, 0.9],
        0.0
    ));
    let p3_red_in_srgb = mul_vec(
        &conversion(Primaries::DisplayP3, Primaries::Srgb),
        [1.0, 0.0, 0.0],
    );
    assert!(p3_red_in_srgb.iter().any(|channel| *channel < 0.0));
    let clipped = soft_clip(Primaries::Srgb, p3_red_in_srgb);
    assert!(
        clipped.iter().all(|channel| (0.0..=1.0).contains(channel)),
        "{clipped:?}"
    );
    assert!(
        clipped[0] > clipped[1] && clipped[0] > clipped[2],
        "hue moved: {clipped:?}"
    );
}
