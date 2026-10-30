use std::io::Write;

use std::error::Error;

use super::{Layout, decompress, read_sample, unpack_bits};

type TestResult = Result<(), Box<dyn Error>>;

fn layout(samples: usize, colour: usize, bits: u32) -> Layout {
    Layout {
        width: 2,
        height: 1,
        bits,
        samples,
        colour,
        alpha: None,
        min_is_white: false,
        planar: false,
        little_endian: false,
        chunk_width: 2,
        chunk_height: 1,
    }
}

#[test]
fn odd_depths_are_a_most_significant_bit_first_stream() {
    // 10-bit samples 0x3ff, 0x001, 0x2aa: 1111111111 0000000001 1010101010, padded to 32 bits.
    let row = [0b1111_1111, 0b1100_0000, 0b0001_1010, 0b1010_1000];
    for little_endian in [false, true] {
        assert_eq!(read_sample(&row, 0, 10, little_endian), 0x3ff);
        assert_eq!(read_sample(&row, 1, 10, little_endian), 0x001);
        assert_eq!(read_sample(&row, 2, 10, little_endian), 0x2aa);
    }
    // 12 bits straddle bytes at every other sample.
    assert_eq!(read_sample(&[0xab, 0xcd, 0xef], 0, 12, false), 0xabc);
    assert_eq!(read_sample(&[0xab, 0xcd, 0xef], 1, 12, false), 0xdef);
}

#[test]
fn whole_byte_depths_follow_the_byte_order() {
    let row = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
    assert_eq!(read_sample(&row, 1, 24, false), 0x04_0506);
    assert_eq!(read_sample(&row, 1, 24, true), 0x06_0504);
}

#[test]
fn packbits_expands_literals_and_runs() {
    // A 3-byte literal, a run of 4, a no-op, then a 1-byte literal.
    let raw = [2, 0xaa, 0xbb, 0xcc, 0xfd, 0x11, 0x80, 0, 0x22];
    assert_eq!(
        unpack_bits(&raw),
        [0xaa, 0xbb, 0xcc, 0x11, 0x11, 0x11, 0x11, 0x22]
    );
}

#[test]
fn deflate_and_fill_order_are_undone_before_unpacking() -> TestResult {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&[1, 2, 3, 250])?;
    let deflated = encoder.finish()?;
    assert_eq!(decompress(&deflated, 8, false)?, [1, 2, 3, 250]);
    assert_eq!(decompress(&deflated, 32_946, false)?, [1, 2, 3, 250]);
    let reversed: Vec<u8> = [0b1000_0000_u8, 0b0000_0011]
        .iter()
        .map(|b| b.reverse_bits())
        .collect();
    assert_eq!(decompress(&reversed, 1, true)?, [0b1000_0000, 0b0000_0011]);
    assert!(decompress(&[0], 7, false).is_err());
    Ok(())
}

#[test]
fn planes_interleave_into_pixels() -> TestResult {
    // Two 12-bit RGB pixels stored as three planes of one strip each.
    let planar = Layout {
        planar: true,
        ..layout(3, 3, 12)
    };
    let planes = [
        vec![0x00, 0x1f, 0xff],
        vec![0x00, 0x20, 0x00],
        vec![0x7f, 0xf0, 0x01],
    ];
    assert_eq!(planar.codes(&planes)?, [0x001, 0x002, 0x7ff, 0xfff, 0x000, 0x001]);
    Ok(())
}

#[test]
fn rows_restart_on_a_byte_and_partial_chunks_are_clipped() -> TestResult {
    // A 3×2 10-bit grey image in 2×2 tiles: rows of 20 bits padded to 3 bytes, the right tile half outside.
    let tiled = Layout {
        width: 3,
        height: 2,
        chunk_width: 2,
        chunk_height: 2,
        ..layout(1, 1, 10)
    };
    let tile = |a: u32, b: u32| {
        let row = (a << 14) | (b << 4);
        let bytes = row.to_be_bytes();
        [bytes[1], bytes[2], bytes[3], bytes[1], bytes[2], bytes[3]].to_vec()
    };
    let codes = tiled.codes(&[tile(1, 2), tile(3, 1000)])?;
    assert_eq!(codes, [1, 2, 3, 1, 2, 3]);
    assert!(tiled.codes(&[tile(1, 2), vec![0; 2]]).is_err());
    Ok(())
}

#[test]
fn min_is_white_inverts_and_associated_alpha_divides_out() -> TestResult {
    let grey = Layout {
        min_is_white: true,
        ..layout(1, 1, 10)
    };
    // Codes 0 and 1023 as a 20-bit row.
    assert_eq!(grey.codes(&[vec![0x00, 0x3f, 0xf0]])?, [1023, 0]);
    let premultiplied = Layout {
        alpha: Some(true),
        ..layout(2, 1, 12)
    };
    // (grey 0x400, alpha 0x800), then (grey 0x123, alpha 0): alpha 0 keeps the colour.
    let codes = premultiplied.codes(&[vec![0x40, 0x08, 0x00, 0x12, 0x30, 0x00]])?;
    assert_eq!(codes, [0x800, 0x800, 0x123, 0]);
    let unspecified = layout(2, 1, 12);
    assert_eq!(
        unspecified.codes(&[vec![0x40, 0x08, 0x00, 0x12, 0x30, 0x00]])?,
        [0x400, 0x123]
    );
    Ok(())
}
