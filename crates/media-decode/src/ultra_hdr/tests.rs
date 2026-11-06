use super::{apple_maker_tags, second_image, segments};

/// A JPEG header with one APP2 `MPF` segment whose index says the second image starts `offset` bytes after the TIFF
/// header and runs for `size` bytes, followed by `padding` bytes.
fn multi_picture(little: bool, offset: u32, size: u32, padding: &[u8]) -> Vec<u8> {
    let u16b = |v: u16| if little { v.to_le_bytes() } else { v.to_be_bytes() };
    let u32b = |v: u32| if little { v.to_le_bytes() } else { v.to_be_bytes() };
    let mut tiff: Vec<u8> = if little {
        b"II*\0".to_vec()
    } else {
        b"MM\0*".to_vec()
    };
    tiff.extend(u32b(8));
    tiff.extend(u16b(2));
    tiff.extend(u16b(0xb001)); // number of images, skipped
    tiff.extend(u16b(4));
    tiff.extend(u32b(1));
    tiff.extend(u32b(2));
    tiff.extend(u16b(0xb002));
    tiff.extend(u16b(7));
    tiff.extend(u32b(32));
    tiff.extend(u32b(38)); // the entries follow the directory
    tiff.extend(u32b(0));
    tiff.extend([0; 16]);
    tiff.extend(u32b(0));
    tiff.extend(u32b(size));
    tiff.extend(u32b(offset));
    tiff.extend([0; 4]);
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe2];
    let length = u16::try_from(tiff.len() + 6).unwrap_or(u16::MAX);
    jpeg.extend(length.to_be_bytes());
    jpeg.extend(b"MPF\0");
    jpeg.extend(tiff);
    jpeg.extend(padding);
    jpeg
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn the_index_locates_the_second_image_in_both_byte_orders() {
    for little in [true, false] {
        let jpeg = multi_picture(little, 70, 4, &[0; 8]);
        // Six bytes of header before the TIFF data: offset 70 is byte 80 of the file.
        let mut file = jpeg.clone();
        file.resize(80, 0);
        file.extend([0xff, 0xd8, 0xff, 0xd9]);
        assert_eq!(second_image(&file), Some(80..84), "little: {little}");
    }
}

#[test]
fn an_index_that_points_elsewhere_is_ignored() {
    // Outside the file, then at something that is not a JPEG.
    assert_eq!(second_image(&multi_picture(true, 5_000, 4, &[0; 8])), None);
    let mut file = multi_picture(false, 70, 4, &[0; 8]);
    file.resize(90, 0);
    assert_eq!(second_image(&file), None);
    assert_eq!(second_image(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None);
}

#[test]
fn segments_stop_at_the_scan_and_at_a_truncated_header() {
    let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 3, 7, 0xff, 0xda, 0, 2, 9];
    assert_eq!(segments(&jpeg).collect::<Vec<_>>(), [(0xe0, &[7][..])]);
    assert_eq!(segments(&[0xff, 0xd8, 0xff, 0xe0, 0, 9, 1]).count(), 0);
}

#[test]
fn maker_note_tags_are_read_from_exif() -> TestResult {
    let mut note = b"Apple iOS\0\0\x01MM".to_vec();
    let directory = note.len();
    note.extend(2_u16.to_be_bytes());
    let values = directory + 2 + 2 * 12;
    for (index, tag) in [33_u16, 48].into_iter().enumerate() {
        note.extend(tag.to_be_bytes());
        note.extend(10_u16.to_be_bytes());
        note.extend(1_u32.to_be_bytes());
        note.extend(u32::try_from(values + index * 8)?.to_be_bytes());
    }
    for (numerator, denominator) in [(3_i32, 2_i32), (-1, 4)] {
        note.extend(numerator.to_be_bytes());
        note.extend(denominator.to_be_bytes());
    }
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpeg.extend(u16::try_from(note.len() + 8)?.to_be_bytes());
    jpeg.extend(b"Exif\0\0");
    jpeg.extend(note);
    assert_eq!(apple_maker_tags(&jpeg), Some((1.5, -0.25)));
    assert_eq!(apple_maker_tags(&[0xff, 0xd8]), None);
    Ok(())
}
