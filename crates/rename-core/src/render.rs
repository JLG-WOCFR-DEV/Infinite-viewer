use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    iter,
};

use thiserror::Error;

use crate::{RenameTemplate, SourceSpan, TemplatePart, VariableExpression};

/// Maximum platform-encoded byte length produced before native name validation.
pub const MAX_RENDERED_NAME_BYTES: usize = 16_384;
const MAX_SEQUENCE_WIDTH: usize = 64;

/// Deterministically ordered metadata values available to a rename template.
pub type VariableMap = BTreeMap<Box<str>, Box<str>>;

/// Explicit behavior when a known variable has no value for one asset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MissingValuePolicy {
    /// Reject the entry and position the diagnostic on the missing variable.
    Error,
    /// Render the missing variable as an empty value.
    Empty,
}

/// Valid, non-zero pixel dimensions supplied by catalogue metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PixelDimensions {
    width: u32,
    height: u32,
}

impl PixelDimensions {
    /// Creates dimensions when both edges are non-zero.
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            None
        } else {
            Some(Self { width, height })
        }
    }

    /// Returns the pixel width.
    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }

    /// Returns the pixel height.
    #[must_use]
    pub const fn height(self) -> u32 {
        self.height
    }
}

/// A validated wall-clock value selected upstream for the `{date}` variable.
///
/// Time-zone selection and EXIF-vs-import-date precedence are deliberately
/// outside this pure crate. Callers must pass the already selected value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DateValue {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

impl DateValue {
    /// Creates a validated Gregorian wall-clock value.
    ///
    /// # Errors
    ///
    /// Returns [`DateValueError`] when any component is out of range or the
    /// day does not exist in the selected month.
    pub const fn new(
        year: u16,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    ) -> Result<Self, DateValueError> {
        if year > 9_999 || month == 0 || month > 12 || hour > 23 || minute > 59 || second > 59 {
            return Err(DateValueError);
        }
        let maximum_day = days_in_month(year, month);
        if day == 0 || day > maximum_day {
            return Err(DateValueError);
        }
        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }
}

/// Error returned for an invalid [`DateValue`].
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("rename date value is invalid")]
pub struct DateValueError;

/// Values used to resolve one asset's rename template.
///
/// Native filename components are `OsString` so `{name}`, `{ext}` and
/// `{folder}` never require a lossy UTF-8 conversion.
pub struct RenameValues {
    /// Original filename stem without its extension.
    pub original_stem: OsString,
    /// Original extension without a leading dot, when present.
    pub extension: Option<OsString>,
    /// Immediate parent folder's native leaf name, when available.
    pub folder: Option<OsString>,
    /// Stable sequence number assigned by the deterministic planner.
    pub sequence: u64,
    /// Already selected wall-clock value, when available.
    pub date: Option<DateValue>,
    /// Decoded pixel dimensions, when available.
    pub dimensions: Option<PixelDimensions>,
    /// Normalized EXIF values indexed by canonical key.
    pub exif: VariableMap,
    /// Infinite Viewer catalogue metadata indexed by canonical key.
    pub metadata: VariableMap,
}

/// Positioned reason why a syntactically valid template cannot be rendered.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum RenderErrorKind {
    /// The parser accepted an identifier that this resolver does not own.
    #[error("unknown rename variable")]
    UnknownVariable,
    /// A known variable has no value and the policy is fail-closed.
    #[error("rename variable value is missing")]
    MissingValue,
    /// This variable does not accept a format specifier.
    #[error("rename variable does not accept a format")]
    UnsupportedFormat,
    /// Sequence formatting is not a bounded run of zeroes.
    #[error("rename sequence format is invalid")]
    InvalidSequenceFormat,
    /// Date formatting contains an unsupported percent token.
    #[error("rename date format is invalid")]
    InvalidDateFormat,
    /// An EXIF or metadata lookup key is not canonical ASCII.
    #[error("rename metadata lookup key is invalid")]
    InvalidLookupKey,
    /// The rendered native component exceeds the pure resolver's safety cap.
    #[error("rendered rename component exceeds the byte limit")]
    RenderedNameTooLong,
}

/// A rendering diagnostic that never embeds a filename or metadata value.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("{kind} at bytes {span:?}")]
pub struct RenderError {
    kind: RenderErrorKind,
    span: SourceSpan,
}

impl RenderError {
    /// Returns the stable error category.
    #[must_use]
    pub const fn kind(self) -> RenderErrorKind {
        self.kind
    }

