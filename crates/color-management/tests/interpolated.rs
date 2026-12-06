//! The interpolated curve of float signals (lot B3) against the curve itself, in steps of the working image's
//! f16.

use atlas_color_core::primaries::Primaries;
use atlas_color_core::transfer::SignalTransfer;
use atlas_color_core::working::SignalColor;
use color_management::{InterpolatedCurve, Row, SampleKind, WorkingConversion};
use half::f16;

/// The transfers that act on each channel alone and are not linear.
const TRANSFERS: [SignalTransfer; 3] = [SignalTransfer::Srgb, SignalTransfer::Bt1886, SignalTransfer::Pq];
/// Intervals of the curve's table.
const INTERVALS: u32 = 1 << 14;

/// The distance from `value` to the next f16 above it in magnitude: 2⁻²⁴ in the subnormals, 2⁻¹⁰ of the
/// power of two below `value` otherwise.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the exponent of a finite f64, far inside i32"
)]
fn f16_step(value: f64) -> f64 {
    if value.abs() < 2.0_f64.powi(-14) {
        2.0_f64.powi(-24)
    } else {
        2.0_f64.powi(value.abs().log2().floor() as i32 - 10)
    }
}

/// Signal `index` of `count` + 1 evenly spaced over [0, 1].
#[allow(clippy::cast_precision_loss, reason = "counts below 2^24 are exact in f32")]
fn signal(index: u32, count: u32) -> f32 {
    index as f32 / count as f32
}

fn curve(transfer: SignalTransfer) -> impl Fn(f64) -> f64 {
    let colour = SignalColor::new(Primaries::Srgb, transfer);
    move |signal| colour.channel_to_linear(signal).unwrap_or(signal)
}

/// Sixteen signals per interval of the table: the sampled points, the middle of each interval, where a linear
/// interpolation is furthest from a curve, and signals in between.
#[test]
fn the_interpolation_stays_within_a_fiftieth_of_an_f16_step() -> Result<(), String> {
    for transfer in TRANSFERS {
        let exact = curve(transfer);
        let interpolated = InterpolatedCurve::new(&exact);
        let count = 16 * INTERVALS;
        let mut worst = 0.0_f64;
        for index in 0..=count {
            let signal = signal(index, count);
            let reference = exact(f64::from(signal));
            let value = interpolated
                .eval(signal)
                .ok_or_else(|| format!("{transfer:?}: no value at {signal}"))?;
            worst = worst.max((f64::from(value) - reference).abs() / f16_step(reference));
        }
        assert!(worst <= 0.02, "{transfer:?}: {worst:.4} of an f16 step at worst");
    }
    Ok(())
}

#[test]
fn the_ends_are_the_curve_itself_and_the_outside_is_left_to_the_caller() {
    for transfer in TRANSFERS {
        let exact = curve(transfer);
        let interpolated = InterpolatedCurve::new(&exact);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the reference rounded to f32, as the table holds it"
        )]
        let (zero, one) = (exact(0.0) as f32, exact(1.0) as f32);
        assert_eq!(interpolated.eval(0.0), Some(zero), "{transfer:?}");
        assert_eq!(interpolated.eval(1.0), Some(one), "{transfer:?}");
        for outside in [
            -0.0001_f32,
            1.0001,
            -3.0,
            49.0,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ] {
            assert_eq!(interpolated.eval(outside), None, "{transfer:?} at {outside}");
        }
    }
}

/// What a value may lose against the one before it: the rounding of one f32 operation.
const TOLERATED: f32 = 2.0f32.mul_add(-f32::EPSILON, 1.0);

/// A larger signal never reads as a smaller light by more than the rounding of one f32 operation.
#[test]
fn the_interpolation_does_not_fold_back() {
    for transfer in TRANSFERS {
        let interpolated = InterpolatedCurve::new(curve(transfer));
        let count = 64 * INTERVALS;
        let mut previous = 0.0_f32;
        for index in 0..=count {
            let value = interpolated.eval(signal(index, count)).unwrap_or(f32::NAN);
            assert!(
                value >= previous * TOLERATED,
                "{transfer:?}: {value} after {previous} at {index}"
            );
            previous = value;
        }
    }
}

/// A pseudo-random signal in [0, 1), from a linear congruential generator: the same on every run.
fn next_signal(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "24 high bits of the state, exact in f32"
    )]
    let signal = (*state >> 40) as f32 / (1_u64 << 24) as f32;
    signal
}

/// What the working image holds for one row of float signals: f16, as `media-decode` rounds it.
fn as_f16(values: &[f32]) -> Vec<f16> {
    values.iter().map(|&value| f16::from_f32(value)).collect()
}

/// The conversion as it was before the interpolated curve: the signal's own curve on every sample, then the same
/// matrix in the same f32 arithmetic.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the f64 reference rounded to the f32 the working image is computed in"
)]
fn with_the_curve_itself(colour: SignalColor, signals: &[f32]) -> Vec<f32> {
    let matrix = colour.matrix().map(|row| row.map(|weight| weight as f32));
    signals
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|pixel| {
            let linear = [0, 1, 2].map(|c| {
                colour
                    .channel_to_linear(f64::from(pixel[c]))
                    .map_or(pixel[c], |light| light as f32)
            });
            matrix.map(|weights| {
                weights[2].mul_add(linear[2], weights[1].mul_add(linear[1], weights[0] * linear[0]))
            })
        })
        .collect()
}

/// What changes in the image: for a hundred thousand random float pixels per signal, the f16 the working image
/// holds is the one the curve itself gives, or its neighbour for fewer than 1 value in 2 000 (57 of 300 000 at
/// worst when this was written). Never further.
#[test]
fn the_working_image_moves_by_one_f16_step_at_most_and_rarely() -> Result<(), Box<dyn std::error::Error>> {
    let pixels = 100_000;
    for transfer in TRANSFERS {
        for primaries in [Primaries::Srgb, Primaries::DisplayP3, Primaries::Rec2020] {
            let colour = SignalColor::new(primaries, transfer);
            let mut state = 0x2026_1111_u64;
            let signals: Vec<f32> = (0..pixels * 3).map(|_| next_signal(&mut state)).collect();
            let conversion = WorkingConversion::Signal(colour);
            let mut converted = vec![0.0_f32; signals.len()];
            conversion
                .prepare(SampleKind::Float)
                .convert_row(Row::F32(&signals), 3, &mut converted)?;
            let before = as_f16(&with_the_curve_itself(colour, &signals));
            let after = as_f16(&converted);
            let mut moved = 0_usize;
            for (old, new) in before.iter().zip(&after) {
                // Neighbouring f16 values of one sign have neighbouring bit patterns; across zero, both are 0.
                let distance = (i32::from(old.to_bits()) - i32::from(new.to_bits())).abs();
                let across_zero = old.to_f32() == 0.0 && new.to_f32() == 0.0;
                assert!(
                    distance <= 1 || across_zero,
                    "{primaries:?} {transfer:?}: {old} became {new}"
                );
                moved += usize::from(distance == 1);
            }
            assert!(
                moved * 2000 <= before.len(),
                "{primaries:?} {transfer:?}: {moved} of {} values moved",
                before.len()
            );
        }
    }
    Ok(())
}
