//! Links exactly one candidate decoder, chosen by feature, so the stripped size of this binary minus the size of
//! the build without any feature is what that decoder adds. The input comes from the command line, so nothing is
//! optimised away.

use std::io::Cursor;

fn main() {
    let bytes = std::env::args()
        .nth(1)
        .map(std::fs::read)
        .and_then(Result::ok)
        .unwrap_or_default();
    let _ = &bytes;
    // The YUV planes, as the candidates read them: the RGBA conversion is not part of the decoder's weight.
    #[cfg(feature = "avif-rust")]
    if let Ok(frame) = avif_rust::decode_frame_bytes(&bytes) {
        println!("{}", frame.buffers.planes.len());
    }
    #[cfg(feature = "avif-rust-next")]
    if let Ok(frame) = avif_rust_next::decode_frame_bytes(&bytes) {
        println!("{}", frame.buffers.planes.len());
    }
    #[cfg(feature = "dav1d")]
    if let Ok(avif) = avif_parse::read_avif(&mut Cursor::new(&bytes))
        && let Ok(mut decoder) = dav1d::Decoder::new()
    {
        let _ = decoder.send_data(avif.primary_item.to_vec(), None, None, None);
        println!("{}", decoder.get_picture().map(|p| p.width()).unwrap_or(0));
    }
    #[cfg(feature = "jxl-oxide")]
    if let Ok(image) = jxl_oxide::JxlImage::builder().read(Cursor::new(&bytes)) {
        println!(
            "{}",
            image
                .render_frame(0)
                .map(|r| r.image_all_channels().buf().len())
                .unwrap_or(0)
        );
    }
    let _ = Cursor::new(&bytes);
}