    /// Returns the variable source extent including braces.
    #[must_use]
    pub const fn span(self) -> SourceSpan {
        self.span
    }
}

/// Resolves a parsed template into one platform-native filename component.
///
/// This function performs no filesystem or catalogue I/O. It does not validate
/// separators, reserved Windows names, case collisions or component limits;
/// the native planning layer must do so against the actual destination.
///
/// # Errors
///
/// Returns a positioned [`RenderError`] for unknown variables, unsupported
/// formats, missing values under [`MissingValuePolicy::Error`], invalid lookup
/// keys or an output exceeding [`MAX_RENDERED_NAME_BYTES`].
pub fn render_template(
    template: &RenameTemplate,
    values: &RenameValues,
    missing_policy: MissingValuePolicy,
) -> Result<OsString, RenderError> {
    let mut output = OsString::new();
    for part in template.parts() {
        match part {
            TemplatePart::Literal { value, span } => {
                push_bounded(&mut output, OsStr::new(value.as_ref()), *span)?;
            }
            TemplatePart::Variable(variable) => {
                render_variable(&mut output, variable, values, missing_policy)?;
            }
        }
    }
    Ok(output)
}

fn render_variable(
    output: &mut OsString,
    variable: &VariableExpression,
    values: &RenameValues,
    missing_policy: MissingValuePolicy,
) -> Result<(), RenderError> {
    match variable.identifier() {
        "name" => {
            reject_format(variable)?;
            push_bounded(output, &values.original_stem, variable.span())?;
        }
        "ext" => {
            reject_format(variable)?;
            push_optional_native(output, values.extension.as_ref(), variable, missing_policy)?;
        }
        "folder" => {
            reject_format(variable)?;
            push_optional_native(output, values.folder.as_ref(), variable, missing_policy)?;
        }
        "seq" => render_sequence(output, values.sequence, variable)?,
        "width" => {
            reject_format(variable)?;
            push_optional_number(
                output,
                values.dimensions.map(PixelDimensions::width),
                variable,
                missing_policy,
            )?;
        }
        "height" => {
            reject_format(variable)?;
            push_optional_number(
                output,
                values.dimensions.map(PixelDimensions::height),
                variable,
                missing_policy,
            )?;
        }
        "date" => render_date(output, values.date, variable, missing_policy)?,
        "exif" => render_lookup(output, &values.exif, variable, missing_policy)?,
        "meta" => render_lookup(output, &values.metadata, variable, missing_policy)?,
        _ => return Err(render_error(RenderErrorKind::UnknownVariable, variable)),
    }
    Ok(())
}

fn reject_format(variable: &VariableExpression) -> Result<(), RenderError> {
    if variable.format().is_some() {
        Err(render_error(RenderErrorKind::UnsupportedFormat, variable))
    } else {
        Ok(())
    }
}

fn push_optional_native(
    output: &mut OsString,
    value: Option<&OsString>,
    variable: &VariableExpression,
    missing_policy: MissingValuePolicy,
) -> Result<(), RenderError> {
    value.map_or_else(
        || handle_missing(variable, missing_policy),
        |value| push_bounded(output, value, variable.span()),
    )
}

fn push_optional_number(
    output: &mut OsString,
    value: Option<u32>,
    variable: &VariableExpression,
    missing_policy: MissingValuePolicy,
) -> Result<(), RenderError> {
    value.map_or_else(
        || handle_missing(variable, missing_policy),
        |value| push_bounded(output, OsStr::new(&value.to_string()), variable.span()),
    )
}

fn render_sequence(
    output: &mut OsString,
    value: u64,
    variable: &VariableExpression,
) -> Result<(), RenderError> {
    let digits = value.to_string();
    if let Some(format) = variable.format() {
        if format.len() > MAX_SEQUENCE_WIDTH || !format.bytes().all(|byte| byte == b'0') {
            return Err(render_error(RenderErrorKind::InvalidSequenceFormat, variable));
        }
        let padding = format.len().saturating_sub(digits.len());
        let mut rendered = String::with_capacity(format.len().max(digits.len()));
        rendered.extend(iter::repeat_n('0', padding));
        rendered.push_str(&digits);
        push_bounded(output, OsStr::new(&rendered), variable.span())?;
    } else {
        push_bounded(output, OsStr::new(&digits), variable.span())?;
    }
    Ok(())
}

