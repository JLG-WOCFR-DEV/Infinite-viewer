//! The decode worker's path against the one-step decode (lot B2).
//!
//! The worker stages a file and converts it into its shared region, band by band where the codec reads rows,
//! while the measures of this crate decode in one step. [`compare`] checks that both give the same image, so that
//! what is measured is what the worker shows.

use decoded_image::f16;
use media_decode::{Limits, decode_staged, decode_working_named};

/// What staging a file gives beside its one-step decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Staging {
    /// The same pixels, size, source encoding, working description and gain map.
    Same,
    /// Neither path decodes the file.
    RefusedByBoth,
    /// What differs.
    Differs(String),
}

/// Decodes `bytes` in one step and staged into a buffer of its own, and compares the two.
#[must_use]
pub fn compare(bytes: &[u8], extension: Option<&str>) -> Staging {
    let limits = Limits::default();
    let staged = decode_staged(bytes.to_vec(), extension, limits).and_then(|staged| {
        // A buffer full of something else: every sample must be written.
        let mut pixels = vec![f16::from_f32(-7.0); staged.pixel_samples()?];
        let converted = staged.convert_into(&mut pixels)?;
        Ok((converted, pixels))
    });
    match (decode_working_named(bytes, extension, limits), staged) {
        (Err(_), Err(_)) => Staging::RefusedByBoth,
        (Ok(_), Err(error)) => Staging::Differs(format!("only the staged decode fails: {error}")),
        (Err(error), Ok(_)) => Staging::Differs(format!("only the one-step decode fails: {error}")),
        (Ok(expected), Ok((converted, pixels))) => {
            let different = if (converted.width, converted.height) != (expected.width(), expected.height()) {
                Some("the size")
            } else if pixels != expected.pixels() {
                Some("the pixels")
            } else if &converted.encoding != expected.source() {
                Some("the source encoding")
            } else if &converted.working != expected.working() {
                Some("the working description")
            } else if converted.gain_map.as_ref() != expected.gain_map() {
                Some("the gain map")
            } else {
                None
            };
            different.map_or(Staging::Same, |what| Staging::Differs(format!("{what} differs")))
        }
    }
}
