//! The cache as its callers use it: every failure of an entry is a miss, never a wrong image.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_color_core::primaries::Primaries;
use decoded_image::{
    AssumedColor, ColorSignal, DecodedImage, GainMap, GainMapChannel, GainMapMetadata, SourceEncoding, f16,
};
use preview_cache::{PIPELINE_VERSION, PreviewCache, PreviewKey, Stored, preview};

type TestResult = Result<(), Box<dyn Error>>;

const BUDGET: u64 = 1 << 30;

/// A gradient with some noise and a highlight, like a small photo.
fn image(width: u32, height: u32, seed: u32) -> Result<DecodedImage, Box<dyn Error>> {
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let noise = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503) ^ seed) >> 28;
            let value =
                (f32::from(u16::try_from(x % 4096)?) / 512.0) + f32::from(u16::try_from(noise)?) / 256.0;
            pixels.extend([value, value * 0.5, 0.25, 1.0].map(f16::from_f32));
        }
    }
    let channel = GainMapChannel::new(0.0, 2.0, 1.0, 1.0 / 64.0, 1.0 / 64.0)?;
    let metadata = GainMapMetadata::new(0.0, 2.0, true, vec![channel])?;
    let map = GainMap::new(
        4,
        2,
        1,
        vec![f16::from_f32(0.5); 8],
        metadata,
        Primaries::DisplayP3,
    )?;
    let source = SourceEncoding::new(
        "jpeg",
        8,
        false,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        Some(600.0),
    )?;
    Ok(DecodedImage::new(
        width,
        height,
        pixels,
        source,
        DecodedImage::working_description(2.5)?,
        Some(map),
    )?)
}

/// The one entry file under `root`.
fn entry_files(root: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    fn walk(directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(directory)? {
            let path = entry?.path();
            if path.is_dir() {
                walk(&path, found)?;
            } else {
                found.push(path);
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(root, &mut found)?;
    Ok(found)
}

#[test]
fn an_entry_gives_the_preview_back_exactly() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cache = PreviewCache::open(directory.path(), BUDGET)?;
    let original = image(600, 300, 1)?;
    let key = PreviewKey::of_file(b"file", 256);
    assert!(cache.get(&key)?.is_none());
    assert!(matches!(cache.put(&key, &original)?, Stored::Written(_)));
    let cached = cache.get(&key)?.ok_or("a hit")?;
    assert_eq!(cached, preview(&original, 256)?);
    assert_eq!((cached.width(), cached.height()), (256, 128));
    assert_eq!(cached.source().content_peak_nits(), Some(600.0));
    assert_eq!(cached.working().hdr_headroom, Some(2.5));
    let map = cached.gain_map().ok_or("the gain map stays")?;
    assert_eq!((map.width(), map.height()), (4, 2));
    assert_eq!(cache.put(&key, &original)?, Stored::Present);
    Ok(())
}

#[test]
fn compression_is_lossless_and_saves_space() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cache = PreviewCache::open(directory.path(), BUDGET)?;
    let original = image(512, 512, 2)?;
    let key = PreviewKey::of_file(b"file", 512);
    let Stored::Written(size) = cache.put(&key, &original)? else {
        return Err("written".into());
    };
    assert!(size < 512 * 512 * 8 / 2, "{size}");
    assert_eq!(cache.get(&key)?.ok_or("a hit")?.pixels(), original.pixels());
    Ok(())
}

#[test]
fn keys_separate_files_and_edges() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cache = PreviewCache::open(directory.path(), BUDGET)?;
    let key = PreviewKey::of_file(b"file", 256);
    cache.put(&key, &image(600, 300, 1)?)?;
    assert!(cache.get(&PreviewKey::of_file(b"other file", 256))?.is_none());
    assert!(cache.get(&PreviewKey::of_file(b"file", 128))?.is_none());
    Ok(())
}

#[test]
fn a_damaged_entry_is_a_miss_and_goes_away() -> TestResult {
    for damage in [
        // One flipped bit, in the header, the description, and the middle of the data.
        (|bytes: &mut Vec<u8>| bytes[40] ^= 1) as fn(&mut Vec<u8>),
        |bytes| bytes[60] ^= 1,
        |bytes| {
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
        },
        |bytes| bytes.truncate(bytes.len() / 2),
        |bytes| bytes.truncate(10),
        Vec::clear,
    ] {
        let directory = tempfile::tempdir()?;
        let cache = PreviewCache::open(directory.path(), BUDGET)?;
        let key = PreviewKey::of_file(b"file", 256);
        let original = image(600, 300, 1)?;
        cache.put(&key, &original)?;
        let files = entry_files(directory.path())?;
        let mut bytes = std::fs::read(&files[0])?;
        damage(&mut bytes);
        std::fs::write(&files[0], bytes)?;
        assert!(cache.get(&key)?.is_none());
        assert!(
            entry_files(directory.path())?.is_empty(),
            "the damaged file is gone"
        );
        assert_eq!(cache.used_bytes(), 0);
        assert!(
            matches!(cache.put(&key, &original)?, Stored::Written(_)),
            "it can be rebuilt"
        );
        assert!(cache.get(&key)?.is_some());
    }
    Ok(())
}

