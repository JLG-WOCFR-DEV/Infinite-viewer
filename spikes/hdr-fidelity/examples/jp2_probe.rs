//! Writes the ColorChecker as 16-bit TIFF (no ICC), lets `sips` convert it to JPEG 2000, decodes
//! with hayro's component API.
use hdr_fidelity_spike::{decode, fixtures};
fn main() {
    let chart = fixtures::colorchecker_srgb();
    let mut tiff = Vec::new();
    chart.rgba16().write_to(&mut std::io::Cursor::new(&mut tiff), image::ImageFormat::Tiff).expect("tiff");
    std::fs::write("target/apple/cc16.tif", &tiff).expect("write");
    let status = std::process::Command::new("sips").args(["-s", "format", "jp2", "target/apple/cc16.tif", "--out", "target/apple/cc16.jp2"]).output().expect("sips");
    println!("sips: {}", status.status);
    let jp2 = std::fs::read("target/apple/cc16.jp2").expect("jp2");
    match decode::decode_jpeg2000(&jp2) {
        Ok(d) => println!("hayro: {:?} white {:?}", d.source, d.pixel(chart.centre(31).0, chart.centre(31).1)),
        Err(e) => println!("hayro err {e}"),
    }
}
