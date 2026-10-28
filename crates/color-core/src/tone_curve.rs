//! ICC tone reproduction curves (`curv` and `para`, ICC.1 10.6 and 10.18), evaluated in f64 without clamping.
//!
//! Integer sources only feed signals in [0, 1], but float sources (TIFF, `OpenEXR` with a profile) may go beyond.
//! Every curve is therefore extended: negative signals mirror the curve, and a sampled table continues past 1.0 along
//! its last segment. A linear table thus stays linear for highlights instead of clipping them.

#![allow(
    clippy::suboptimal_flops,
    reason = "reference math keeps the published formula order so it can be checked against the standards"
)]

/// ICC parametric curve in its most general form (function type 4):
///
/// `Y = (a·X + b)^g + e` for `X ≥ d`, and `Y = c·X + f` below. Types 0 to 3 are special cases.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParametricCurve {
    g: f64,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl ParametricCurve {
    /// Builds the curve from the parameters of a `para` tag: 1, 3, 4, 5 or 7 values for function types 0 to 4.
    ///
    /// Returns `None` for another count, a non-finite parameter, or `a = 0` where a threshold derives from it.
    #[must_use]
    #[allow(
        clippy::many_single_char_names,
        reason = "the bindings are the parameter letters of ICC.1 table 68"
    )]
    pub fn from_icc(parameters: &[f64]) -> Option<Self> {
        if parameters.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let threshold = |a: f64, b: f64| (a != 0.0).then(|| -b / a);
        let curve = match *parameters {
            [g] => Self {
                g,
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 0.0,
                e: 0.0,
                f: 0.0,
            },
            [g, a, b] => Self {
                g,
                a,
                b,
                c: 0.0,
                d: threshold(a, b)?,
                e: 0.0,
                f: 0.0,
            },
            [g, a, b, c] => Self {
                g,
                a,
                b,
                c: 0.0,
                d: threshold(a, b)?,
                e: c,
                f: c,
            },
            [g, a, b, c, d] => Self {
                g,
                a,
                b,
                c,
                d,
                e: 0.0,
                f: 0.0,
            },
            [g, a, b, c, d, e, f] => Self { g, a, b, c, d, e, f },
            _ => return None,
        };
        Some(curve)
    }

    fn eval(&self, x: f64) -> f64 {
        if x >= self.d {
            (self.a * x + self.b).max(0.0).powf(self.g) + self.e
        } else {
            self.c * x + self.f
        }
    }
}

/// One channel's tone curve: encoded signal → linear light, relative to the profile's white.
#[derive(Debug, Clone, PartialEq)]
pub enum ToneCurve {
    /// A `curv` with no entry.
    Identity,
    /// A pure power law: a `curv` with one entry, or `para` type 0.
    Gamma(f64),
    Parametric(ParametricCurve),
    /// A sampled `curv`, normalised to [0, 1], at evenly spaced signals from 0 to 1. Has at least two entries.
    Table(Vec<f64>),
}

impl ToneCurve {
    /// A sampled curve from the 16-bit entries of a `curv` tag. No entry is the identity and one entry is a
    /// u8.8 gamma, as ICC.1 10.6 defines them.
    #[must_use]
    pub fn from_curv(entries: &[u16]) -> Self {
        match entries {
            [] => Self::Identity,
            [gamma] => Self::Gamma(f64::from(*gamma) / 256.0),
            _ => Self::Table(
                entries
                    .iter()
                    .map(|&v| f64::from(v) / f64::from(u16::MAX))
                    .collect(),
            ),
        }
    }

    /// Signal → linear light, extended beyond [0, 1] as the module documentation describes.
    #[must_use]
    pub fn eval(&self, signal: f64) -> f64 {
        let magnitude = signal.abs();
        let linear = match self {
            Self::Identity => magnitude,
            Self::Gamma(gamma) => magnitude.powf(*gamma),
            Self::Parametric(curve) => curve.eval(magnitude),
            Self::Table(entries) => interpolate(entries, magnitude),
        };
        linear.copysign(signal)
    }
}

fn interpolate(entries: &[f64], x: f64) -> f64 {
    let (Some(&first), Some(&last)) = (entries.first(), entries.last()) else {
        return x;
    };
    let segments = entries.len().saturating_sub(1);
    if segments == 0 {
        return first;
    }
    #[allow(
        clippy::cast_precision_loss,
        reason = "a `curv` holds at most 2^32 entries, far within f64's exact integer range"
    )]
    let segments_f = segments as f64;
    let position = x * segments_f;
    if position >= segments_f {
        let slope = (last - entries[segments - 1]) * segments_f;
        return last + slope * (x - 1.0);
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "position is in [0, segments), so its floor is a valid index"
    )]
    let index = position.floor() as usize;
    #[allow(clippy::cast_precision_loss, reason = "index < segments, see above")]
    let fraction = position - index as f64;
    entries[index] + (entries[index + 1] - entries[index]) * fraction
}
