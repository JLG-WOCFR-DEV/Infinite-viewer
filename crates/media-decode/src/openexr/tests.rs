use std::error::Error;

use super::{Header, Selection};

type TestResult = Result<(), Box<dyn Error>>;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn sources(list: &[&str]) -> Result<Vec<Option<String>>, Box<dyn Error>> {
    Ok(Selection::from_names(&names(list))?.sources)
}

#[test]
fn channels_are_chosen_by_name() -> TestResult {
    let some = |name: &str| Some(name.to_owned());
    assert!(Selection::from_names(&names(&["A", "B", "G", "R"]))?.is_full_rgb());
    // A missing colour channel reads as 0, as in OpenEXR's RGBA interface.
    assert_eq!(sources(&["G", "R"])?, [some("R"), some("G"), None]);
    // A lone colour channel, luminance, or any single channel is grey.
    assert_eq!(sources(&["G"])?, [some("G")]);
    assert_eq!(sources(&["A", "Y"])?, [some("Y"), some("A")]);
    assert_eq!(sources(&["Z"])?, [some("Z")]);
    assert!(Selection::from_names(&names(&["Z", "depth"])).is_err());
    assert!(Selection::from_names(&names(&["A"])).is_err());
    Ok(())
}

/// An attribute: name and type, null-terminated, then a little-endian size and the value.
fn attribute(name: &str, kind: &str, value: &[u8]) -> Vec<u8> {
    let mut out = [name.as_bytes(), b"\0", kind.as_bytes(), b"\0"].concat();
    out.extend_from_slice(&i32::try_from(value.len()).unwrap_or(i32::MAX).to_le_bytes());
    out.extend_from_slice(value);
    out
}

fn channel(name: &str, pixel_type: i32, sampling: i32) -> Vec<u8> {
    let mut out = [name.as_bytes(), b"\0"].concat();
    out.extend_from_slice(&pixel_type.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&sampling.to_le_bytes());
    out.extend_from_slice(&sampling.to_le_bytes());
    out
}

#[test]
fn the_header_is_read_even_when_chroma_is_subsampled() -> TestResult {
    let mut list = [channel("BY", 1, 2), channel("RY", 1, 2), channel("Y", 1, 1)].concat();
    list.push(0);
    let chromaticities: Vec<u8> = [1.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.333, 0.333]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut bytes = [0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0].to_vec();
    bytes.extend(attribute("channels", "chlist", &list));
    bytes.extend(attribute("owner", "string", b"test"));
    bytes.extend(attribute("chromaticities", "chromaticities", &chromaticities));
    bytes.push(0);
    let header = Header::read(&bytes).ok_or("header not read")?;
    assert_eq!(header.channels, ["BY", "RY", "Y"]);
    assert!(header.all_half && header.has_chroma());
    assert_eq!(
        header.chromaticities,
        Some([[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [0.333, 0.333]])
    );
    // A truncated header or another magic number is not read.
    assert_eq!(Header::read(&bytes[..bytes.len() - 20]), None);
    assert_eq!(Header::read(b"\x89PNG\r\n\x1a\n"), None);
    Ok(())
}
