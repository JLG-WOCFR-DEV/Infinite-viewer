//! ISO 21496-1 gain maps: metadata (binary Annex C payload and Ultra HDR `hdrgm` XMP), headroom
//! weighting, application, and a minimal JPEG (Ultra HDR / Apple) container reader + writer.

use half::f16;

use crate::color::{self, Primaries, Rgb};

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelParams {
    /// log2 of the minimum / maximum gain.
    pub gain_map_min: f64,
    pub gain_map_max: f64,
    pub gamma: f64,
    pub base_offset: f64,
    pub alternate_offset: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GainMapMetadata {
    /// log2 headroom of the base and alternate renditions.
    pub base_hdr_headroom: f64,
    pub alternate_hdr_headroom: f64,
    pub use_base_colour_space: bool,
    /// One entry (luminance map) or three (per-channel map).
    pub channels: Vec<ChannelParams>,
}

/// Decoded gain-map pixels (normalised encoded samples, 0..1) plus metadata.
#[derive(Debug, Clone)]
pub struct GainMap {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub samples: Vec<f16>,
    pub metadata: GainMapMetadata,
    /// Primaries in which gain is applied (base colour space when `use_base_colour_space`).
    pub application_primaries: Primaries,
}

impl GainMapMetadata {
    /// ISO 21496-1 §5.2.5 weight for a display whose log2 headroom is `display_headroom`.
    #[must_use]
    pub fn weight(&self, display_headroom: f64) -> f64 {
        let (hb, ha) = (self.base_hdr_headroom, self.alternate_hdr_headroom);
        if (ha - hb).abs() < f64::EPSILON {
            return 0.0;
        }
        // Also covers the backward direction (HDR base, ha < hb): w grows as the display headroom
        // falls towards the alternate's.
        ((display_headroom - hb) / (ha - hb)).clamp(0.0, 1.0)
    }

    fn channel(&self, c: usize) -> &ChannelParams {
        &self.channels[c.min(self.channels.len() - 1)]
    }

    /// Applies the map to one linear base pixel (in application primaries).
    #[must_use]
    pub fn apply_pixel(&self, base: Rgb, encoded: Rgb, weight: f64) -> Rgb {
        let mut out = [0.0; 3];
        for c in 0..3 {
            let p = self.channel(c);
            let e = encoded[if self.channels.len() == 1 { 0 } else { c }].clamp(0.0, 1.0);
            let log_gain = p.gain_map_min + (p.gain_map_max - p.gain_map_min) * e.powf(1.0 / p.gamma);
            out[c] = (base[c] + p.base_offset) * (log_gain * weight).exp2() - p.alternate_offset;
        }
        out
    }

    // ---- ISO 21496-1 binary metadata. In JPEG (APP2 after the URN) it starts directly with
    // minimum_version; the AVIF `tmap` item prepends a one-byte `version`.

    /// # Errors
    /// Returns a message when the payload is truncated or uses an unsupported version.
    pub fn parse_iso(payload: &[u8], avif_version_byte: bool) -> Result<Self, String> {
        let mut r = Reader { data: payload, pos: 0 };
        if avif_version_byte {
            let version = r.u8()?;
            if version != 0 {
                return Err(format!("unsupported tmap version {version}"));
            }
        }
        let minimum_version = r.u16()?;
        let _writer_version = r.u16()?;
        if minimum_version != 0 {
            return Err(format!("unsupported minimum_version {minimum_version}"));
        }
        let flags = r.u8()?;
        let multichannel = flags & 0x80 != 0;
        let use_base_colour_space = flags & 0x40 != 0;
        let common = flags & 0x08 != 0;
        let common_d = if common { Some(r.u32()?) } else { None };
        let unsigned = |r: &mut Reader<'_>| -> Result<f64, String> {
            let n = f64::from(r.u32()?);
            let d = match common_d { Some(d) => d, None => r.u32()? };
            if d == 0 { Err("zero denominator".into()) } else { Ok(n / f64::from(d)) }
        };
        let base_hdr_headroom = unsigned(&mut r)?;
        let alternate_hdr_headroom = unsigned(&mut r)?;
        let signed = |r: &mut Reader<'_>| -> Result<f64, String> {
            let n = f64::from(r.i32()?);
            let d = match common_d { Some(d) => d, None => r.u32()? };
            if d == 0 { Err("zero denominator".into()) } else { Ok(n / f64::from(d)) }
        };
        let mut channels = Vec::new();
        for _ in 0..if multichannel { 3 } else { 1 } {
            let gain_map_min = signed(&mut r)?;
            let gain_map_max = signed(&mut r)?;
            let gamma = unsigned(&mut r)?;
            let base_offset = signed(&mut r)?;
            let alternate_offset = signed(&mut r)?;
            channels.push(ChannelParams { gain_map_min, gain_map_max, gamma, base_offset, alternate_offset });
        }
        Ok(Self { base_hdr_headroom, alternate_hdr_headroom, use_base_colour_space, channels })
    }

    /// JPEG form (no AVIF version byte).
    #[must_use]
    pub fn encode_iso(&self) -> Vec<u8> {
        const D: u32 = 1_000_000;
        let mut out = Vec::new();
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        let mut flags = 0u8;
        if self.channels.len() == 3 {
            flags |= 0x80;
        }
        if self.use_base_colour_space {
            flags |= 0x40;
        }
        out.push(flags);
        let un = |out: &mut Vec<u8>, v: f64| {
            out.extend_from_slice(&((v * f64::from(D)).round() as u32).to_be_bytes());
            out.extend_from_slice(&D.to_be_bytes());
        };
        let sn = |out: &mut Vec<u8>, v: f64| {
            out.extend_from_slice(&((v * f64::from(D)).round() as i32).to_be_bytes());
            out.extend_from_slice(&D.to_be_bytes());
        };
        un(&mut out, self.base_hdr_headroom);
        un(&mut out, self.alternate_hdr_headroom);
        for p in &self.channels {
            sn(&mut out, p.gain_map_min);
            sn(&mut out, p.gain_map_max);
            un(&mut out, p.gamma);
            sn(&mut out, p.base_offset);
            sn(&mut out, p.alternate_offset);
        }
        out
    }

    // ---- Ultra HDR v1 `hdrgm` XMP (single-channel attribute form).

    #[must_use]
    pub fn parse_hdrgm_xmp(xmp: &str) -> Option<Self> {
        let get = |name: &str| -> Option<f64> {
            let key = format!("hdrgm:{name}=\"");
            if let Some(start) = xmp.find(&key) {
                let rest = &xmp[start + key.len()..];
                return rest[..rest.find('"')?].trim().parse().ok();
            }
            let key = format!("<hdrgm:{name}>");
            let start = xmp.find(&key)?;
            let rest = &xmp[start + key.len()..];
            rest[..rest.find('<')?].trim().parse().ok()
        };
        get("Version").or_else(|| xmp.contains("hdrgm:Version").then_some(1.0))?;
        let channel = ChannelParams {
            gain_map_min: get("GainMapMin").unwrap_or(0.0),
            gain_map_max: get("GainMapMax")?,
            gamma: get("Gamma").unwrap_or(1.0),
            base_offset: get("OffsetSDR").unwrap_or(1.0 / 64.0),
            alternate_offset: get("OffsetHDR").unwrap_or(1.0 / 64.0),
        };
        Some(Self {
            base_hdr_headroom: get("HDRCapacityMin").unwrap_or(0.0),
            alternate_hdr_headroom: get("HDRCapacityMax")?,
            use_base_colour_space: true,
            channels: vec![channel],
        })
    }

    #[must_use]
    pub fn hdrgm_xmp(&self) -> String {
        let p = self.channels[0];
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
<rdf:Description xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\" \
hdrgm:GainMapMin=\"{}\" hdrgm:GainMapMax=\"{}\" hdrgm:Gamma=\"{}\" hdrgm:OffsetSDR=\"{}\" hdrgm:OffsetHDR=\"{}\" \
hdrgm:HDRCapacityMin=\"{}\" hdrgm:HDRCapacityMax=\"{}\" hdrgm:BaseRenditionIsHDR=\"False\"/></rdf:RDF></x:xmpmeta>",
            p.gain_map_min, p.gain_map_max, p.gamma, p.base_offset, p.alternate_offset,
            self.base_hdr_headroom, self.alternate_hdr_headroom
        )
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let bytes = self.data.get(self.pos..self.pos + N).ok_or("truncated gain map metadata")?;
        self.pos += N;
        Ok(bytes.try_into().map_err(|_| "slice")?)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take()?))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.take()?))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_be_bytes(self.take()?))
    }
}

