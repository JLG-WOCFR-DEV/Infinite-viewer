//! Exploratory: what do ImageIO / CoreImage write and decode for the synthetic charts?

use hdr_fidelity_spike::{apple::Helper, decode, fixtures, gainmap};

fn main() {
    let h = Helper::build("scripts/apple_imageio.swift".as_ref(), "target/apple".as_ref()).expect("helper");
    let pq = fixtures::pq_ramp();
    let (c8, c15) = (pq.centre(8), pq.centre(15));
    for ext in ["avif", "heic"] {
        match h.encode_pq(&pq, ext) {
            Ok(bytes) => {
                println!("{ext}: {} bytes", bytes.len());
                if ext == "avif" {
                    match decode::decode_avif(&bytes) {
                        Ok(d) => println!("  rust avif: {:?}\n    203nit {:?} 1000nit {:?}", d.source, d.pixel(c8.0, c8.1), d.pixel(c15.0, c15.1)),
                        Err(e) => println!("  rust avif error {e}"),
                    }
                }
                match h.decode_hdr(&bytes, ext, "imageio", 1.0) {
                    Ok(d) => {
                        let im = d.image.expect("image");
                        println!("  imageio {}\n    203nit {:?} 1000nit {:?}", d.summary, im.pixel(c8.0, c8.1), im.pixel(c15.0, c15.1));
                    }
                    Err(e) => println!("  imageio error {e}"),
                }
            }
            Err(e) => println!("{ext} encode error {e}"),
        }
    }
    for ext in ["heic", "jpg"] {
        match h.encode_gain_map(ext) {
            Ok(bytes) => {
                println!("gainmap {ext}: {} bytes", bytes.len());
                if ext == "jpg" {
                    match gainmap::find_gain_map_jpeg(&bytes) {
                        Some((off, p, s)) => println!(
                            "  map at {off}; primary icc {:?} iso {:?}; map iso {:?}\n  map xmp {:?}",
                            p.icc.as_ref().map(Vec::len),
                            p.iso.as_ref().map(Vec::len),
                            s.iso.as_ref().map(|v| v.iter().take(16).copied().collect::<Vec<_>>()),
                            s.xmp.as_ref().map(|x| x.chars().take(600).collect::<String>())
                        ),
                        None => println!("  no gain map jpeg found"),
                    }
                    match decode::decode_gain_map_jpeg(&bytes, Some(10.0)) {
                        Ok(d) => println!("  rust: {:?}\n    white {:?} spec4 {:?}", d.gain_map.as_ref().map(|g| &g.metadata), d.pixel(8 + 16 * 2, 8), d.pixel(8 + 16 * 5, 8)),
                        Err(e) => println!("  rust err {e}"),
                    }
                }
                match h.decode_hdr(&bytes, ext, "imageio", 1.0) {
                    Ok(d) => {
                        let im = d.image.expect("image");
                        println!("  imageio {}\n    white {:?} spec4 {:?}", d.summary, im.pixel(8 + 16 * 2, 8), im.pixel(8 + 16 * 5, 8));
                    }
                    Err(e) => println!("  imageio error {e}"),
                }
            }
            Err(e) => println!("gainmap {ext} encode error {e}"),
        }
    }
}