fn render_date(
    output: &mut OsString,
    value: Option<DateValue>,
    variable: &VariableExpression,
    missing_policy: MissingValuePolicy,
) -> Result<(), RenderError> {
    let Some(value) = value else {
        return handle_missing(variable, missing_policy);
    };
    let format = variable.format().unwrap_or("%Y-%m-%d");
    let mut rendered = String::with_capacity(format.len().saturating_add(8));
    let mut characters = format.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            rendered.push(character);
            continue;
        }
        let Some(token) = characters.next() else {
            return Err(render_error(RenderErrorKind::InvalidDateFormat, variable));
        };
        match token {
            '%' => rendered.push('%'),
            'Y' => push_zero_padded(&mut rendered, u64::from(value.year), 4),
            'm' => push_zero_padded(&mut rendered, u64::from(value.month), 2),
            'd' => push_zero_padded(&mut rendered, u64::from(value.day), 2),
            'H' => push_zero_padded(&mut rendered, u64::from(value.hour), 2),
            'M' => push_zero_padded(&mut rendered, u64::from(value.minute), 2),
            'S' => push_zero_padded(&mut rendered, u64::from(value.second), 2),
            _ => return Err(render_error(RenderErrorKind::InvalidDateFormat, variable)),
        }
    }
    push_bounded(output, OsStr::new(&rendered), variable.span())?;
    Ok(())
}

fn push_zero_padded(output: &mut String, value: u64, width: usize) {
    let digits = value.to_string();
    output.extend(iter::repeat_n('0', width.saturating_sub(digits.len())));
    output.push_str(&digits);
}

fn render_lookup(
    output: &mut OsString,
    values: &VariableMap,
    variable: &VariableExpression,
    missing_policy: MissingValuePolicy,
) -> Result<(), RenderError> {
    let Some(key) = variable.format() else {
        return Err(render_error(RenderErrorKind::InvalidLookupKey, variable));
    };
    if !is_canonical_key(key) {
        return Err(render_error(RenderErrorKind::InvalidLookupKey, variable));
    }
    values.get(key).map_or_else(
        || handle_missing(variable, missing_policy),
        |value| push_bounded(output, OsStr::new(value.as_ref()), variable.span()),
    )
}

fn is_canonical_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_lowercase)
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-'))
}

const fn handle_missing(
    variable: &VariableExpression,
    missing_policy: MissingValuePolicy,
) -> Result<(), RenderError> {
    match missing_policy {
        MissingValuePolicy::Error => Err(render_error(RenderErrorKind::MissingValue, variable)),
        MissingValuePolicy::Empty => Ok(()),
    }
}

fn push_bounded(output: &mut OsString, value: &OsStr, span: SourceSpan) -> Result<(), RenderError> {
    let projected = output
        .as_os_str()
        .as_encoded_bytes()
        .len()
        .checked_add(value.as_encoded_bytes().len());
    if projected.is_none_or(|length| length > MAX_RENDERED_NAME_BYTES) {
        Err(RenderError {
            kind: RenderErrorKind::RenderedNameTooLong,
            span,
        })
    } else {
        output.push(value);
        Ok(())
    }
}

