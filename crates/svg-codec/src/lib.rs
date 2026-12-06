//! Safe, bounded SVG inspection and preview rendering.
//!
//! SVG is parsed and rasterized outside the `WebView`. Arbitrary string image references are
//! disabled so an untrusted SVG cannot read local files through `<image href="...">`.

use std::io::Read as _;
use std::sync::{Arc, OnceLock};

use flate2::read::GzDecoder;
use resvg::{tiny_skia, usvg};
use thiserror::Error;

/// Maximum accepted SVG or SVGZ source size, both compressed and decompressed.
pub const MAX_SVG_SOURCE_BYTES: usize = 16 * 1024 * 1024;
const MAX_SVG_SOURCE_BYTES_U64: u64 = 16 * 1024 * 1024;

/// Intrinsic SVG dimensions at the SVG user-agent DPI (96 DPI by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SvgMetadata {
    /// Intrinsic width in pixels.
    pub width: u32,
    /// Intrinsic height in pixels.
    pub height: u32,
}

/// A bounded, straight-alpha RGBA SVG preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedSvg {
    /// Intrinsic SVG metadata.
    pub metadata: SvgMetadata,
    /// Rasterized preview width.
    pub width: u32,
    /// Rasterized preview height.
    pub height: u32,
    /// Straight-alpha RGBA8 pixels.
    pub rgba: Vec<u8>,
}

/// SVG inspection or rendering failure.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SvgDecodeError {
    /// The input exceeds the format-specific source byte limit.
    #[error("SVG source exceeds the {MAX_SVG_SOURCE_BYTES}-byte limit")]
    SourceTooLarge,
    /// The gzip wrapper around an SVGZ document is malformed or truncated.
    #[error("SVGZ decompression failed")]
    SvgzDecompression,
    /// The SVG document is malformed or unsupported.
    #[error("SVG parse error: {0}")]
    Parse(String),
    /// Intrinsic dimensions are invalid.
    #[error("SVG dimensions are invalid")]
    InvalidDimensions,
    /// Intrinsic dimensions exceed the caller-provided pixel limit.
    #[error("SVG dimensions exceed the {max_pixels}-pixel limit")]
    PixelLimitExceeded {
        /// Maximum accepted source pixel count.
        max_pixels: u64,
    },
    /// A zero-sized preview was requested.
    #[error("SVG preview edge must be greater than zero")]
    InvalidPreviewEdge,
    /// The preview raster could not be allocated.
    #[error("SVG preview buffer allocation failed")]
    BufferAllocationFailed,
}

/// Inspects intrinsic SVG dimensions without rasterizing the document.
///
/// # Errors
///
/// Returns an error for oversized or malformed documents and dimensions above `max_pixels`.
pub fn inspect_svg(bytes: &[u8], max_pixels: u64) -> Result<SvgMetadata, SvgDecodeError> {
    let tree = parse_svg(bytes)?;
    metadata_for_tree(&tree, max_pixels)
}

/// Decompresses and inspects intrinsic SVGZ dimensions without rasterizing the document.
///
/// Both the compressed source and the decompressed SVG are bounded by
/// [`MAX_SVG_SOURCE_BYTES`].
///
/// # Errors
///
/// Returns an error for oversized, malformed or truncated gzip data, malformed SVG documents,
/// and dimensions above `max_pixels`.
pub fn inspect_svgz(bytes: &[u8], max_pixels: u64) -> Result<SvgMetadata, SvgDecodeError> {
    let svg = decompress_svgz(bytes)?;
    inspect_svg(&svg, max_pixels)
}

/// Renders a straight-alpha RGBA preview without rasterizing above `max_edge`.
///
/// # Errors
///
/// Returns an error for an invalid preview edge, oversized or malformed documents, excessive
/// intrinsic dimensions, or a failed preview allocation.
pub fn render_svg_preview(
    bytes: &[u8],
    max_edge: u16,
    max_pixels: u64,
) -> Result<DecodedSvg, SvgDecodeError> {
    if max_edge == 0 {
        return Err(SvgDecodeError::InvalidPreviewEdge);
    }

    let tree = parse_svg(bytes)?;
    let metadata = metadata_for_tree(&tree, max_pixels)?;
    let source_size = tree.size().to_int_size();
    let max_edge = u32::from(max_edge);
    let bounds = tiny_skia::IntSize::from_wh(max_edge, max_edge).ok_or(SvgDecodeError::InvalidPreviewEdge)?;
    let target_size = source_size.scale_to(bounds);
    let mut pixmap = tiny_skia::Pixmap::new(target_size.width(), target_size.height())
        .ok_or(SvgDecodeError::BufferAllocationFailed)?;
    let source_size = tree.size();
    let target_size_float = target_size.to_size();
    let transform = tiny_skia::Transform::from_scale(
        target_size_float.width() / source_size.width(),
        target_size_float.height() / source_size.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let mut rgba = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        rgba.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
    }

    Ok(DecodedSvg {
        metadata,
        width: target_size.width(),
        height: target_size.height(),
        rgba,
    })
}

