//! Pure, bounded parsing primitives for deterministic batch-rename templates.
//!
//! This crate deliberately performs no filesystem or catalogue I/O. Parsing only
//! establishes syntax; later layers resolve variables and validate native names.

#![deny(missing_docs)]

use thiserror::Error;

mod collision;
mod journal;
mod native_name;
mod owner;
mod planner;
mod render;

pub use collision::{
    CollisionAnalysis, CollisionClass, CollisionCycle, CollisionError, CollisionObservation,
    CollisionSnapshot, CollisionTransition, TransitionKind, analyze_collisions,
};

pub use journal::{
    PreparedRenameEntry, PreparedRenameOperation, RenameEntryState, RenameJournalError,
    RenameOperationLineage, RenameOperationState,
};
pub use native_name::{NativeNameError, StagingNonce, staging_leaf_name, validate_native_leaf};
pub use owner::{RenameEntryRoot, RenameOwner, SourceQueryRenameContext};

pub use planner::{
    MAX_RENAME_BATCH_ENTRIES, NativeTimestamp, PlanAction, PlanError, PlanOptions, RenameCandidate,
    RenameFingerprint, RenamePlan, RenamePlanEntry, RenameSnapshot, UndoRenameCandidate, plan_renames,
    plan_undo_rename,
};

pub use render::{
    DateValue, DateValueError, MAX_RENDERED_NAME_BYTES, MissingValuePolicy, PixelDimensions, RenameValues,
    RenderError, RenderErrorKind, VariableMap, render_template,
};

/// Maximum accepted UTF-8 byte length for one template.
pub const MAX_TEMPLATE_BYTES: usize = 4_096;
/// Maximum number of literal and variable parts in one parsed template.
pub const MAX_TEMPLATE_PARTS: usize = 256;
/// Maximum ASCII byte length for a variable identifier.
pub const MAX_IDENTIFIER_BYTES: usize = 32;
/// Maximum UTF-8 byte length for a variable format specifier.
pub const MAX_FORMAT_BYTES: usize = 128;

const OPENING_BRACE: u8 = 0x7b;
const CLOSING_BRACE: u8 = 0x7d;

/// A half-open UTF-8 byte range in the source template.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceSpan {
    /// Inclusive byte offset.
    pub start: usize,
    /// Exclusive byte offset.
    pub end: usize,
}

impl SourceSpan {
    const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// A parsed rename template.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenameTemplate {
    parts: Box<[TemplatePart]>,
}

impl RenameTemplate {
    /// Returns the parsed parts in source order.
    #[must_use]
    pub fn parts(&self) -> &[TemplatePart] {
        &self.parts
    }
}

/// One literal or variable part of a rename template.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TemplatePart {
    /// Text copied verbatim after brace escaping has been resolved.
    Literal {
        /// The resolved literal value.
        value: Box<str>,
        /// Source extent that produced the value.
        span: SourceSpan,
    },
    /// A variable to be resolved by a later planning layer.
    Variable(VariableExpression),
}

/// A syntactically valid variable expression.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableExpression {
    identifier: Box<str>,
    format: Option<Box<str>>,
    span: SourceSpan,
    identifier_span: SourceSpan,
    format_span: Option<SourceSpan>,
}

impl VariableExpression {
    /// Returns the canonical ASCII variable identifier.
    #[must_use]
    pub fn identifier(&self) -> &str {
        &self.identifier
    }

    /// Returns the optional, uninterpreted format specifier.
    #[must_use]
    pub fn format(&self) -> Option<&str> {
        self.format.as_deref()
    }

    /// Returns the source extent including braces.
    #[must_use]
    pub const fn span(&self) -> SourceSpan {
        self.span
    }

    /// Returns the source extent of the identifier only.
    #[must_use]
    pub const fn identifier_span(&self) -> SourceSpan {
        self.identifier_span
    }

    /// Returns the source extent of the format only, when present.
    #[must_use]
    pub const fn format_span(&self) -> Option<SourceSpan> {
        self.format_span
    }
}

