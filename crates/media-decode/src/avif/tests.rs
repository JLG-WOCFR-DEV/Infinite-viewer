use image::metadata::Orientation;

use super::{Rect, Siting, crop, crop_rect, interleave_alpha, orientation, taps};

fn clap(width: u32, height: u32, x: i32, y: i32) -> avif_rust::CleanAperture {
    avif_rust::CleanAperture {
        width_n: width,
        width_d: 1,
        height_n: height,
        height_d: 1,
        horizontal_offset_n: u32::from_ne_bytes(x.to_ne_bytes()),
        horizontal_offset_d: 1,
        vertical_offset_n: u32::from_ne_bytes(y.to_ne_bytes()),
        vertical_offset_d: 1,
    }
}

#[test]
fn siting_comes_from_the_av1c_record() {
    assert_eq!(
        Siting::from_av1_config(Some(&[0x81, 0x0d, 0x0d, 0x00])),
        Siting::Left
    );
    assert_eq!(
        Siting::from_av1_config(Some(&[0x81, 0x0d, 0x0c | 2, 0x00])),
        Siting::TopLeft
    );
    assert_eq!(
        Siting::from_av1_config(Some(&[0x81, 0x0d, 0x0c, 0x00])),
        Siting::Centre
    );
    assert_eq!(Siting::from_av1_config(None), Siting::Centre);
}

#[test]
fn centred_chroma_blends_a_quarter_of_the_neighbour() {
    let centred = taps(0..4, 1, false, 2);
    // Luma 0 and 3 sit outside the chroma samples' span and clamp; 1 and 2 blend a quarter of the neighbour.
    assert_eq!((centred[0].first, centred[0].weight), (0, 0.0));
    assert_eq!((centred[1].first, centred[1].second), (0, 1));
    assert!((centred[1].weight - 0.25).abs() < 1e-6);
    assert!((centred[2].weight - 0.75).abs() < 1e-6);
    assert_eq!((centred[3].first, centred[3].second), (1, 1));
    let cosited = taps(0..3, 1, true, 2);
    assert_eq!((cosited[0].first, cosited[0].weight), (0, 0.0));
    assert!((cosited[1].weight - 0.5).abs() < 1e-6);
    assert_eq!((cosited[2].first, cosited[2].weight), (1, 0.0));
    let full = taps(5..7, 0, false, 8);
    assert_eq!((full[0].first, full[1].first, full[1].weight), (5, 6, 0.0));
}

#[test]
fn irot_then_imir_compose_into_one_orientation() {
    assert_eq!(orientation(None, None), Orientation::NoTransforms);
    // irot turns anticlockwise; EXIF orientations are named clockwise.
    assert_eq!(orientation(Some(1), None), Orientation::Rotate270);
    assert_eq!(orientation(Some(3), None), Orientation::Rotate90);
    assert_eq!(orientation(None, Some(0)), Orientation::FlipHorizontal);
    assert_eq!(orientation(None, Some(1)), Orientation::FlipVertical);
    assert_eq!(orientation(Some(2), Some(0)), Orientation::FlipVertical);
    assert_eq!(orientation(Some(1), Some(0)), Orientation::Rotate270FlipH);
    assert_eq!(orientation(Some(1), Some(1)), Orientation::Rotate90FlipH);
    assert_eq!(orientation(Some(3), Some(0)), Orientation::Rotate90FlipH);
}

#[test]
fn clap_crops_around_the_centre_offset() {
    assert_eq!(
        crop_rect(&clap(2, 2, 0, 0), 4, 4),
        Some(Rect {
            x: 1,
            y: 1,
            width: 2,
            height: 2
        })
    );
    assert_eq!(
        crop_rect(&clap(2, 2, -1, 1), 4, 4),
        Some(Rect {
            x: 0,
            y: 2,
            width: 2,
            height: 2
        })
    );
    // The whole picture, a crop off whole pixels, or one outside the picture is ignored.
    assert_eq!(crop_rect(&clap(4, 4, 0, 0), 4, 4), None);
    assert_eq!(crop_rect(&clap(3, 3, 0, 0), 4, 4), None);
    assert_eq!(crop_rect(&clap(2, 2, 2, 0), 4, 4), None);
    let samples: Vec<u16> = (0..16).collect();
    let rect = Rect {
        x: 1,
        y: 2,
        width: 2,
        height: 1,
    };
    assert_eq!(crop(&samples, 4, 1, &rect), vec![9, 10]);
}

#[test]
fn premultiplied_alpha_is_divided_out() {
    let rgb = [16_384, 32_768, 0, 1_000, 2_000, 3_000];
    let straight = interleave_alpha(&rgb, &[32_768, 0], true);
    assert_eq!(&straight[..4], &[32_768, 65_535, 0, 32_768]);
    // Fully transparent pixels keep their colour rather than dividing by zero.
    assert_eq!(&straight[4..], &[1_000, 2_000, 3_000, 0]);
    assert_eq!(
        interleave_alpha(&rgb, &[32_768, 0], false)[..4],
        [16_384, 32_768, 0, 32_768]
    );
}
