use thiserror::Error;

/// A value that breaks the decoding contract. Decoders turn it into their own decode failure.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum ContractError {
    #[error("{what} must not be empty")]
    Empty { what: &'static str },
    #[error("{what} has a zero dimension ({width}×{height})")]
    ZeroDimension {
        what: &'static str,
        width: u32,
        height: u32,
    },
    #[error("{what} of {width}×{height}×{channels} samples does not fit in memory")]
    TooLarge {
        what: &'static str,
        width: u32,
        height: u32,
        channels: usize,
    },
    #[error("{what} holds {actual} samples, expected {expected}")]
    SampleCount {
        what: &'static str,
        expected: usize,
        actual: usize,
    },
    #[error("{bits} bits per sample is not supported for {kind} samples")]
    BitDepth { bits: u8, kind: &'static str },
    #[error("{field} must be finite, received {value}")]
    NotFinite { field: &'static str, value: f64 },
    #[error("{field} must be positive, received {value}")]
    NotPositive { field: &'static str, value: f64 },
    #[error("gain map sample {index} is {value}, outside the encoded range [0, 1]")]
    GainSampleOutOfRange { index: usize, value: f32 },
    #[error("gain map has {0} channels; ISO 21496-1 allows 1 or 3")]
    GainMapChannels(usize),
    #[error("gain map minimum log2 gain {min} exceeds maximum {max}")]
    GainRange { min: f64, max: f64 },
    #[error("working space must be linear Rec.2020 with 203 cd/m² reference white")]
    WorkingSpace,
    #[error("working description is invalid: {0}")]
    WorkingDescription(String),
}