/// A bounded parser error that never embeds source template contents.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ParseError {
    /// The template exceeds [`MAX_TEMPLATE_BYTES`].
    #[error("rename template exceeds the byte limit at bytes {span:?}")]
    TemplateTooLong {
        /// Offending source extent.
        span: SourceSpan,
    },
    /// The parsed template exceeds [`MAX_TEMPLATE_PARTS`].
    #[error("rename template exceeds the part limit at bytes {span:?}")]
    TooManyParts {
        /// Source extent of the part that exceeded the limit.
        span: SourceSpan,
    },
    /// A control character is not valid template input.
    #[error("rename template contains a control character at bytes {span:?}")]
    ControlCharacter {
        /// Offending character extent.
        span: SourceSpan,
    },
    /// A variable opening brace has no closing brace.
    #[error("rename variable is not closed at bytes {span:?}")]
    UnclosedVariable {
        /// Extent from the opening brace to the end.
        span: SourceSpan,
    },
    /// A second opening brace occurs inside a variable.
    #[error("rename variable contains a nested opening brace at bytes {span:?}")]
    NestedVariable {
        /// Offending brace extent.
        span: SourceSpan,
    },
    /// A closing brace is neither escaped nor paired with a variable.
    #[error("rename template contains an unmatched closing brace at bytes {span:?}")]
    UnmatchedClosingBrace {
        /// Offending brace extent.
        span: SourceSpan,
    },
    /// A variable expression contains no identifier.
    #[error("rename variable identifier is empty at bytes {span:?}")]
    EmptyIdentifier {
        /// Empty identifier position.
        span: SourceSpan,
    },
    /// A variable identifier does not use the canonical ASCII grammar.
    #[error("rename variable identifier is invalid at bytes {span:?}")]
    InvalidIdentifier {
        /// Offending identifier extent.
        span: SourceSpan,
    },
    /// A variable identifier exceeds [`MAX_IDENTIFIER_BYTES`].
    #[error("rename variable identifier exceeds the byte limit at bytes {span:?}")]
    IdentifierTooLong {
        /// Offending identifier extent.
        span: SourceSpan,
    },
    /// A format separator is present without a format.
    #[error("rename variable format is empty at bytes {span:?}")]
    EmptyFormat {
        /// Empty format position.
        span: SourceSpan,
    },
    /// A variable format exceeds [`MAX_FORMAT_BYTES`].
    #[error("rename variable format exceeds the byte limit at bytes {span:?}")]
    FormatTooLong {
        /// Offending format extent.
        span: SourceSpan,
    },
}

impl ParseError {
    /// Returns the exact source extent associated with this diagnostic.
    #[must_use]
    pub const fn span(&self) -> SourceSpan {
        match self {
            Self::TemplateTooLong { span }
            | Self::TooManyParts { span }
            | Self::ControlCharacter { span }
            | Self::UnclosedVariable { span }
            | Self::NestedVariable { span }
            | Self::UnmatchedClosingBrace { span }
            | Self::EmptyIdentifier { span }
            | Self::InvalidIdentifier { span }
            | Self::IdentifierTooLong { span }
            | Self::EmptyFormat { span }
            | Self::FormatTooLong { span } => *span,
        }
    }
}

/// Parses a bounded rename template without resolving variables or touching I/O.
///
/// Literal braces are escaped as `{{` and `}}`. Variables use `{identifier}` or
/// `{identifier:format}`. Identifiers follow `[a-z][a-z0-9_-]*`; formats remain
/// uninterpreted until their variable is resolved by a later layer.
///
/// # Errors
///
/// Returns a positioned [`ParseError`] for malformed syntax or a configured
/// complexity limit violation.
pub fn parse_template(source: &str) -> Result<RenameTemplate, ParseError> {
    validate_source(source)?;

    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut literal_start = None;
    let mut cursor = 0;

    while cursor < source.len() {
        let current = source.as_bytes()[cursor];
        match current {
            OPENING_BRACE if source.as_bytes().get(cursor + 1) == Some(&OPENING_BRACE) => {
                literal_start.get_or_insert(cursor);
                literal.push(char::from(OPENING_BRACE));
                cursor += 2;
            }
            OPENING_BRACE => {
                flush_literal(&mut parts, &mut literal, &mut literal_start, cursor)?;
                let (variable, end) = parse_variable(source, cursor)?;
                push_part(&mut parts, TemplatePart::Variable(variable))?;
                cursor = end;
            }
            CLOSING_BRACE if source.as_bytes().get(cursor + 1) == Some(&CLOSING_BRACE) => {
                literal_start.get_or_insert(cursor);
                literal.push(char::from(CLOSING_BRACE));
                cursor += 2;
            }
            CLOSING_BRACE => {
                return Err(ParseError::UnmatchedClosingBrace {
                    span: SourceSpan::new(cursor, cursor + 1),
                });
            }
            _ => {
                let character =
                    source[cursor..]
                        .chars()
                        .next()
                        .ok_or_else(|| ParseError::UnclosedVariable {
                            span: SourceSpan::new(cursor, source.len()),
                        })?;
                literal_start.get_or_insert(cursor);
                literal.push(character);
                cursor += character.len_utf8();
            }
        }
    }

    flush_literal(&mut parts, &mut literal, &mut literal_start, source.len())?;
    Ok(RenameTemplate {
        parts: parts.into_boxed_slice(),
    })
}

