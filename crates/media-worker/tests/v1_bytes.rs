//! The bytes the frozen V1 shows, fixture by fixture (lot C3 of the v2 improvement plan).
//!
//! The V1 shares its codecs with the v2: a change made for the v2 must not move one byte of what the V1 decodes.
//! Exit criterion 2 of phase 2 proved it once, by hand. This test hashes, for every fixture of the repository,
//! the previews the viewer shows (`decode_preview` at its edge and at a thumbnail's) and the full image
//! (`decode_image_with_cancel`), and compares them with the hashes recorded in `tests/v1-bytes/`.
//!
//! The recorded file holds names and hashes only: no pixel, no path. A file the V1 refuses is recorded as
//! `refused`, so that a refusal that becomes a decode, or the reverse, shows too.
//!
//! The bytes depend on the platform: `ImageIO` decodes HEIC and AVIF on macOS, and the resampler's vector code
//! differs between processors. There is one recorded file per platform, and the test is ignored where none was
//! recorded, which the test runner reports as skipped.
//!
//! When a difference is intended, or comes from a system update that changed `ImageIO`, record again and explain
//! the difference in the commit:
//!
//! ```text
//! INFINITE_VIEWER_V1_BYTES_UPDATE=1 cargo test -p infinite-viewer-media-worker --test v1_bytes
//! ```

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use atlas_media_protocol::{MAX_PREVIEW_EDGE, MediaSource};
use atlas_media_worker::{CodecError, DecodedPreview, decode_image_with_cancel, decode_preview};
use base64::Engine as _;

/// A thumbnail's edge, beside the viewer's own [`MAX_PREVIEW_EDGE`].
const THUMBNAIL_EDGE: u16 = 512;
/// What is recorded for a file the V1 does not decode.
const REFUSED: &str = "refused";
/// Set to record the hashes of this platform instead of comparing them.
const UPDATE: &str = "INFINITE_VIEWER_V1_BYTES_UPDATE";
/// Where a run writes its hashes, when set, instead of comparing them: for a run at another commit.
const OUTPUT: &str = "INFINITE_VIEWER_V1_BYTES_OUTPUT";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The recorded hashes of the platform the test runs on.
fn recorded_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/v1-bytes")
        .join(format!("{}-{}.txt", std::env::consts::OS, std::env::consts::ARCH))
}

/// Every fixture of the repository, by name, decoded from its base64 text.
fn fixtures() -> Result<BTreeMap<String, Vec<u8>>, Box<dyn Error>> {
    let mut fixtures = BTreeMap::new();
    for entry in std::fs::read_dir(repository().join("tests/fixtures"))? {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".b64"))
        else {
            continue;
        };
        let encoded: String = std::fs::read_to_string(&path)?.split_whitespace().collect();
        fixtures.insert(
            name.to_owned(),
            base64::engine::general_purpose::STANDARD.decode(encoded)?,
        );
    }
    Ok(fixtures)
}

/// The hash of what the V1 hands to the viewer: the size, the stride and every byte.
fn hash(decoded: Result<DecodedPreview, CodecError>) -> String {
    let Ok(decoded) = decoded else {
        return REFUSED.to_owned();
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(&decoded.descriptor.width.to_le_bytes());
    hasher.update(&decoded.descriptor.height.to_le_bytes());
    hasher.update(&decoded.descriptor.stride_bytes.to_le_bytes());
    hasher.update(&decoded.rgba);
    hasher.finalize().to_hex().to_string()
}

/// One line per fixture and path through the V1: `<fixture> <path> <hash or refused>`.
fn current() -> Result<String, Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let mut lines = String::new();
    for (name, bytes) in fixtures()? {
        let path = directory.path().join(&name);
        std::fs::write(&path, bytes)?;
        let source = MediaSource::from_absolute_path(&path, None, None, None)?;
        let paths = [
            (
                format!("preview-{MAX_PREVIEW_EDGE}"),
                decode_preview(&source, MAX_PREVIEW_EDGE),
            ),
            (
                format!("preview-{THUMBNAIL_EDGE}"),
                decode_preview(&source, THUMBNAIL_EDGE),
            ),
            (
                "full".to_owned(),
                decode_image_with_cancel(&source, &AtomicBool::new(false)),
            ),
        ];
        for (kind, decoded) in paths {
            writeln!(lines, "{name} {kind} {}", hash(decoded))?;
        }
    }
    Ok(lines)
}

/// The lines of `text` by what they hash: `<fixture> <path>`.
fn by_key(text: &str) -> BTreeMap<&str, &str> {
    text.lines().filter_map(|line| line.rsplit_once(' ')).collect()
}

/// What differs between the recorded hashes and the current ones, one line per fixture and path. Hashes are not
/// quoted: the names say where to look.
fn differences(recorded: &str, current: &str) -> Vec<String> {
    let (recorded, current) = (by_key(recorded), by_key(current));
    let mut differences = Vec::new();
    for (key, hash) in &current {
        match recorded.get(key) {
            None => differences.push(format!("{key}: no recorded hash")),
            Some(&was) if was == *hash => {}
            Some(&was) if was == REFUSED => differences.push(format!("{key}: was refused, now decodes")),
            Some(_) if *hash == REFUSED => differences.push(format!("{key}: decoded, now refused")),
            Some(_) => differences.push(format!("{key}: the bytes changed")),
        }
    }
    for key in recorded.keys() {
        if !current.contains_key(key) {
            differences.push(format!("{key}: recorded, but the fixture is gone"));
        }
    }
    differences
}

#[test]
#[cfg_attr(
    not(all(target_os = "macos", target_arch = "aarch64")),
    ignore = "no V1 bytes were recorded for this platform: record them with INFINITE_VIEWER_V1_BYTES_UPDATE=1"
)]
fn the_v1_decodes_every_fixture_to_the_recorded_bytes() -> Result<(), Box<dyn Error>> {
    let current = current()?;
    if let Some(output) = std::env::var_os(OUTPUT) {
        std::fs::write(output, &current)?;
        return Ok(());
    }
    let path = recorded_path();
    if std::env::var_os(UPDATE).is_some() {
        std::fs::create_dir_all(path.parent().ok_or("the recorded file has a folder")?)?;
        std::fs::write(&path, &current)?;
        return Ok(());
    }
    let recorded = std::fs::read_to_string(&path)?;
    let differences = differences(&recorded, &current);
    assert!(
        differences.is_empty(),
        "the V1 no longer decodes {} of {} fixture paths to the recorded bytes:\n  {}\nThe V1 is frozen: a codec \
         change must not move its bytes. If the difference is intended, or comes from a system update, record \
         again with {UPDATE}=1 and explain it in the commit.",
        differences.len(),
        current.lines().count(),
        differences.join("\n  ")
    );
    Ok(())
}

/// The comparison names each kind of difference, and nothing else.
#[test]
fn a_difference_is_named_by_its_fixture_and_its_path() {
    let recorded =
        "a.jpg full 11\na.jpg preview-512 22\nb.psd full refused\nc.tif full 33\ngone.jp2 full 44\n";
    let current =
        "a.jpg full 11\na.jpg preview-512 99\nb.psd full 55\nc.tif full refused\nnew.heic full 66\n";
    assert_eq!(
        differences(recorded, current),
        [
            "a.jpg preview-512: the bytes changed",
            "b.psd full: was refused, now decodes",
            "c.tif full: decoded, now refused",
            "new.heic full: no recorded hash",
            "gone.jp2 full: recorded, but the fixture is gone",
        ]
    );
    assert_eq!(differences(recorded, recorded), [] as [std::string::String; 0]);
}