const fn render_error(kind: RenderErrorKind, variable: &VariableExpression) -> RenderError {
    RenderError {
        kind,
        span: variable.span(),
    }
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

const fn is_leap_year(year: u16) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;
    use crate::{ParseError, parse_template};

    fn complete_values() -> Result<RenameValues, DateValueError> {
        let mut exif = VariableMap::new();
        exif.insert(Box::from("camera"), Box::from("Hasselblad X2D"));
        let mut metadata = VariableMap::new();
        metadata.insert(Box::from("rating"), Box::from("5"));
        Ok(RenameValues {
            original_stem: OsString::from("été à Paris"),
            extension: Some(OsString::from("png")),
            folder: Some(OsString::from("Voyage")),
            sequence: 42,
            date: Some(DateValue::new(2026, 8, 11, 9, 7, 5)?),
            dimensions: PixelDimensions::new(8_256, 5_504),
            exif,
            metadata,
        })
    }

    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the fixture intentionally exercises rename variable syntax"
    )]
    fn renders_all_supported_variable_families() -> Result<(), Box<dyn std::error::Error>> {
        let template = parse_template(
            "{folder}-{name}-{seq:0000}-{width}x{height}-{date:%Y%m%d-%H%M%S}-{exif:camera}-{meta:rating}.{ext}",
        )?;
        let rendered = render_template(&template, &complete_values()?, MissingValuePolicy::Error)?;
        assert_eq!(
            rendered,
            OsString::from("Voyage-été à Paris-0042-8256x5504-20260811-090705-Hasselblad X2D-5.png")
        );
        Ok(())
    }

    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the fixture intentionally exercises rename variable syntax"
    )]
    fn missing_values_are_explicitly_error_or_empty() -> Result<(), Box<dyn std::error::Error>> {
        let template = parse_template("{name}-{width}.{ext}")?;
        let values = RenameValues {
            original_stem: OsString::from("image"),
            extension: None,
            folder: None,
            sequence: 1,
            date: None,
            dimensions: None,
            exif: VariableMap::new(),
            metadata: VariableMap::new(),
        };
        let error = render_template(&template, &values, MissingValuePolicy::Error);
        assert!(matches!(
            error,
            Err(RenderError {
                kind: RenderErrorKind::MissingValue,
                ..
            })
        ));
        assert_eq!(
            render_template(&template, &values, MissingValuePolicy::Empty)?,
            OsString::from("image-.")
        );
        Ok(())
    }

    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the fixtures intentionally exercise rename variable syntax"
    )]
    fn rejects_unknown_variables_and_invalid_formats() -> Result<(), Box<dyn std::error::Error>> {
        let values = complete_values()?;
        for (source, expected) in [
            ("{unknown}", RenderErrorKind::UnknownVariable),
            ("{name:lower}", RenderErrorKind::UnsupportedFormat),
            ("{seq:00x}", RenderErrorKind::InvalidSequenceFormat),
            ("{date:%Q}", RenderErrorKind::InvalidDateFormat),
            ("{meta:Bad}", RenderErrorKind::InvalidLookupKey),
        ] {
            let template = parse_template(source)?;
            let error = render_template(&template, &values, MissingValuePolicy::Error);
            assert_eq!(error.map_err(RenderError::kind), Err(expected));
        }
        Ok(())
    }

    #[test]
    fn validates_gregorian_dates() {
        assert!(DateValue::new(2024, 2, 29, 23, 59, 59).is_ok());
        assert_eq!(DateValue::new(2026, 2, 29, 0, 0, 0), Err(DateValueError));
        assert_eq!(DateValue::new(2026, 13, 1, 0, 0, 0), Err(DateValueError));
        assert_eq!(DateValue::new(2026, 1, 1, 24, 0, 0), Err(DateValueError));
    }

    #[cfg(unix)]
    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the fixture intentionally exercises rename variable syntax"
    )]
    fn original_name_preserves_invalid_utf8_bytes() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};

        let values = RenameValues {
            original_stem: OsString::from_vec(vec![b'i', b'm', 0x80, b'g']),
            extension: Some(OsString::from("png")),
            folder: None,
            sequence: 1,
            date: None,
            dimensions: None,
            exif: VariableMap::new(),
            metadata: VariableMap::new(),
        };
        let template = parse_template("{name}-copie.{ext}")?;
        let rendered = render_template(&template, &values, MissingValuePolicy::Error)?;
        assert_eq!(
            rendered.as_os_str().as_bytes(),
            &[
                b'i', b'm', 0x80, b'g', b'-', b'c', b'o', b'p', b'i', b'e', b'.', b'p', b'n', b'g'
            ]
        );
        Ok(())
    }

    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the fixture intentionally exercises rename variable syntax"
    )]
    fn rendering_is_deterministic() -> Result<(), Box<dyn std::error::Error>> {
        let values = complete_values()?;
        let template = parse_template("archive-{{{seq:000}}}")?;
        assert_eq!(
            render_template(&template, &values, MissingValuePolicy::Error)?,
            render_template(&template, &values, MissingValuePolicy::Error)?
        );
        Ok(())
    }

    #[test]
    fn rendered_output_is_bounded() -> Result<(), ParseError> {
        let template = parse_template("{name}")?;
        let values = RenameValues {
            original_stem: OsString::from("x".repeat(MAX_RENDERED_NAME_BYTES + 1)),
            extension: None,
            folder: None,
            sequence: 1,
            date: None,
            dimensions: None,
            exif: VariableMap::new(),
            metadata: VariableMap::new(),
        };
        assert!(matches!(
            render_template(&template, &values, MissingValuePolicy::Error),
            Err(RenderError {
                kind: RenderErrorKind::RenderedNameTooLong,
                ..
            })
        ));
        Ok(())
    }
}
