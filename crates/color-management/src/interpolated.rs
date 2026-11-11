//! A curve of float signals, sampled once and interpolated (lot B3).
//!
//! An integer sample is a code, and its curve is a table with one entry per code. A float sample has no code:
//! each one cost the curve itself, two powers for PQ, which was most of the time a float PQ image took to
//! convert. The curve is sampled at 16 385 points of [0, 1] instead, and read by linear interpolation.
//!
//! The working image is f16. Over [0, 1] the interpolation stays within a fiftieth of the step between two
//! neighbouring f16 values for sRGB, BT.1886 and PQ, which a test measures. A signal outside [0, 1] is left to the
//! caller, who evaluates the curve itself.

/// Intervals [0, 1] is split into. A power of two, so that a signal's position among them is exact.
const STEPS: usize = 1 << 14;
#[allow(
    clippy::cast_precision_loss,
    reason = "a power of two far below 2^24, exact in f32"
)]
const STEPS_F32: f32 = STEPS as f32;

/// A curve over [0, 1], sampled at [`STEPS`] + 1 points.
#[derive(Debug, Clone, PartialEq)]
pub struct InterpolatedCurve {
    samples: Vec<f32>,
}

impl InterpolatedCurve {
    /// Samples `curve` over [0, 1].
    #[must_use]
    pub fn new(curve: impl Fn(f64) -> f64) -> Self {
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "indices up to 2^14 are exact in f64; samples are the f64 curve rounded to f32"
        )]
        let samples = (0..=STEPS)
            .map(|index| curve(index as f64 / STEPS as f64) as f32)
            .collect();
        Self { samples }
    }

    /// The curve at `signal`, or `None` outside [0, 1], NaN included.
    #[must_use]
    #[inline]
    pub fn eval(&self, signal: f32) -> Option<f32> {
        if !(0.0..=1.0).contains(&signal) {
            return None;
        }
        let position = signal * STEPS_F32;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the floor of a position in [0, STEPS]"
        )]
        let index = position as usize;
        let low = self.samples[index];
        // The last sample has no neighbour above: a signal of 1 is that sample.
        let Some(&high) = self.samples.get(index + 1) else {
            return Some(low);
        };
        #[allow(clippy::cast_precision_loss, reason = "an index up to 2^14, exact in f32")]
        let fraction = position - index as f32;
        Some(fraction.mul_add(high - low, low))
    }
}