/// Decompresses and renders a straight-alpha RGBA SVGZ preview without rasterizing above
/// `max_edge`.
///
/// # Errors
///
/// Returns an error for an invalid preview edge, oversized or malformed gzip/SVG data,
/// excessive intrinsic dimensions, or a failed preview allocation.
pub fn render_svgz_preview(
    bytes: &[u8],
    max_edge: u16,
    max_pixels: u64,
) -> Result<DecodedSvg, SvgDecodeError> {
    let svg = decompress_svgz(bytes)?;
    render_svg_preview(&svg, max_edge, max_pixels)
}

fn decompress_svgz(bytes: &[u8]) -> Result<Vec<u8>, SvgDecodeError> {
    if bytes.len() > MAX_SVG_SOURCE_BYTES {
        return Err(SvgDecodeError::SourceTooLarge);
    }
    let mut svg = Vec::new();
    GzDecoder::new(bytes)
        .take(MAX_SVG_SOURCE_BYTES_U64 + 1)
        .read_to_end(&mut svg)
        .map_err(|_| SvgDecodeError::SvgzDecompression)?;
    if svg.len() > MAX_SVG_SOURCE_BYTES {
        return Err(SvgDecodeError::SourceTooLarge);
    }
    Ok(svg)
}

/// Returns whether `bytes` look like an uncompressed SVG document prefix.
///
/// The sniff requires an XML/SVG tag start after an optional UTF-8 BOM and
/// ASCII whitespace, so binary formats are not misdetected from a coincidental
/// `<svg` byte run.
#[must_use]
pub fn looks_like_svg(bytes: &[u8]) -> bool {
    let trimmed = trim_svg_prefix(bytes);
    trimmed.starts_with(b"<")
        && trimmed
            .windows(4)
            .any(|window| window.eq_ignore_ascii_case(b"<svg"))
}

/// Returns whether `bytes` start with the gzip magic used by SVGZ.
#[must_use]
pub fn looks_like_svgz(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1F, 0x8B])
}

fn trim_svg_prefix(bytes: &[u8]) -> &[u8] {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .map_or(bytes, |index| &bytes[index..])
}

fn parse_svg(bytes: &[u8]) -> Result<usvg::Tree, SvgDecodeError> {
    if bytes.len() > MAX_SVG_SOURCE_BYTES {
        return Err(SvgDecodeError::SourceTooLarge);
    }
    usvg::Tree::from_data(bytes, &safe_options()).map_err(|error| SvgDecodeError::Parse(error.to_string()))
}

fn safe_options() -> usvg::Options<'static> {
    let image_href_resolver = usvg::ImageHrefResolver {
        resolve_string: Box::new(|_, _| None),
        ..usvg::ImageHrefResolver::default()
    };
    usvg::Options {
        image_href_resolver,
        fontdb: Arc::clone(system_font_database()),
        ..usvg::Options::default()
    }
}

fn system_font_database() -> &'static Arc<usvg::fontdb::Database> {
    static FONT_DATABASE: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONT_DATABASE.get_or_init(|| {
        let mut database = usvg::fontdb::Database::new();
        database.load_system_fonts();
        Arc::new(database)
    })
}

