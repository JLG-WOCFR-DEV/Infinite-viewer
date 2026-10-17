use super::*;

pub fn request(key: u128, text: &str) -> TextTileRequest {
    TextTileRequest {
        key,
        text: Arc::from(text),
        note_size: [256.0, 160.0],
        origin_px: [0.0; 2],
        scale: 1.0,
        size_px: [256, 160],
        foreground: [240, 240, 240],
    }
}

#[test]
fn validates_text_and_geometry_before_any_font_or_pixel_work() {
    let good = request(1, "e\u{301} שלום العربية 日本語\n\t");
    assert!(good.validate().is_ok());
    let mut bad = good.clone();
    bad.text = Arc::from("x".repeat(MAX_TEXT_BYTES + 1));
    assert_eq!(bad.validate(), Err(TextError::InvalidRequest));
    for text in ["\0", "\u{85}", "\u{1b}"] {
        bad = good.clone();
        bad.text = Arc::from(text);
        assert!(bad.validate().is_err());
    }
    for value in [f32::NAN, f32::INFINITY, -1.0, 0.0, 1.0e10] {
        bad = good.clone();
        bad.note_size[0] = value;
        assert!(bad.validate().is_err());
    }
    for value in [f32::NAN, 0.0, 64.0] {
        bad = good.clone();
        bad.scale = value;
        assert!(bad.validate().is_err());
    }
    for value in [0, MAX_TILE_EDGE + 1] {
        bad = good.clone();
        bad.size_px[0] = value;
        assert!(bad.validate().is_err());
    }
    bad = good;
    bad.origin_px[0] = 0.5;
    assert!(bad.validate().is_err());
}

#[test]
fn unicode_notes_wrap_preserve_color_glyphs_and_obey_note_clip() -> Result<(), TextError> {
    let mut raster = TextRasterizer::new();
    for text in [
        "Une note très longue avec accents — été. Elle doit passer à la ligne.",
        "Bonjour שלום العربية 123",
        "日本語の文章。中文测试。한글 시험.",
        "e\u{301} et 👩🏽‍💻\nUne deuxième ligne",
    ] {
        let input = request(1, text);
        let tile = raster.rasterize(&input, || false)?;
        assert_eq!(tile.missing_glyphs, 0, "missing glyphs in synthetic script case");
        assert!(tile.rgba.chunks_exact(4).any(|p| p[3] > 0));
        for (index, pixel) in tile.rgba.chunks_exact(4).enumerate() {
            if index % 256 < 12 || index % 256 >= 244 || index / 256 < 12 || index / 256 >= 148 {
                assert_eq!(pixel, [0; 4], "text outside note padding");
            }
        }
    }
    let emoji = raster.rasterize(&request(2, "🌈"), || false)?;
    assert!(
        emoji
            .rgba
            .chunks_exact(4)
            .any(|p| p[3] > 0 && (p[0] != p[1] || p[1] != p[2])),
        "color glyph must keep its colors"
    );
    let empty = raster.rasterize(&request(3, ""), || false)?;
    assert!(empty.rgba.iter().all(|v| *v == 0));
    assert!(matches!(
        raster.rasterize(&request(4, "cancelled"), || true),
        Err(TextError::Superseded)
    ));
    Ok(())
}

#[test]
fn adjacent_tiles_match_a_whole_raster_at_fractional_and_retina_scales() -> Result<(), TextError> {
    let mut raster = TextRasterizer::new();
    for scale in [0.75, 1.0, 2.0] {
        let mut input = request(
            1,
            "Fragments accentués e\u{301} — שלום\n日本語 et 👩🏽‍💻 en plusieurs lignes.",
        );
        input.scale = scale;
        input.size_px = [512, 320];
        let whole = raster.rasterize(&input, || false)?;
        for origin in [[0_u16, 0], [256, 0], [0, 160], [256, 160]] {
            input.origin_px = origin.map(f64::from);
            input.size_px = [256, 160];
            let tile = raster.rasterize(&input, || false)?;
            for y in 0..160 {
                let a = y * 256 * 4;
                let b = ((y + usize::from(origin[1])) * 512 + usize::from(origin[0])) * 4;
                assert_eq!(&tile.rgba[a..a + 256 * 4], &whole.rgba[b..b + 256 * 4]);
            }
        }
    }
    Ok(())
}

#[test]
fn maximum_text_and_distant_empty_tiles_stay_bounded_and_missing_glyphs_are_reported() -> Result<(), TextError>
{
    let mut raster = TextRasterizer::new();
    let mut input = request(1, &"a".repeat(MAX_TEXT_BYTES));
    input.note_size = [32.0, 1_000_000_000.0];
    let tile = raster.rasterize(&input, || false)?;
    assert_eq!(tile.rgba.len(), 256 * 160 * 4);
    assert!(tile.layout_lines >= MAX_TEXT_BYTES);
    input.origin_px = [1.0e12, 1.0e12];
    let empty = raster.rasterize(&input, || false)?;
    assert!(empty.rgba.iter().all(|v| *v == 0));
    assert_eq!(empty.layout_lines, 0);
    let missing = raster.rasterize(&request(2, "\u{10ffff}"), || false)?;
    assert!(missing.missing_glyphs > 0);
    Ok(())
}
