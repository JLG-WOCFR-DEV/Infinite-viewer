use decoded_image::{
    AssumedColor, ColorSignal, DecodedImage, GainMap, GainMapChannel, GainMapMetadata, SourceEncoding, f16,
};

use super::{HEADER_BYTES, ImageRegion, Layout, Publication, RegionName, STATE_COMPLETE, Stage, os, publish};
use crate::TransportError;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SESSION: u64 = 0x1234_5678_9abc_def0;

/// A name no other test uses: tests run in parallel in one process.
fn name(line: u32) -> (RegionName, u64) {
    let session = SESSION ^ u64::from(line) ^ (u64::from(std::process::id()) << 32);
    (RegionName::new(session, 0), session)
}

fn image(gain_map: bool) -> Result<DecodedImage, Box<dyn std::error::Error>> {
    let pixels: Vec<f16> = (0..16_u16).map(|v| f16::from_f32(f32::from(v) / 4.0)).collect();
    let map = if gain_map {
        let channel = GainMapChannel::new(0.0, 2.0, 1.0, 0.0, 0.0)?;
        let metadata = GainMapMetadata::new(0.0, 2.0, true, vec![channel])?;
        let samples = vec![f16::from_f32(0.5); 2];
        Some(GainMap::new(
            2,
            1,
            1,
            samples,
            metadata,
            atlas_color_core::primaries::Primaries::DisplayP3,
        )?)
    } else {
        None
    };
    let source = SourceEncoding::new(
        "test",
        10,
        false,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        Some(400.0),
    )?;
    Ok(DecodedImage::new(
        2,
        2,
        pixels,
        source,
        DecodedImage::working_description(3.5)?,
        map,
    )?)
}

fn written(name: &RegionName, session: u64, generation: u64) -> Result<u64, Box<dyn std::error::Error>> {
    let publication = Publication {
        name,
        session,
        generation,
    };
    Ok(publish(&image(true)?, &publication, &mut |_| {})?)
}

#[test]
fn a_region_gives_the_same_image_back_and_loses_its_name() -> TestResult {
    let (name, session) = name(line!());
    let original = image(true)?;
    let publication = Publication {
        name: &name,
        session,
        generation: 7,
    };
    let mut stages = Vec::new();
    let total = publish(&original, &publication, &mut |stage| stages.push(stage))?;
    assert_eq!(
        stages,
        [Stage::HeaderWritten, Stage::HalfWritten, Stage::Complete]
    );
    let received = ImageRegion::open(&name, session, 7, total)?.into_image()?;
    assert_eq!(received, original);
    assert!(
        format!("{:?}", received.gain_map()).contains("shared"),
        "read in place"
    );
    assert!(
        matches!(os::Mapping::open(&name), Err(TransportError::Memory(_))),
        "the name is gone"
    );
    Ok(())
}

#[test]
fn an_image_without_a_gain_map_crosses_too() -> TestResult {
    let (name, session) = name(line!());
    let original = image(false)?;
    let publication = Publication {
        name: &name,
        session,
        generation: 1,
    };
    let total = publish(&original, &publication, &mut |_| {})?;
    assert_eq!(
        ImageRegion::open(&name, session, 1, total)?.into_image()?,
        original
    );
    Ok(())
}

#[test]
fn the_pixels_start_on_a_page() -> TestResult {
    let layout = Layout::new(100, 16).ok_or("layout")?;
    assert_eq!(layout.pixels, 16_384);
    assert_eq!(layout.total, 16_384 + 32);
    assert_eq!(
        Layout::new(16_384 - HEADER_BYTES as u64, 0)
            .ok_or("layout")?
            .pixels,
        16_384
    );
    assert!(Layout::new(0, u64::MAX / 2).is_none(), "oversized");
    assert!(Layout::new(u64::MAX, 0).is_none(), "overflow");
    Ok(())
}

#[test]
fn a_recycled_generation_is_refused() -> TestResult {
    let (name, session) = name(line!());
    let total = written(&name, session, 3)?;
    assert!(matches!(
        ImageRegion::open(&name, session, 4, total),
        Err(TransportError::StaleGeneration {
            expected: 4,
            found: 3
        })
    ));
    assert!(matches!(os::Mapping::open(&name), Err(TransportError::Memory(_))));
    Ok(())
}

#[test]
fn another_session_is_refused() -> TestResult {
    let (name, session) = name(line!());
    let total = written(&name, session, 3)?;
    assert!(matches!(
        ImageRegion::open(&name, session ^ 1, 3, total),
        Err(TransportError::ForeignSession)
    ));
    Ok(())
}

/// Copies a finished region into one of `len` bytes, after `change`, without its complete state unless asked.
fn tampered(
    name: &RegionName,
    session: u64,
    len: usize,
    complete: bool,
    change: impl Fn(&mut [u8]),
) -> Result<u64, Box<dyn std::error::Error>> {
    let total = written(name, session, 3)?;
    let source = os::Mapping::open(name)?;
    let mut copy = source.bytes()[..usize::try_from(total)?].to_vec();
    change(&mut copy);
    drop(source);
    super::os::unlink(name);
    let mut region = os::Mapping::create(name, len)?;
    let shared = len.min(copy.len());
    region.bytes_mut()[..shared].copy_from_slice(&copy[..shared]);
    region.bytes_mut()[super::STATE_OFFSET..super::STATE_OFFSET + 4]
        .copy_from_slice(&(if complete { STATE_COMPLETE } else { 0 }).to_le_bytes());
    Ok(total)
}