#[test]
fn another_pipeline_version_is_removed_on_open() -> TestResult {
    let directory = tempfile::tempdir()?;
    let key = PreviewKey::of_file(b"file", 256);
    PreviewCache::open(directory.path(), BUDGET)?.put(&key, &image(600, 300, 1)?)?;
    let current = format!("p{PIPELINE_VERSION}");
    let stale = directory.path().join(format!("p{}", PIPELINE_VERSION + 1));
    std::fs::rename(directory.path().join(&current), &stale)?;
    assert_eq!(entry_files(directory.path())?.len(), 1);
    let cache = PreviewCache::open(directory.path(), BUDGET)?;
    assert!(
        entry_files(directory.path())?.is_empty(),
        "stale entries are gone"
    );
    assert!(!stale.exists(), "and their directories");
    assert!(cache.get(&key)?.is_none());
    Ok(())
}

#[test]
fn the_budget_evicts_the_least_recently_used() -> TestResult {
    let directory = tempfile::tempdir()?;
    let probe = PreviewCache::open(directory.path(), BUDGET)?;
    let one = PreviewKey::of_file(b"one", 256);
    let Stored::Written(size) = probe.put(&one, &image(600, 300, 1)?)? else {
        return Err("written".into());
    };
    drop(probe);
    // Room for two and a half entries.
    let cache = PreviewCache::open(directory.path(), size * 5 / 2)?;
    let two = PreviewKey::of_file(b"two", 256);
    let three = PreviewKey::of_file(b"three", 256);
    std::thread::sleep(Duration::from_millis(20));
    cache.put(&two, &image(600, 300, 2)?)?;
    std::thread::sleep(Duration::from_millis(20));
    // A hit makes the oldest the most recent, so `two` is the one to go.
    assert!(cache.get(&one)?.is_some());
    std::thread::sleep(Duration::from_millis(20));
    cache.put(&three, &image(600, 300, 3)?)?;
    assert!(
        cache.used_bytes() <= size * 5 / 2 + size / 8,
        "{}",
        cache.used_bytes()
    );
    assert!(cache.get(&two)?.is_none(), "the least recently used went");
    assert!(cache.get(&one)?.is_some());
    assert!(cache.get(&three)?.is_some());
    Ok(())
}

#[test]
fn opening_enforces_a_smaller_budget() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cache = PreviewCache::open(directory.path(), BUDGET)?;
    cache.put(&PreviewKey::of_file(b"one", 256), &image(600, 300, 1)?)?;
    std::thread::sleep(Duration::from_millis(20));
    cache.put(&PreviewKey::of_file(b"two", 256), &image(600, 300, 2)?)?;
    let total = cache.used_bytes();
    drop(cache);
    let cache = PreviewCache::open(directory.path(), total - 1)?;
    assert!(cache.used_bytes() < total);
    assert_eq!(entry_files(directory.path())?.len(), 1);
    assert!(
        cache.get(&PreviewKey::of_file(b"two", 256))?.is_some(),
        "the newest stays"
    );
    Ok(())
}

#[test]
fn an_entry_larger_than_the_budget_is_not_written() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cache = PreviewCache::open(directory.path(), 16)?;
    let key = PreviewKey::of_file(b"file", 256);
    assert!(matches!(
        cache.put(&key, &image(600, 300, 1)?)?,
        Stored::TooLarge(_)
    ));
    assert_eq!(entry_files(directory.path())?, [] as [std::path::PathBuf; 0]);
    Ok(())
}

#[test]
fn entries_reopen_with_their_size_counted() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cache = PreviewCache::open(directory.path(), BUDGET)?;
    cache.put(&PreviewKey::of_file(b"one", 256), &image(600, 300, 1)?)?;
    let used = cache.used_bytes();
    drop(cache);
    assert_eq!(PreviewCache::open(directory.path(), BUDGET)?.used_bytes(), used);
    Ok(())
}

#[test]
fn a_key_read_from_a_file_is_the_key_of_its_bytes() -> TestResult {
    // Longer than one read buffer, so the digest is built from several reads.
    let bytes: Vec<u8> = (0..300_000_u32).map(|index| index.to_le_bytes()[0]).collect();
    let from_reader = PreviewKey::of_reader(&mut bytes.as_slice(), 512)?;
    assert_eq!(from_reader, PreviewKey::of_file(&bytes, 512));
    assert_ne!(from_reader, PreviewKey::of_file(&bytes, 256));
    Ok(())
}

#[test]
fn contains_answers_without_building_or_reading_the_entry() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cache = PreviewCache::open(directory.path(), BUDGET)?;
    let key = PreviewKey::of_file(b"file", 256);
    assert!(!cache.contains(&key));
    cache.put(&key, &image(300, 200, 3)?)?;
    assert!(cache.contains(&key));
    assert!(!cache.contains(&PreviewKey::of_file(b"file", 128)));
    assert!(!cache.contains(&PreviewKey::of_file(b"other", 256)));
    Ok(())
}