fn validate_source(source: &str) -> Result<(), ParseError> {
    if source.len() > MAX_TEMPLATE_BYTES {
        return Err(ParseError::TemplateTooLong {
            span: SourceSpan::new(MAX_TEMPLATE_BYTES, source.len()),
        });
    }
    if let Some((start, character)) = source
        .char_indices()
        .find(|(_, character)| character.is_control())
    {
        return Err(ParseError::ControlCharacter {
            span: SourceSpan::new(start, start + character.len_utf8()),
        });
    }
    Ok(())
}

fn parse_variable(source: &str, opening: usize) -> Result<(VariableExpression, usize), ParseError> {
    let content_start = opening + 1;
    let remaining = &source[content_start..];
    let mut closing = None;
    for (offset, byte) in remaining.bytes().enumerate() {
        match byte {
            OPENING_BRACE => {
                let position = content_start + offset;
                return Err(ParseError::NestedVariable {
                    span: SourceSpan::new(position, position + 1),
                });
            }
            CLOSING_BRACE => {
                closing = Some(content_start + offset);
                break;
            }
            _ => {}
        }
    }
    let closing = closing.ok_or_else(|| ParseError::UnclosedVariable {
        span: SourceSpan::new(opening, source.len()),
    })?;
    let content = &source[content_start..closing];
    let separator = content.find(':');
    let (identifier, format, format_span) = if let Some(separator) = separator {
        let identifier = &content[..separator];
        let format_start = content_start + separator + 1;
        let format = &content[separator + 1..];
        if format.is_empty() {
            return Err(ParseError::EmptyFormat {
                span: SourceSpan::new(format_start, format_start),
            });
        }
        if format.len() > MAX_FORMAT_BYTES {
            return Err(ParseError::FormatTooLong {
                span: SourceSpan::new(format_start, closing),
            });
        }
        (
            identifier,
            Some(Box::<str>::from(format)),
            Some(SourceSpan::new(format_start, closing)),
        )
    } else {
        (content, None, None)
    };

    let identifier_span = SourceSpan::new(content_start, content_start + identifier.len());
    validate_identifier(identifier, identifier_span)?;
    Ok((
        VariableExpression {
            identifier: Box::from(identifier),
            format,
            span: SourceSpan::new(opening, closing + 1),
            identifier_span,
            format_span,
        },
        closing + 1,
    ))
}

fn validate_identifier(identifier: &str, span: SourceSpan) -> Result<(), ParseError> {
    if identifier.is_empty() {
        return Err(ParseError::EmptyIdentifier { span });
    }
    if identifier.len() > MAX_IDENTIFIER_BYTES {
        return Err(ParseError::IdentifierTooLong { span });
    }
    let bytes = identifier.as_bytes();
    let valid_first = bytes[0].is_ascii_lowercase();
    let valid_rest = bytes[1..]
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-'));
    if !valid_first || !valid_rest {
        return Err(ParseError::InvalidIdentifier { span });
    }
    Ok(())
}

fn flush_literal(
    parts: &mut Vec<TemplatePart>,
    literal: &mut String,
    start: &mut Option<usize>,
    end: usize,
) -> Result<(), ParseError> {
    if literal.is_empty() {
        return Ok(());
    }
    let literal_start = start.take().unwrap_or(end);
    let value = std::mem::take(literal).into_boxed_str();
    push_part(
        parts,
        TemplatePart::Literal {
            value,
            span: SourceSpan::new(literal_start, end),
        },
    )
}

