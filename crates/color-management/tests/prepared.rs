//! The prepared conversion stays within f32 rounding of the f64 reference, for every conversion kind, sample kind and
//! channel layout.

use std::error::Error;

use atlas_color_core::matrix::Rgb;
use atlas_color_core::primaries::Primaries;
use atlas_color_core::transfer::SignalTransfer;
use atlas_color_core::working::SignalColor;
use color_management::{ConversionError, Declaration, Row, SampleKind, WorkingConversion, resolve};
use half::f16;
use moxcms::ColorProfile;

type TestResult = Result<(), Box<dyn Error>>;

fn conversions() -> Result<Vec<(String, WorkingConversion)>, Box<dyn Error>> {
    let mut out = Vec::new();
    for primaries in [Primaries::Srgb, Primaries::DisplayP3, Primaries::Rec2020] {
        for transfer in [
            SignalTransfer::Srgb,
            SignalTransfer::Linear,
            SignalTransfer::Bt1886,
            SignalTransfer::Pq,
            SignalTransfer::Hlg,
        ] {
            out.push((
                format!("{primaries:?} {transfer:?}"),
                WorkingConversion::Signal(SignalColor::new(primaries, transfer)),
            ));
        }
    }
    let mut p3 = ColorProfile::new_display_p3();
    p3.cicp = None;
    let mut pro_photo = ColorProfile::new_pro_photo_rgb();
    pro_photo.cicp = None;
    for (name, profile) in [
        ("Display P3 ICC", p3),
        ("ProPhoto ICC", pro_photo),
        ("gray ICC", ColorProfile::new_gray_with_gamma(2.2)),
    ] {
        let bytes = profile.encode()?;
        out.push((
            name.to_owned(),
            resolve(Declaration::Icc(&bytes)).conversion().clone(),
        ));
    }
    Ok(out)
}

fn assert_close(actual: &[f32], expected: Rgb, what: &str) {
    for (a, e) in actual.iter().zip(expected) {
        let tolerance = 2e-6_f64.max(e.abs() * 2e-6);
        assert!(
            (f64::from(*a) - e).abs() <= tolerance,
            "{what}: {actual:?} vs {expected:?}"
        );
    }
}

#[test]
fn integer_codes_match_the_reference() -> TestResult {
    for (name, conversion) in conversions()? {
        let u8_codes: Vec<u8> = (0..=255).flat_map(|v: u8| [v, 255 - v, v / 2]).collect();
        let prepared = conversion.prepare(SampleKind::U8);
        let mut out = vec![0.0; u8_codes.len()];
        prepared.convert_row(Row::U8(&u8_codes), 3, &mut out)?;
        for (codes, rgb) in u8_codes
            .as_chunks::<3>()
            .0
            .iter()
            .zip(out.as_chunks::<3>().0.iter())
        {
            let signal = [codes[0], codes[1], codes[2]].map(|c| f64::from(c) / 255.0);
            assert_close(
                rgb,
                conversion.to_working(signal)?,
                &format!("{name} u8 {codes:?}"),
            );
        }
        let u16_codes: Vec<u16> = (0..=65_535_u32)
            .step_by(97)
            .flat_map(|v| {
                let v = u16::try_from(v).unwrap_or(u16::MAX);
                [v, u16::MAX - v, v / 3]
            })
            .collect();
        let prepared = conversion.prepare(SampleKind::U16);
        let mut out = vec![0.0; u16_codes.len()];
        prepared.convert_row(Row::U16(&u16_codes), 3, &mut out)?;
        for (codes, rgb) in u16_codes
            .as_chunks::<3>()
            .0
            .iter()
            .zip(out.as_chunks::<3>().0.iter())
        {
            let signal = [codes[0], codes[1], codes[2]].map(|c| f64::from(c) / 65_535.0);
            assert_close(
                rgb,
                conversion.to_working(signal)?,
                &format!("{name} u16 {codes:?}"),
            );
        }
    }
    Ok(())
}

#[test]
fn float_samples_match_the_reference_beyond_white() -> TestResult {
    let values: Vec<f32> = [-0.25_f32, 0.0, 0.003, 0.18, 0.5, 1.0, 2.5, 6.0].repeat(3);
    for (name, conversion) in conversions()? {
        let prepared = conversion.prepare(SampleKind::Float);
        let mut out = vec![0.0; values.len()];
        prepared.convert_row(Row::F32(&values), 3, &mut out)?;
        for (signal, rgb) in values
            .as_chunks::<3>()
            .0
            .iter()
            .zip(out.as_chunks::<3>().0.iter())
        {
            let reference = conversion.to_working([signal[0], signal[1], signal[2]].map(f64::from))?;
            assert_close(rgb, reference, &format!("{name} f32 {signal:?}"));
        }
        let halves: Vec<u16> = values.iter().map(|&v| f16::from_f32(v).to_bits()).collect();
        let mut from_half = vec![0.0; values.len()];
        prepared.convert_row(Row::F16(&halves), 3, &mut from_half)?;
        for (bits, rgb) in halves
            .as_chunks::<3>()
            .0
            .iter()
            .zip(from_half.as_chunks::<3>().0.iter())
        {
            let signal = [bits[0], bits[1], bits[2]].map(|b| f64::from(f16::from_bits(b).to_f32()));
            assert_close(
                rgb,
                conversion.to_working(signal)?,
                &format!("{name} f16 {signal:?}"),
            );
        }
    }
    Ok(())
}

#[test]
fn gray_and_alpha_layouts_read_the_colour_channels_only() -> TestResult {
    let conversion = WorkingConversion::Signal(SignalColor::new(Primaries::Srgb, SignalTransfer::Srgb));
    let prepared = conversion.prepare(SampleKind::U8);
    let expected = conversion.to_working([0.5; 3].map(|v: f64| (v * 255.0).round() / 255.0))?;
    for (channels, row) in [
        (1, vec![128_u8]),
        (2, vec![128, 7]),
        (3, vec![128; 3]),
        (4, vec![128, 128, 128, 7]),
    ] {
        let mut out = [0.0; 3];
        prepared.convert_row(Row::U8(&row), channels, &mut out)?;
        assert_close(&out, expected, &format!("{channels} channels"));
    }
    let mut out = [0.0; 3];
    assert_eq!(
        prepared.convert_row(Row::U16(&[1, 2, 3]), 3, &mut out),
        Err(ConversionError::SampleKind)
    );
    assert!(matches!(
        prepared.convert_row(Row::U8(&[1, 2, 3, 4]), 3, &mut out),
        Err(ConversionError::Layout(_))
    ));
    Ok(())
}
