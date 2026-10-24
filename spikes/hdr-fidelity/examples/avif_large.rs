//! Is the 24 MP rav1e AVIF valid (ImageIO) and does avif-rust decode it? Varies tiling.
use hdr_fidelity_spike::{apple::Helper, bench, color, decode, fixtures};
fn main() {
    let h = Helper::build("scripts/apple_imageio.swift".as_ref(), "target/apple".as_ref()).expect("helper");
    for (w, ht) in [(1732u32, 1155u32), (6000, 4000)] {
        let scene = bench::photo_like(w, ht);
        let signal: Vec<color::Rgb> = scene.iter().map(|p| p.map(|c| color::pq_inverse_eotf(f64::from(c) * color::REFERENCE_WHITE_NITS))).collect();
        let bytes = fixtures::avif10_raster(w, ht, signal.into_iter(), 16, false, 40);
        let t = std::time::Instant::now();
        let rust = decode::decode_avif(&bytes).map(|d| d.width);
        println!("{w}x{ht}: {} bytes; avif-rust {:?} in {:?}", bytes.len(), rust, t.elapsed());
        let t = std::time::Instant::now();
        println!("  imageio {:?} in {:?}", h.decode_hdr(&bytes, "avif", "avif", 1.0).map(|d| d.summary), t.elapsed());
        std::fs::write(format!("target/apple/large-{w}.avif"), &bytes).ok();
    }
}
