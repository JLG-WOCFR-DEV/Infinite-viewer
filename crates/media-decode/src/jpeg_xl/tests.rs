use std::error::Error;
use std::io::Cursor;
use std::path::Path;

use base64::Engine as _;
use jxl_oxide::JxlImage;

use super::{interleave_planes, stream_planes};

/// `jxl-oxide` reports errors that are `Send` and `Sync`.
type Failure = Box<dyn Error + Send + Sync>;
type TestResult = Result<(), Failure>;

fn fixture(name: &str) -> Result<Vec<u8>, Failure> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(format!("{name}.b64"));
    let encoded: String = std::fs::read_to_string(path)?.split_whitespace().collect();
    Ok(base64::engine::general_purpose::STANDARD.decode(encoded)?)
}

/// The samples the stream writes and those read from the planes, when the planes can be read directly.
fn both_ways(name: &str) -> Result<(Vec<f32>, Option<Vec<f32>>), Failure> {
    let bytes = fixture(name)?;
    let image = JxlImage::builder().read(Cursor::new(&bytes))?;
    let render = image.render_frame(0)?;
    let mut stream = render.stream();
    let (width, channels) = (stream.width() as usize, stream.channels() as usize);
    let count = width * stream.height() as usize * channels;
    let mut streamed = vec![f32::NAN; count];
    assert_eq!(stream.write_to_buffer(&mut streamed), count, "{name}");
    let mut direct = vec![f32::NAN; count];
    let read = interleave_planes(&render, width, channels, &mut direct);
    Ok((streamed, read.then_some(direct)))
}

/// Lot B3 reads the planes of a render on every core instead of its stream, when it can. What it reads is what
/// the stream writes, bit for bit; an image coded in XYB, such as a photo, is read that way.
#[test]
fn planes_read_directly_are_the_stream() -> TestResult {
    let mut direct_reads = 0;
    for name in [
        "cjxl-xyb-hlg-256x48.jxl",
        "cjxl-lossy-modular-16bit-256x48.jxl",
        "cjxl-lossless-pq-16bit-256x48.jxl",
        "cjxl-lossless-display-p3-icc-16bit-256x48.jxl",
    ] {
        let (streamed, direct) = both_ways(name)?;
        if let Some(direct) = direct {
            direct_reads += 1;
            let same = streamed
                .iter()
                .zip(&direct)
                .all(|(a, b)| a.to_bits() == b.to_bits());
            assert!(
                same && streamed.len() == direct.len(),
                "{name}: the planes differ from the stream"
            );
        }
    }
    let (_, xyb) = both_ways("cjxl-xyb-hlg-256x48.jxl")?;
    assert!(xyb.is_some(), "an XYB image must be read from its planes");
    assert!(direct_reads >= 1);
    Ok(())
}

/// A layout the planes do not have is left to the stream: another channel count, or another size.
#[test]
fn planes_of_another_layout_are_left_to_the_stream() -> TestResult {
    let bytes = fixture("cjxl-xyb-hlg-256x48.jxl")?;
    let image = JxlImage::builder().read(Cursor::new(&bytes))?;
    let render = image.render_frame(0)?;
    assert!(stream_planes(&render, 256, 48, 3).is_some());
    assert!(stream_planes(&render, 256, 48, 4).is_none());
    assert!(stream_planes(&render, 255, 48, 3).is_none());
    assert!(stream_planes(&render, 256, 47, 3).is_none());
    let mut samples = vec![0.0_f32; 256 * 48 * 4];
    assert!(!interleave_planes(&render, 256, 4, &mut samples));
    assert!(!interleave_planes(&render, 0, 3, &mut samples));
    Ok(())
}