fn metadata_for_tree(tree: &usvg::Tree, max_pixels: u64) -> Result<SvgMetadata, SvgDecodeError> {
    let size = tree.size().to_int_size();
    let width = size.width();
    let height = size.height();
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(SvgDecodeError::InvalidDimensions)?;
    if pixels > max_pixels {
        return Err(SvgDecodeError::PixelLimitExceeded { max_pixels });
    }
    Ok(SvgMetadata { width, height })
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::{Compression, write::GzEncoder};

    use super::*;

    const RECTANGLE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
        <rect width="40" height="20" fill="#ff0000" fill-opacity="0.5"/>
    </svg>"##;

    #[test]
    fn inspects_and_renders_a_bounded_straight_alpha_preview() -> Result<(), SvgDecodeError> {
        assert_eq!(
            inspect_svg(RECTANGLE, 1_000)?,
            SvgMetadata {
                width: 40,
                height: 20
            }
        );

        let decoded = render_svg_preview(RECTANGLE, 10, 1_000)?;
        assert_eq!(
            decoded.metadata,
            SvgMetadata {
                width: 40,
                height: 20
            }
        );
        assert_eq!((decoded.width, decoded.height), (10, 5));
        assert_eq!(decoded.rgba.len(), 10 * 5 * 4);
        assert!(
            decoded
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] == 255)
        );
        assert!(
            decoded
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[1] == 0 && pixel[2] == 0 && pixel[3] == 128)
        );
        Ok(())
    }

    #[test]
    fn rasterizes_vectors_up_to_the_requested_preview_edge() -> Result<(), SvgDecodeError> {
        let decoded = render_svg_preview(RECTANGLE, 80, 1_000)?;
        assert_eq!((decoded.width, decoded.height), (80, 40));
        assert_eq!(decoded.rgba.len(), 80 * 40 * 4);
        assert!(
            decoded
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] == 255)
        );
        Ok(())
    }

    #[test]
    fn view_box_only_svg_uses_the_requested_preview_edge() -> Result<(), SvgDecodeError> {
        const ICON: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <rect width="24" height="24" fill="#00aa00"/>
        </svg>"##;
        assert_eq!(
            inspect_svg(ICON, 1_000)?,
            SvgMetadata {
                width: 24,
                height: 24
            }
        );
        let decoded = render_svg_preview(ICON, 96, 10_000)?;
        assert_eq!((decoded.width, decoded.height), (96, 96));
        Ok(())
    }

    #[test]
    fn sniffs_svg_prefixes_without_mistaking_binary_payloads() {
        assert!(looks_like_svg(RECTANGLE));
        assert!(looks_like_svg(
            b"\xEF\xBB\xBF<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>"
        ));
        assert!(!looks_like_svg(b"\x89PNG\r\n\x1a\n<svg"));
        assert!(!looks_like_svg(b"not xml"));
        assert!(looks_like_svgz(&[0x1F, 0x8B, 0x08]));
        assert!(!looks_like_svgz(RECTANGLE));
    }

    #[test]
    fn rejects_malformed_and_excessive_svg_sources() {
        assert!(matches!(
            inspect_svg(b"<svg", 1_000),
            Err(SvgDecodeError::Parse(_))
        ));
        assert_eq!(
            inspect_svg(
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"/>"#,
                9_999,
            ),
            Err(SvgDecodeError::PixelLimitExceeded { max_pixels: 9_999 })
        );
        assert_eq!(
            inspect_svg(&vec![b' '; MAX_SVG_SOURCE_BYTES + 1], u64::MAX),
            Err(SvgDecodeError::SourceTooLarge)
        );
    }

    #[test]
    fn disables_arbitrary_local_image_references() {
        let options = safe_options();
        assert!((options.image_href_resolver.resolve_string)("/private/secret.png", &options).is_none());
    }

    fn gzip(bytes: &[u8]) -> Result<Vec<u8>, std::io::Error> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(bytes)?;
        encoder.finish()
    }

    #[test]
    fn inspects_and_renders_svgz_with_the_same_contract_as_svg() -> Result<(), Box<dyn std::error::Error>> {
        let compressed = gzip(RECTANGLE)?;
        assert_eq!(
            inspect_svgz(&compressed, 1_000)?,
            SvgMetadata {
                width: 40,
                height: 20
            }
        );
        let decoded = render_svgz_preview(&compressed, 10, 1_000)?;
        assert_eq!((decoded.width, decoded.height), (10, 5));
        assert!(
            decoded
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] == 255 && pixel[3] == 128)
        );
        Ok(())
    }

    #[test]
    fn rejects_malformed_and_decompression_bomb_svgz() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            inspect_svgz(b"not gzip", u64::MAX),
            Err(SvgDecodeError::SvgzDecompression)
        );
        let compressed = gzip(&vec![b' '; MAX_SVG_SOURCE_BYTES + 1])?;
        assert_eq!(
            inspect_svgz(&compressed, u64::MAX),
            Err(SvgDecodeError::SourceTooLarge)
        );
        Ok(())
    }
}
