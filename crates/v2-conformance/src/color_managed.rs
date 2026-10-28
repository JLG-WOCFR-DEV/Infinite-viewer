//! The P2.1 colour management measured on the fixtures: the samples the reference reader returns, converted from
//! what the file itself declares, without the generator's knowledge.
//!
//! The declaration follows each container's precedence: `cICP`, then `iCCP`, then `sRGB` for PNG; the ICC profile
//! for TIFF; `chromaticities` for `OpenEXR`. A file without one gets its format's default.

use color_management::{Declaration, FormatDefault, Resolved, resolve};

use crate::FixtureError;
use crate::fixtures::{Container, Fixture};
use crate::measure::WorkingImage;
use crate::reference::{self, SourceRead};

/// The resolved declaration of a fixture, as its bytes state it.
///
/// # Errors
///
/// Returns an error when the reference reader cannot read the fixture.
pub fn resolved(fixture: &Fixture) -> Result<(SourceRead, Resolved), FixtureError> {
    let read = reference::read(fixture)?;
    let declared = &read.declared;
    let declaration = if let Some([primaries, transfer, matrix, full_range]) = declared.cicp {
        Declaration::Cicp {
            primaries,
            transfer,
            matrix,
            full_range: full_range != 0,
        }
    } else if let Some(profile) = read.icc_profile.as_deref() {
        Declaration::Icc(profile)
    } else if declared.srgb_chunk {
        Declaration::NamedSrgb
    } else if let Some(chromaticities) = declared.exr_chromaticities {
        Declaration::Chromaticities(chromaticities)
    } else if fixture.container == Container::Exr {
        Declaration::Absent(FormatDefault::LinearRec709)
    } else {
        Declaration::Absent(FormatDefault::Srgb)
    };
    let resolved = resolve(declaration);
    Ok((read, resolved))
}

/// The fixture decoded to the working space by `color-management`.
///
/// # Errors
///
/// Returns an error when the fixture cannot be read or a pixel cannot be converted.
pub fn decode(fixture: &Fixture) -> Result<WorkingImage, FixtureError> {
    let (read, resolved) = resolved(fixture)?;
    let pixels = read
        .signals
        .into_iter()
        .map(|signal| resolved.conversion().to_working(signal))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| FixtureError::Conversion(error.to_string()))?;
    Ok(WorkingImage {
        width: fixture.width,
        height: fixture.height,
        pixels,
    })
}