#[test]
fn a_truncated_region_is_refused() -> TestResult {
    let (name, session) = name(line!());
    // The system rounds a region up to a page, so the cut must take a whole page off.
    let total = tampered(&name, session, 16_384, true, |_| {})?;
    assert!(total > 16_384, "{total}");
    assert!(matches!(
        ImageRegion::open(&name, session, 3, total),
        Err(TransportError::Truncated { .. })
    ));
    let (name, session) = self::name(line!());
    let total = tampered(&name, session, 64, true, |_| {})?;
    assert!(ImageRegion::open(&name, session, 3, total).is_err());
    Ok(())
}

#[test]
fn a_region_left_unfinished_is_refused() -> TestResult {
    let (name, session) = name(line!());
    let total = usize::try_from(written(&name, session, 3)?)?;
    let (name, session) = self::name(line!());
    let announced = tampered(&name, session, total, false, |_| {})?;
    assert!(matches!(
        ImageRegion::open(&name, session, 3, announced),
        Err(TransportError::Incomplete)
    ));
    Ok(())
}

#[test]
fn a_corrupted_sample_is_refused() -> TestResult {
    let (name, session) = name(line!());
    let total = usize::try_from(written(&name, session, 3)?)?;
    let (name, session) = self::name(line!());
    let announced = tampered(&name, session, total, true, |bytes| bytes[16_384 + 5] ^= 1)?;
    assert!(matches!(
        ImageRegion::open(&name, session, 3, announced),
        Err(TransportError::Corrupted)
    ));
    Ok(())
}

#[test]
fn sizes_that_disagree_are_refused() -> TestResult {
    let (name, session) = name(line!());
    let total = written(&name, session, 3)?;
    // The worker announced another size than the header's.
    assert!(matches!(
        ImageRegion::open(&name, session, 3, total + 2),
        Err(TransportError::InvalidHeader("sizes"))
    ));
    let (name, session) = self::name(line!());
    let size = usize::try_from(written(&name, session, 3)?)?;
    // The header claims more samples than the region holds.
    let (name, session) = self::name(line!());
    let announced = tampered(&name, session, size, true, |bytes| bytes[56] ^= 8)?;
    assert!(ImageRegion::open(&name, session, 3, announced).is_err());
    Ok(())
}

#[test]
fn a_description_that_breaks_the_contract_is_refused() -> TestResult {
    let (name, session) = name(line!());
    let size = usize::try_from(written(&name, session, 3)?)?;
    // A valid header and checksum around dimensions that do not match the samples.
    let (name, session) = self::name(line!());
    let publication = Publication {
        name: &name,
        session,
        generation: 3,
    };
    let total = publish(&image(true)?, &publication, &mut |_| {})?;
    let source = os::Mapping::open(&name)?;
    let mut copy = source.bytes()[..usize::try_from(total)?].to_vec();
    drop(source);
    os::unlink(&name);
    let at = copy
        .windows(10)
        .position(|w| w == b"\"width\":2,")
        .ok_or("width")?;
    copy[at + 8] = b'3';
    let description = usize::try_from(u64::from_le_bytes(*copy[40..].first_chunk().ok_or("len")?))?;
    let pixels = usize::try_from(u64::from_le_bytes(*copy[48..].first_chunk().ok_or("offset")?))?;
    let sum = super::checksum([&copy[HEADER_BYTES..HEADER_BYTES + description], &copy[pixels..]]);
    copy[64..68].copy_from_slice(&sum.to_le_bytes());
    let mut region = os::Mapping::create(&name, size)?;
    region.bytes_mut().copy_from_slice(&copy);
    drop(region);
    let opened = ImageRegion::open(&name, session, 3, total)?;
    assert!(matches!(
        opened.into_image(),
        Err(TransportError::InvalidDescription(_))
    ));
    Ok(())
}

#[test]
fn names_fit_the_macos_limit() {
    assert!(RegionName::new(u64::MAX, 255).as_str().len() <= 31);
}

/// Not a regular test: run it by name, in release, to see what a large region costs.
#[test]
#[ignore = "a measurement, 800 MB of shared memory"]
fn hundred_megapixels_cross_in_shared_memory() -> TestResult {
    let (name, session) = self::name(line!());
    let (width, height) = (12_248_u32, 8_165_u32);
    let pixels = vec![f16::from_f32(0.5); width as usize * height as usize * 4];
    let source = SourceEncoding::new(
        "test",
        10,
        false,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    let image = DecodedImage::new(
        width,
        height,
        pixels,
        source,
        DecodedImage::working_description(1.0)?,
        None,
    )?;
    let publication = Publication {
        name: &name,
        session,
        generation: 1,
    };
    let start = std::time::Instant::now();
    let total = publish(&image, &publication, &mut |_| {})?;
    let published = start.elapsed();
    let start = std::time::Instant::now();
    let received = ImageRegion::open(&name, session, 1, total)?.into_image()?;
    let opened = start.elapsed();
    assert_eq!(received.pixels().len(), image.pixels().len());
    assert_eq!(received.pixels()[1_000_000], image.pixels()[1_000_000]);
    println!("{total} bytes: publish {published:?}, open and check {opened:?}");
    Ok(())
}