/// Applies `map` to a base image already converted to *linear application primaries* (RGBA f64
/// rows), producing linear Rec.2020 relative RGBA f16 — the working space of `DecodedImage`.
#[must_use]
pub fn apply(
    base_linear: &[[f64; 4]],
    width: u32,
    height: u32,
    map: &GainMap,
    display_headroom_log2: f64,
) -> Vec<f16> {
    let weight = map.metadata.weight(display_headroom_log2);
    let to_2020 = color::conversion(map.application_primaries, Primaries::Rec2020);
    let mut out = Vec::with_capacity(base_linear.len() * 4);
    for y in 0..height {
        for x in 0..width {
            let px = base_linear[(y * width + x) as usize];
            let encoded = sample_bilinear(map, (f64::from(x) + 0.5) / f64::from(width), (f64::from(y) + 0.5) / f64::from(height));
            let hdr = map.metadata.apply_pixel([px[0], px[1], px[2]], encoded, weight);
            let rec2020 = color::mul_vec(&to_2020, hdr);
            out.extend(rec2020.iter().chain(std::iter::once(&px[3])).map(|v| f16::from_f64(*v)));
        }
    }
    out
}

fn sample_bilinear(map: &GainMap, u: f64, v: f64) -> Rgb {
    let (w, h) = (f64::from(map.width), f64::from(map.height));
    let fx = (u * w - 0.5).clamp(0.0, w - 1.0);
    let fy = (v * h - 0.5).clamp(0.0, h - 1.0);
    let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(map.width - 1), (y0 + 1).min(map.height - 1));
    let (tx, ty) = (fx - f64::from(x0), fy - f64::from(y0));
    let ch = usize::from(map.channels);
    let at = |x: u32, y: u32, c: usize| map.samples[(y * map.width + x) as usize * ch + c.min(ch - 1)].to_f64();
    let mut out = [0.0; 3];
    for (c, o) in out.iter_mut().enumerate() {
        let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
        let bottom = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
        *o = top * (1.0 - ty) + bottom * ty;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// JPEG container: primary JPEG followed by a gain-map JPEG (Ultra HDR v1 / Apple / ISO 21496-1).

pub const ISO_URN: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

#[derive(Debug, Default)]
pub struct JpegSegments {
    pub xmp: Option<String>,
    pub iso: Option<Vec<u8>>,
    pub icc: Option<Vec<u8>>,
    /// Byte offset just after this image's EOI.
    pub end: usize,
}

/// Walks the marker segments of the JPEG starting at `start`.
#[must_use]
pub fn scan_jpeg(data: &[u8], start: usize) -> Option<JpegSegments> {
    if data.get(start..start + 2)? != [0xff, 0xd8] {
        return None;
    }
    let mut seg = JpegSegments::default();
    let mut icc_chunks: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut pos = start + 2;
    loop {
        while *data.get(pos)? != 0xff {
            pos += 1;
        }
        while *data.get(pos)? == 0xff {
            pos += 1;
        }
        let marker = *data.get(pos)?;
        pos += 1;
        if marker == 0xd9 {
            seg.end = pos;
            break;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let len = usize::from(u16::from_be_bytes([*data.get(pos)?, *data.get(pos + 1)?]));
        let payload = data.get(pos + 2..pos + len)?;
        match marker {
            0xe1 if payload.starts_with(XMP_HEADER) => {
                seg.xmp = Some(String::from_utf8_lossy(&payload[XMP_HEADER.len()..]).into_owned());
            }
            0xe2 if payload.starts_with(ISO_URN) => seg.iso = Some(payload[ISO_URN.len()..].to_vec()),
            0xe2 if payload.starts_with(b"ICC_PROFILE\0") => {
                icc_chunks.push((payload[12], payload[14..].to_vec()));
            }
            _ => {}
        }
        pos += len;
        if marker == 0xda {
            // Entropy-coded data never contains FF followed by a non-zero, non-RST byte, so the
            // next real marker is found by the loop above (progressive scans included).
            loop {
                let b = *data.get(pos)?;
                let next = *data.get(pos + 1)?;
                if b == 0xff && next != 0x00 && !(0xd0..=0xd7).contains(&next) {
                    break;
                }
                pos += 1;
            }
        }
    }
    if !icc_chunks.is_empty() {
        icc_chunks.sort_by_key(|c| c.0);
        seg.icc = Some(icc_chunks.into_iter().flat_map(|c| c.1).collect());
    }
    Some(seg)
}

/// Finds the gain-map JPEG appended after the primary image.
#[must_use]
pub fn find_gain_map_jpeg(data: &[u8]) -> Option<(usize, JpegSegments, JpegSegments)> {
    let primary = scan_jpeg(data, 0)?;
    let mut pos = primary.end;
    while pos + 1 < data.len() {
        if data[pos] == 0xff && data[pos + 1] == 0xd8
            && let Some(secondary) = scan_jpeg(data, pos)
        {
            let has_metadata = secondary.iso.as_ref().is_some_and(|p| p.len() > 8)
                || secondary.xmp.as_deref().is_some_and(|x| x.contains("hdrgm:") || x.contains("HDRGainMap"));
            if has_metadata {
                return Some((pos, primary, secondary));
            }
            pos = secondary.end;
            continue;
        }
        pos += 1;
    }
    None
}

/// Writes a minimal Ultra HDR-style JPEG: primary JPEG + appended gain-map JPEG carrying both the
/// ISO 21496-1 APP2 payload and `hdrgm` XMP. (No MPF index: only this spike's reader consumes it.)
#[must_use]
pub fn write_gain_map_jpeg(primary_jpeg: &[u8], gain_map_jpeg: &[u8], metadata: &GainMapMetadata) -> Vec<u8> {
    let mut out = Vec::new();
    // Primary: SOI + ISO version-only APP2 marker (signals "a gain map follows") + rest.
    out.extend_from_slice(&primary_jpeg[..2]);
    let mut app2 = ISO_URN.to_vec();
    app2.extend_from_slice(&[0, 0, 0, 0]);
    push_segment(&mut out, 0xe2, &app2);
    out.extend_from_slice(&primary_jpeg[2..]);
    out.extend_from_slice(&gain_map_jpeg[..2]);
    let mut iso = ISO_URN.to_vec();
    iso.extend_from_slice(&metadata.encode_iso());
    push_segment(&mut out, 0xe2, &iso);
    let mut xmp = XMP_HEADER.to_vec();
    xmp.extend_from_slice(metadata.hdrgm_xmp().as_bytes());
    push_segment(&mut out, 0xe1, &xmp);
    out.extend_from_slice(&gain_map_jpeg[2..]);
    out
}

fn push_segment(out: &mut Vec<u8>, marker: u8, payload: &[u8]) {
    out.extend_from_slice(&[0xff, marker]);
    out.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap_or(u16::MAX).to_be_bytes());
    out.extend_from_slice(payload);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata() -> GainMapMetadata {
        GainMapMetadata {
            base_hdr_headroom: 0.0,
            alternate_hdr_headroom: 2.0,
            use_base_colour_space: true,
            channels: vec![ChannelParams {
                gain_map_min: -0.5,
                gain_map_max: 2.0,
                gamma: 1.0,
                base_offset: 1.0 / 64.0,
                alternate_offset: 1.0 / 64.0,
            }],
        }
    }

    #[test]
    fn iso_payload_round_trips() {
        let m = metadata();
        let parsed = GainMapMetadata::parse_iso(&m.encode_iso(), false).unwrap();
        assert_eq!(parsed.channels.len(), 1);
        assert!((parsed.channels[0].gain_map_min + 0.5).abs() < 1e-6);
        assert!((parsed.alternate_hdr_headroom - 2.0).abs() < 1e-6);
    }

    #[test]
    fn hdrgm_xmp_round_trips() {
        let m = metadata();
        let parsed = GainMapMetadata::parse_hdrgm_xmp(&m.hdrgm_xmp()).unwrap();
        assert!((parsed.channels[0].gain_map_max - 2.0).abs() < 1e-9);
    }

    #[test]
    fn weight_follows_iso_21496_headroom_interpolation() {
        let m = metadata();
        assert_eq!(m.weight(0.0), 0.0);
        assert!((m.weight(1.0) - 0.5).abs() < 1e-12);
        assert_eq!(m.weight(3.0), 1.0);
    }

    #[test]
    fn full_weight_recovers_alternate_exactly() {
        let m = metadata();
        let (sdr, hdr) = (0.5_f64, 1.7_f64);
        let k = 1.0 / 64.0;
        let gain = ((hdr + k) / (sdr + k)).log2();
        let p = m.channels[0];
        let encoded = (gain - p.gain_map_min) / (p.gain_map_max - p.gain_map_min);
        let out = m.apply_pixel([sdr; 3], [encoded; 3], 1.0);
        assert!((out[0] - hdr).abs() < 1e-12);
        let half = m.apply_pixel([sdr; 3], [encoded; 3], 0.5);
        assert!((half[0] - ((sdr + k) * (gain * 0.5).exp2() - k)).abs() < 1e-12);
    }
}
