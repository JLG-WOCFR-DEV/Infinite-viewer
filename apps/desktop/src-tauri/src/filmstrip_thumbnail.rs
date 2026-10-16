//! JPEG cells for the Photo neighbour rail.
//!
//! Cached previews stay RGBA on disk. This protocol transcodes one bounded thumbnail
//! per request. The pixels never travel through a Tauri command.

use std::path::Path;

use cache_store::{CacheStore, RgbaPreview, decode_rgba_preview};
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use tauri::http::{HeaderValue, Request, Response, StatusCode, header};
use tauri::{AppHandle, UriSchemeContext, UriSchemeResponder, Wry};

use crate::preview_cache::preview_cache_root;

const SCHEME: &str = "ivthumb";
const MAX_EDGE: u32 = 640;
const JPEG_QUALITY: u8 = 75;

/// Attaches the filmstrip thumbnail protocol before any window is created.
#[must_use]
pub fn install(builder: tauri::Builder<Wry>) -> tauri::Builder<Wry> {
    builder.register_asynchronous_uri_scheme_protocol(SCHEME, |ctx, request, responder| {
        serve(&ctx, request, responder);
    })
}

fn serve(ctx: &UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let app = ctx.app_handle().clone();
    let started = std::thread::Builder::new()
        .name("iv-filmstrip-thumb".to_owned())
        .spawn(move || responder.respond(thumbnail_response(&app, &request)));
    if let Err(error) = started {
        eprintln!("filmstrip thumbnail thread did not start: {error}");
    }
}

fn thumbnail_response(app: &AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(relative) = accepted_thumbnail_relative(request.uri().path()) else {
        return empty(StatusCode::NOT_FOUND);
    };
    match jpeg_for_app(app, relative) {
        Ok(bytes) => jpeg_response(bytes),
        Err(ThumbnailError::RejectedPath | ThumbnailError::Unreadable | ThumbnailError::NotAPreview) => {
            empty(StatusCode::NOT_FOUND)
        }
        Err(ThumbnailError::TooLarge | ThumbnailError::Encode) => empty(StatusCode::BAD_REQUEST),
    }
}

fn jpeg_for_app(app: &AppHandle, relative: &str) -> Result<Vec<u8>, ThumbnailError> {
    let root = preview_cache_root(app).map_err(|_| ThumbnailError::Unreadable)?;
    let cache = CacheStore::open(root).map_err(|_| ThumbnailError::Unreadable)?;
    jpeg_from_cache(&cache, relative)
}

fn jpeg_response(bytes: Vec<u8>) -> Response<Vec<u8>> {
    let mut response = Response::new(bytes);
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    let _ = headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    let _ = headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    response
}

fn empty(status: StatusCode) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    *response.status_mut() = status;
    headers_insert_text(&mut response);
    response
}

