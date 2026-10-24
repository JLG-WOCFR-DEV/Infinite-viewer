//! zune-jpegxl 24 MP lossless output of the bench scene: jxl-oxide vs ImageIO.
use hdr_fidelity_spike::{apple::Helper, bench, color};
use zune_core::{bit_depth::BitDepth, colorspace::ColorSpace, options::EncoderOptions};
fn main() {
    let h = Helper::build("scripts/apple_imageio.swift".as_ref(), "target/apple".as_ref()).expect("helper");
    let (w, ht) = (6000u32, 4000u32);
    let scene = bench::photo_like(w, ht);
    let to709 = color::conversion(color::Primaries::Rec2020, color::Primaries::Srgb);
    let raw: Vec<u8> = scene
        .iter()
        .flat_map(|p| color::soft_clip(color::Primaries::Srgb, color::mul_vec(&to709, p.map(f64::from))).map(|c| (color::srgb_oetf(c) * 65535.0).round() as u16))
        .flat_map(u16::to_ne_bytes)
        .collect();
    for threads in [1u8, 8] {
        let mut out = Vec::new();
        let options = EncoderOptions::new(w as usize, ht as usize, ColorSpace::RGB, BitDepth::Sixteen).set_num_threads(threads);
        let r = zune_jpegxl::JxlSimpleEncoder::new(&raw, options).encode(&mut out);
        let decoded = hdr_fidelity_spike::decode::decode_jxl(&out).map(|d| d.width);
        let imageio = h.decode_hdr(&out, "jxl", "jxl", 1.0).map(|d| d.summary["width"].clone());
        println!("threads {threads}: encode {:?} {} bytes -> jxl-oxide {:?} imageio {:?}", r.map(|_| ()), out.len(), decoded, imageio);
    }
}