fn push_part(parts: &mut Vec<TemplatePart>, part: TemplatePart) -> Result<(), ParseError> {
    if parts.len() == MAX_TEMPLATE_PARTS {
        let span = match &part {
            TemplatePart::Literal { span, .. } => *span,
            TemplatePart::Variable(variable) => variable.span(),
        };
        return Err(ParseError::TooManyParts { span });
    }
    parts.push(part);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(
        clippy::literal_string_with_formatting_args,
        reason = "the literal intentionally exercises the rename template grammar"
    )]
    fn parses_literals_variables_formats_and_escaped_braces() -> Result<(), ParseError> {
        let parsed = parse_template("{{{name}}}-{seq:0000}.{ext}")?;
        assert_eq!(parsed.parts().len(), 6);
        assert_eq!(
            parsed.parts()[0],
            TemplatePart::Literal {
                value: Box::from("{"),
                span: SourceSpan::new(0, 2),
            }
        );
        let TemplatePart::Variable(name) = &parsed.parts()[1] else {
            return Err(ParseError::InvalidIdentifier {
                span: SourceSpan::new(0, 0),
            });
        };
        assert_eq!(name.identifier(), "name");
        assert_eq!(name.format(), None);
        assert_eq!(name.span(), SourceSpan::new(2, 8));
        let TemplatePart::Variable(sequence) = &parsed.parts()[3] else {
            return Err(ParseError::InvalidIdentifier {
                span: SourceSpan::new(0, 0),
            });
        };
        assert_eq!(sequence.identifier(), "seq");
        assert_eq!(sequence.format(), Some("0000"));
        assert_eq!(sequence.format_span(), Some(SourceSpan::new(16, 20)));
        Ok(())
    }

    #[test]
    fn reports_utf8_byte_spans() {
        let error = parse_template("é-{Bad}");
        assert_eq!(
            error,
            Err(ParseError::InvalidIdentifier {
                span: SourceSpan::new(4, 7),
            })
        );
    }

    #[test]
    fn rejects_unmatched_and_nested_braces() {
        assert_eq!(
            parse_template("x{name"),
            Err(ParseError::UnclosedVariable {
                span: SourceSpan::new(1, 6),
            })
        );
        assert_eq!(
            parse_template("x{name{ext}}"),
            Err(ParseError::NestedVariable {
                span: SourceSpan::new(6, 7),
            })
        );
        assert_eq!(
            parse_template("name}"),
            Err(ParseError::UnmatchedClosingBrace {
                span: SourceSpan::new(4, 5),
            })
        );
    }

    #[test]
    fn rejects_invalid_identifiers_and_empty_formats() {
        assert!(matches!(
            parse_template("{}"),
            Err(ParseError::EmptyIdentifier { .. })
        ));
        assert!(matches!(
            parse_template("{9name}"),
            Err(ParseError::InvalidIdentifier { .. })
        ));
        assert!(matches!(
            parse_template("{Name}"),
            Err(ParseError::InvalidIdentifier { .. })
        ));
        assert!(matches!(
            parse_template("{name:}"),
            Err(ParseError::EmptyFormat { .. })
        ));
    }

    #[test]
    fn rejects_control_characters_without_echoing_source() {
        let error = parse_template("private\n{name}");
        assert_eq!(
            error,
            Err(ParseError::ControlCharacter {
                span: SourceSpan::new(7, 8),
            })
        );
        let rendered = error.map_or_else(|error| error.to_string(), |_| String::new());
        assert!(!rendered.contains("private"));
    }

    #[test]
    fn enforces_all_complexity_limits() {
        let oversized = "a".repeat(MAX_TEMPLATE_BYTES + 1);
        assert!(matches!(
            parse_template(&oversized),
            Err(ParseError::TemplateTooLong { .. })
        ));

        let identifier = "a".repeat(MAX_IDENTIFIER_BYTES + 1);
        assert!(matches!(
            parse_template(&format!("{{{identifier}}}")),
            Err(ParseError::IdentifierTooLong { .. })
        ));

        let format = "0".repeat(MAX_FORMAT_BYTES + 1);
        assert!(matches!(
            parse_template(&format!("{{seq:{format}}}")),
            Err(ParseError::FormatTooLong { .. })
        ));

        let mut many_parts = String::new();
        for _ in 0..=MAX_TEMPLATE_PARTS / 2 {
            many_parts.push_str("a{name}");
        }
        assert!(matches!(
            parse_template(&many_parts),
            Err(ParseError::TooManyParts { .. })
        ));
    }

    #[test]
    fn parsing_is_deterministic_and_empty_input_is_valid() -> Result<(), ParseError> {
        let source = "été-{{archive}}-{name}.{ext}";
        assert_eq!(parse_template(source)?, parse_template(source)?);
        assert!(parse_template("")?.parts().is_empty());
        Ok(())
    }
}
