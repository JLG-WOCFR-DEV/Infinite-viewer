use super::{Colour, Extent, Items, boxes};

fn bmff(kind: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(body.len() + 8)
        .unwrap_or(u32::MAX)
        .to_be_bytes()
        .to_vec();
    out.extend(kind);
    out.extend(body);
    out
}

/// A `meta` box with a `tmap` item 1 deriving from items 2 and 3, in the shape libavif and `ImageIO` write.
fn file(iloc: &[u8]) -> Vec<u8> {
    let infe = |id: u8, kind: &[u8; 4]| {
        let mut body = vec![2, 0, 0, 0, 0, id, 0, 0];
        body.extend(kind);
        body.push(0);
        bmff(b"infe", &body)
    };
    let mut iinf = vec![0, 0, 0, 0, 0, 3];
    iinf.extend(infe(1, b"tmap"));
    iinf.extend(infe(2, b"av01"));
    iinf.extend(infe(3, b"av01"));
    let mut iref = vec![0, 0, 0, 0];
    iref.extend(bmff(b"dimg", &[0, 1, 0, 2, 0, 2, 0, 3]));
    let colr: Vec<u8> = [b"nclx".as_slice(), &[0, 9, 0, 16, 0, 0, 0x80]].concat();
    let ipco = [bmff(b"colr", &colr), bmff(b"av1C", &[0x81, 0, 0x1c, 0])].concat();
    let ipma = [0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 1, 1, 0, 3, 1, 0x82];
    let iprp = [bmff(b"ipco", &ipco), bmff(b"ipma", &ipma)].concat();
    let meta = [
        vec![0, 0, 0, 0],
        bmff(b"iinf", &iinf),
        bmff(b"iref", &iref),
        bmff(b"iloc", iloc),
        bmff(b"iprp", &iprp),
        bmff(b"idat", b"held in idat"),
    ]
    .concat();
    [
        bmff(b"ftyp", b"avif"),
        bmff(b"meta", &meta),
        bmff(b"mdat", b"map bytes"),
    ]
    .concat()
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn items_are_located_through_iloc_version_0() -> TestResult {
    let iloc = |offset: u32| {
        let head = [0_u8, 0, 0, 0, 0x44, 0, 0, 1, 0, 3, 0, 0, 0, 1];
        [&head[..], &offset.to_be_bytes(), &9_u32.to_be_bytes()].concat()
    };
    // The box sizes do not depend on the offset, so a first pass finds it.
    let found = file(&iloc(0)).windows(9).position(|w| w == b"map bytes");
    let offset = found.ok_or("the mdat")?;
    let bytes = file(&iloc(u32::try_from(offset)?));
    let items = Items::read(&bytes).ok_or("readable boxes")?;
    assert_eq!(items.first_of_type(*b"tmap"), Some(1));
    assert_eq!(items.derivations, [(1, vec![2, 3])]);
    assert_eq!(
        items.locations[0].1[0],
        Extent {
            in_idat: false,
            offset,
            length: 9
        }
    );
    assert_eq!(items.payload(&bytes, 3).as_deref(), Some(&b"map bytes"[..]));
    Ok(())
}

#[test]
fn items_can_sit_in_idat_with_iloc_version_1() -> TestResult {
    // Version 1: construction method 1, then a data reference, no base offset, one extent.
    let iloc = [
        vec![1, 0, 0, 0, 0x44, 0, 0, 1, 0, 3, 0, 1, 0, 0, 0, 1],
        5_u32.to_be_bytes().to_vec(),
        7_u32.to_be_bytes().to_vec(),
    ]
    .concat();
    let bytes = file(&iloc);
    let items = Items::read(&bytes).ok_or("readable boxes")?;
    assert_eq!(items.payload(&bytes, 3).as_deref(), Some(&b"in idat"[..]));
    assert_eq!(items.payload(&bytes, 2), None);
    Ok(())
}

#[test]
fn properties_follow_ipma() -> TestResult {
    let bytes = file(&[0, 0, 0, 0, 0x44, 0, 0, 0]);
    let items = Items::read(&bytes).ok_or("readable boxes")?;
    assert!(matches!(
        items.property(1, *b"colr").and_then(Colour::read),
        Some(Colour::Nclx {
            primaries: 9,
            transfer: 16,
            matrix: 0,
            full_range: true
        })
    ));
    assert_eq!(items.property(3, *b"av1C"), Some(&[0x81, 0, 0x1c, 0][..]));
    assert_eq!(items.property(3, *b"colr"), None);
    assert_eq!(items.property(2, *b"av1C"), None);
    Ok(())
}

#[test]
fn malformed_boxes_end_the_walk() {
    assert_eq!(boxes(&[0, 0, 0, 9, b'a', b'b', b'c', b'd']).count(), 0);
    assert_eq!(
        boxes(&[0, 0, 0, 0, b'a', b'b', b'c', b'd', 1])
            .next()
            .map(|b| b.1.len()),
        Some(1)
    );
    assert!(Items::read(&bmff(b"ftyp", b"avif")).is_none());
}