fn headers_insert_text(response: &mut Response<Vec<u8>>) {
    let _ = response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum ThumbnailError {
    #[error("thumbnail path is not a bounded cache preview")]
    RejectedPath,
    #[error("thumbnail cache could not be read")]
    Unreadable,
    #[error("cached bytes are not a preview")]
    NotAPreview,
    #[error("preview is larger than a filmstrip cell")]
    TooLarge,
    #[error("preview could not be encoded as jpeg")]
    Encode,
}

/// Accepts only a cache-relative browse thumbnail such as `ab/cd/hash/g0001/decoder-2/srgb/thumbnail/lod-160.rgba`.
#[must_use]
pub fn accepted_thumbnail_relative(path: &str) -> Option<&str> {
    let relative = path.trim_start_matches('/');
    if relative.is_empty()
        || relative.len() > 512
        || relative
            .bytes()
            .any(|byte| matches!(byte, 0 | b'\\' | b':' | b'%' | b'?'))
        || relative
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    let mut parts = relative.rsplitn(3, '/');
    let file = parts.next()?;
    let folder = parts.next()?;
    let prefix = parts.next()?;
    if folder != "thumbnail" || prefix.is_empty() {
        return None;
    }
    let edge = file.strip_prefix("lod-")?.strip_suffix(".rgba")?;
    let edge = edge.parse::<u32>().ok()?;
    if edge == 0 || edge > MAX_EDGE {
        return None;
    }
    let segments = prefix.split('/');
    let mut has_current_decoder = false;
    let mut prefix_ok = true;
    for part in segments {
        if part.is_empty() || !segment_ok(part) {
            prefix_ok = false;
            break;
        }
        if part == "decoder-2" {
            has_current_decoder = true;
        }
    }
    (prefix_ok && has_current_decoder).then_some(relative)
}

fn segment_ok(part: &str) -> bool {
    part.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn jpeg_from_cache(cache: &CacheStore, relative: &str) -> Result<Vec<u8>, ThumbnailError> {
    if accepted_thumbnail_relative(relative).is_none() {
        return Err(ThumbnailError::RejectedPath);
    }
    let payload = cache
        .read_relative(Path::new(relative))
        .map_err(|_| ThumbnailError::Unreadable)?;
    let preview = decode_rgba_preview(&payload).map_err(|_| ThumbnailError::NotAPreview)?;
    encode_preview_jpeg(&preview)
}

fn encode_preview_jpeg(preview: &RgbaPreview) -> Result<Vec<u8>, ThumbnailError> {
    if preview.width == 0 || preview.height == 0 || preview.width > MAX_EDGE || preview.height > MAX_EDGE {
        return Err(ThumbnailError::TooLarge);
    }
    let rgba = image::RgbaImage::from_raw(preview.width, preview.height, preview.pixels.clone())
        .ok_or(ThumbnailError::NotAPreview)?;
    let rgb = image::DynamicImage::ImageRgba8(rgba).into_rgb8();
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
        .encode(
            rgb.as_raw(),
            preview.width,
            preview.height,
            ExtendedColorType::Rgb8,
        )
        .map_err(|_| ThumbnailError::Encode)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{ThumbnailError, accepted_thumbnail_relative, encode_preview_jpeg};
    use cache_store::{decode_rgba_preview, encode_rgba_preview};

    const SAMPLE: &str = "ab/cd/deadbeef/g0001/decoder-2/srgb/thumbnail/lod-160.rgba";

    #[test]
    fn accepts_a_cache_relative_browse_thumbnail() {
        assert_eq!(accepted_thumbnail_relative(SAMPLE), Some(SAMPLE));
        assert_eq!(accepted_thumbnail_relative(&format!("/{SAMPLE}")), Some(SAMPLE));
    }

    #[test]
    fn rejects_paths_that_are_not_bounded_cache_thumbnails() {
        let rejected = [
            "../thumbnail/lod-160.rgba",
            "/Users/photo.jpg",
            "ab/cd/thumbnail/lod-160.webp",
            "ab/cd/focus-preview/lod-160.rgba",
            "thumbnail/lod-160.rgba",
            "ab/cd/thumbnail/lod-0.rgba",
            "ab/cd/thumbnail/lod-641.rgba",
            "ab/../../thumbnail/lod-160.rgba",
            "ab/cd/thumbnail/lod-160.rgba%00",
            r"ab\cd\thumbnail\lod-160.rgba",
            "ab/cd/deadbeef/g0001/decoder-1/srgb/thumbnail/lod-160.rgba",
        ];
        for path in rejected {
            assert_eq!(accepted_thumbnail_relative(path), None, "{path}");
        }
    }

    #[test]
    fn transcodes_a_tiny_cached_preview_to_jpeg() -> Result<(), Box<dyn std::error::Error>> {
        let pixels = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 0, 0, 255];
        let payload = encode_rgba_preview(2, 2, 8, &pixels)?;
        let preview = decode_rgba_preview(&payload)?;
        let jpeg = encode_preview_jpeg(&preview)?;
        assert_eq!(jpeg.first().copied(), Some(0xFF));
        assert_eq!(jpeg.get(1).copied(), Some(0xD8));
        Ok(())
    }

    #[test]
    fn refuses_a_preview_above_the_filmstrip_edge() -> Result<(), Box<dyn std::error::Error>> {
        let pixels = vec![0; 641 * 4];
        let payload = encode_rgba_preview(641, 1, 641 * 4, &pixels)?;
        let preview = decode_rgba_preview(&payload)?;
        assert_eq!(encode_preview_jpeg(&preview), Err(ThumbnailError::TooLarge));
        Ok(())
    }
}
