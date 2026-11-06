#[cfg(target_os = "macos")]
use super::tone_map_metadata;
use super::{
    apple_encoded, apple_maker_headroom, apple_metadata, hdrgm_metadata, is_apple_gain_map, iso_metadata,
    xmp_values,
};

/// ISO 21496-1 fields as big-endian bytes: flags, headrooms, then one channel.
fn iso_payload(flags: u8) -> Vec<u8> {
    let mut out = vec![0, 0, 0, 0, flags];
    let mut rational = |numerator: i32, denominator: u32| {
        out.extend_from_slice(&numerator.to_be_bytes());
        out.extend_from_slice(&denominator.to_be_bytes());
    };
    rational(0, 1);
    rational(3, 2);
    rational(-1, 4);
    rational(3, 2);
    rational(1, 1);
    rational(1, 64);
    rational(1, 32);
    out
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn iso_metadata_reads_rationals() -> TestResult {
    let metadata = iso_metadata(&iso_payload(0x40)).ok_or("valid metadata")?;
    assert!((metadata.alternate_hdr_headroom() - 1.5).abs() < 1e-9);
    assert!(metadata.use_base_color_space());
    let channel = metadata.channels()[0];
    assert!((channel.gain_min() + 0.25).abs() < 1e-9);
    assert!((channel.gain_max() - 1.5).abs() < 1e-9);
    assert!((channel.alternate_offset() - 1.0 / 32.0).abs() < 1e-9);
    assert!(
        !iso_metadata(&iso_payload(0))
            .ok_or("valid metadata")?
            .use_base_color_space()
    );
    Ok(())
}

#[test]
fn iso_metadata_reads_a_common_denominator() -> TestResult {
    let mut out = vec![0, 0, 0, 0, 0x08];
    for value in [64_i32, 0, 96, -16, 96, 64, 1, 2] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    let metadata = iso_metadata(&out).ok_or("valid metadata")?;
    assert!((metadata.alternate_hdr_headroom() - 1.5).abs() < 1e-9);
    assert!((metadata.channels()[0].gain_min() + 0.25).abs() < 1e-9);
    assert!((metadata.channels()[0].alternate_offset() - 1.0 / 32.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn iso_metadata_refuses_what_it_cannot_read() {
    // A later minimum version, a backward map, a zero denominator, truncation, three channels without their data.
    let mut later = iso_payload(0);
    later[1] = 1;
    assert!(iso_metadata(&later).is_none());
    assert!(iso_metadata(&iso_payload(0x04)).is_none());
    let mut zero = iso_payload(0);
    zero[9..13].fill(0);
    assert!(iso_metadata(&zero).is_none());
    assert!(iso_metadata(&iso_payload(0)[..20]).is_none());
    assert!(iso_metadata(&iso_payload(0x80)).is_none());
}

#[test]
fn hdrgm_reads_attributes_and_applies_its_defaults() -> TestResult {
    let xmp = r#"<rdf:Description hdrgm:Version="1.0" hdrgm:GainMapMax="2.5" hdrgm:HDRCapacityMax="2.5"/>"#;
    let metadata = hdrgm_metadata(xmp).ok_or("valid metadata")?;
    assert!((metadata.alternate_hdr_headroom() - 2.5).abs() < 1e-9);
    let channel = metadata.channels()[0];
    assert!(channel.gain_min().abs() < 1e-9);
    assert!((channel.gamma() - 1.0).abs() < 1e-9);
    assert!((channel.base_offset() - 1.0 / 64.0).abs() < 1e-9);
    assert!(hdrgm_metadata(r#"hdrgm:GainMapMax="2.5""#).is_none());
    Ok(())
}

#[test]
fn hdrgm_reads_one_value_per_channel_as_elements() -> TestResult {
    let xmp = "<hdrgm:GainMapMax><rdf:Seq><rdf:li>1</rdf:li><rdf:li>2</rdf:li><rdf:li>3</rdf:li></rdf:Seq>\
               </hdrgm:GainMapMax><hdrgm:Gamma>2</hdrgm:Gamma><hdrgm:HDRCapacityMax>3</hdrgm:HDRCapacityMax>";
    let metadata = hdrgm_metadata(xmp).ok_or("valid metadata")?;
    assert_eq!(metadata.channels().len(), 3);
    assert!((metadata.channels()[2].gain_max() - 3.0).abs() < 1e-9);
    assert!((metadata.channels()[1].gamma() - 2.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn hdrgm_leaves_an_hdr_base_out() {
    let xmp = r#"hdrgm:GainMapMax="2" hdrgm:HDRCapacityMax="2" hdrgm:BaseRenditionIsHDR="True""#;
    assert!(hdrgm_metadata(xmp).is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn tone_map_reads_one_entry_per_channel() -> TestResult {
    let channel = |gain: f64| {
        format!(
            "<rdf:li rdf:parseType=\"Resource\"><HDRToneMap:GainMapMin>0</HDRToneMap:GainMapMin>\
             <HDRToneMap:GainMapMax>{gain}</HDRToneMap:GainMapMax><HDRToneMap:Gamma>1</HDRToneMap:Gamma>\
             <HDRToneMap:BaseOffset>0.5</HDRToneMap:BaseOffset>\
             <HDRToneMap:AlternateOffset>0.25</HDRToneMap:AlternateOffset></rdf:li>"
        )
    };
    let xmp = format!(
        "<HDRToneMap:BaseHeadroom>0</HDRToneMap:BaseHeadroom>\
         <HDRToneMap:AlternateHeadroom>2</HDRToneMap:AlternateHeadroom>\
         <HDRToneMap:ChannelMetadata><rdf:Seq>{}{}{}</rdf:Seq></HDRToneMap:ChannelMetadata>\
         <HDRToneMap:BaseColorIsWorkingColor>False</HDRToneMap:BaseColorIsWorkingColor>",
        channel(1.0),
        channel(2.0),
        channel(3.0)
    );
    let metadata = tone_map_metadata(&xmp).ok_or("valid metadata")?;
    assert_eq!(metadata.channels().len(), 3);
    assert!((metadata.channels()[2].gain_max() - 3.0).abs() < 1e-9);
    assert!((metadata.channels()[0].alternate_offset() - 0.25).abs() < 1e-9);
    assert!(!metadata.use_base_color_space());
    Ok(())
}

#[test]
fn closing_tags_are_not_values() {
    let xmp = "<a:b>1</a:b><a:b>2</a:b>";
    assert_eq!(xmp_values(xmp, "a:b"), ["1", "2"]);
}

#[test]
fn apple_headroom_follows_the_published_formula() {
    // Tags of `apple_gainmap_old.jpg`; `ImageIO` reports a content headroom of 8 for it.
    assert!((apple_maker_headroom(1.518_932, 0.0) - 8.0).abs() < 1e-9);
    assert!((apple_maker_headroom(0.5, 0.0) - 1.8_f64.exp2()).abs() < 1e-9);
    assert!((apple_maker_headroom(0.5, 0.5) - 1.5505_f64.exp2()).abs() < 1e-9);
    assert!((apple_maker_headroom(2.0, 0.5) - 2.1515_f64.exp2()).abs() < 1e-9);
    assert!(
        (apple_maker_headroom(0.5, 100.0) - 1.0).abs() < 1e-9,
        "never below 0 stops"
    );
    assert!(is_apple_gain_map(
        "<x>urn:com:apple:photo:2020:aux:hdrgainmap</x>"
    ));
    assert!(!is_apple_gain_map("hdrgm:Version"));
}

#[test]
fn apple_samples_reencode_to_apples_gain() -> TestResult {
    use atlas_color_core::transfer::srgb_eotf;
    let headroom = 4.5_f64;
    let metadata = apple_metadata(headroom).ok_or("a headroom above 1")?;
    let channel = metadata.channels()[0];
    for sample in [0.0, 0.1, 0.5, 0.9, 1.0] {
        let encoded = apple_encoded(sample, headroom);
        let iso = (channel.gain_max() * encoded).exp2();
        let apple = (headroom - 1.0).mul_add(srgb_eotf(sample), 1.0);
        assert!((iso - apple).abs() < 1e-9, "{sample}");
    }
    assert!(apple_metadata(1.0).is_none());
    assert!(apple_metadata(f64::NAN).is_none());
    Ok(())
}
