//! A corpus small enough to score by hand, through the manifest, the split, the calibration and the metrics.

use std::fmt::Write as _;

use similarity_lab::corpus::{self, Photo, Role};
use similarity_lab::evaluate::{Data, Variant, quality};
use similarity_lab::features::Features;

/// Two cameras, two places and two scenes, so each half gets one of each. In both:
/// - `light`: two photos, close for every method;
/// - `angle`: two photos, close for Vision and as far as possible for the hash and the histogram;
/// - a run of three photos one second apart, a and b of one subject, c of another: identical for the hash and the
///   histogram, and only Vision tells c apart;
/// - twelve isolated photos, half as far as possible from everything for the classical methods.
fn mini() -> (String, String) {
    let mut manifest = String::from("header\n");
    let mut row = |id: &str, role: &str, group: &str, unit: &str, time: &str| {
        let _ = writeln!(
            manifest,
            "{id}\t{id}.png\ttest\t{role}\t{group}\t{unit}\t{time}\tnone\t0\tnone"
        );
    };
    let mut groups = String::from("id\tgroup\n");
    for half in 0..2 {
        for role in ["light", "angle"] {
            for index in 0..2 {
                let name = format!("{role}{half}");
                row(&format!("{name}-{index}"), role, &name, &name, "");
            }
        }
        for (index, letter) in ["a", "b", "c"].into_iter().enumerate() {
            row(
                &format!("series{half}-{letter}"),
                "series",
                "",
                &format!("camera{half}"),
                &format!("{index}000"),
            );
        }
        let _ = writeln!(groups, "series{half}-a\tpair{half}\nseries{half}-b\tpair{half}");
        for index in 1..=12 {
            let time = format!("{index}000000");
            row(
                &format!("isolated{half}-{index}"),
                "isolated",
                "",
                &format!("camera{half}"),
                &time,
            );
        }
    }
    (manifest, groups)
}

fn describe(photo: &Photo) -> Features {
    let histogram = |bin: usize| (0..4).map(|index| f32::from(u8::from(index == bin))).collect();
    let second = photo.id.ends_with("-1");
    let (hash, bin, place) = match photo.role {
        Role::Light => (0xFF, 0, 10.0),
        Role::Angle if second => (u64::MAX, 1, 20.0),
        Role::Angle => (0, 2, 20.0),
        Role::Series => (0xFFFF_0000, 3, if photo.id.ends_with('c') { 40.0 } else { 30.0 }),
        Role::Isolated => (0xFFFF_FFFF_0000_0000, 3, 100.0),
    };
    // Isolated photos are far from each other for Vision, and two units apart in the hash.
    let number: u16 = photo
        .id
        .rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let (hash, place) = if photo.role == Role::Isolated {
        (hash | (1 << number), 50.0f32.mul_add(f32::from(number), place))
    } else {
        (hash, place)
    };
    Features {
        hash,
        histogram: histogram(bin),
        print: Some(vec![place]),
    }
}

#[test]
fn the_figures_are_those_worked_by_hand() -> Result<(), Box<dyn std::error::Error>> {
    let (manifest, groups) = mini();
    let photos = corpus::read(&manifest, &groups)?;
    let features: Vec<Features> = photos.iter().map(describe).collect();
    let test = corpus::test_half(&photos);
    assert_eq!(
        test.iter().filter(|test| **test).count(),
        19,
        "both halves hold 4 scene photos and 15 phone photos"
    );
    let variants: Vec<Variant> = photos
        .iter()
        .enumerate()
        .filter(|(_, photo)| photo.role == Role::Isolated)
        .map(|(source, _)| Variant {
            source,
            kind: "crop",
            features: features[source].clone(),
        })
        .collect();
    let data = Data {
        photos: &photos,
        features: &features,
        variants: &variants,
        test: &test,
    };
    let report = quality(data);
    assert_eq!(report, quality(data), "the same input gives the same report");

    // Classical: light is found first; the other angle is the farthest of 18 photos, so never in the first 10.
    let variants = &report["nearVariants"];
    let (classical, vision) = (&variants["methods"][0], &variants["methods"][1]);
    assert_eq!(classical["light"]["recallAt10"], 1.0);
    assert_eq!(classical["angle"]["recallAt10"], 0.0);
    assert_eq!(classical["recallAt10"], 0.5);
    assert_eq!(vision["recallAt10"], 1.0);
    assert_eq!(vision["generatedRecallAt1"]["crop"]["recall"], 1.0);
    assert_eq!(variants["visionAgainstClassical"]["gain"], 0.5);
    assert_eq!(variants["visionInt8"]["loss"], 0.0);
    assert_eq!(variants["visionInt8"]["vectorBytes"], 5);

    // Classical rules join a, b and c: precision (2/3 + 2/3 + 1/3) / 3 = 5/9, recall 1, F1 = 5/7. Vision is right.
    let methods = report["series"]["methods"]
        .as_array()
        .ok_or("no series methods")?;
    let f1 = |name: &str| {
        methods
            .iter()
            .find(|row| row["method"] == name)
            .map(|row| row["f1"].clone())
    };
    for name in ["time", "time+phash", "phash+histogram", "time+phash+histogram"] {
        assert_eq!(f1(name), Some(0.7143.into()), "{name}");
    }
    assert_eq!(f1("vision"), Some(1.0.into()));
    assert_eq!(f1("time+vision"), Some(1.0.into()));
    for reference in ["visionAgainstTimeHash", "visionAgainstStrongestClassical"] {
        assert_eq!(report["series"][reference]["gain"], 0.2857, "{reference}");
        assert_eq!(report["series"][reference]["passes"], true, "{reference}");
    }
    Ok(())
}

#[test]
fn an_annotation_of_an_unknown_photo_is_refused() {
    let (manifest, _) = mini();
    assert!(corpus::read(&manifest, "id\tgroup\nnobody\tx\n").is_err());
    assert!(corpus::read("header\nonly\tthree\tcolumns\n", "id\tgroup\n").is_err());
}

#[test]
fn no_unit_is_in_both_halves() -> Result<(), Box<dyn std::error::Error>> {
    let (manifest, groups) = mini();
    let photos = corpus::read(&manifest, &groups)?;
    let test = corpus::test_half(&photos);
    for (a, in_test) in photos.iter().zip(&test) {
        for (b, other) in photos.iter().zip(&test) {
            assert!(a.unit != b.unit || in_test == other, "{} and {}", a.id, b.id);
        }
    }
    Ok(())
}
