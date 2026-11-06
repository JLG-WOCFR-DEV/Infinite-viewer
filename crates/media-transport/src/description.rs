//! What a region holds besides its samples, as JSON inside the checksummed area. Every value goes back through the
//! `decoded-image` constructors, which check it: the worker is not trusted to produce a valid contract. Floats travel
//! as their bit patterns, because JSON text does not bring every one back exactly.

use std::sync::Arc;

use atlas_color_core::primaries::Primaries;
use decoded_image::{
    ColorSignal, DecodedImage, GainMap, GainMapChannel, GainMapMetadata, SampleBuffer, SampleMemory,
    SourceEncoding,
};
use serde::{Deserialize, Serialize};

use crate::TransportError;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Description {
    width: u32,
    height: u32,
    codec: String,
    bits_per_sample: u8,
    float_samples: bool,
    signal: ColorSignal,
    content_peak_nits: Option<u32>,
    headroom: u32,
    gain_map: Option<GainMapDescription>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GainMapDescription {
    width: u32,
    height: u32,
    channels: u8,
    base_headroom: u64,
    alternate_headroom: u64,
    use_base_color_space: bool,
    parameters: Vec<[u64; 5]>,
    primaries: Primaries,
}

impl Description {
    pub fn of(image: &DecodedImage) -> Self {
        let source = image.source();
        Self {
            width: image.width(),
            height: image.height(),
            codec: source.codec().to_owned(),
            bits_per_sample: source.bits_per_sample(),
            float_samples: source.float_samples(),
            signal: *source.signal(),
            content_peak_nits: source.content_peak_nits().map(f32::to_bits),
            headroom: image.working().hdr_headroom.unwrap_or(1.0).to_bits(),
            gain_map: image.gain_map().map(GainMapDescription::of),
        }
    }

    /// The f16 samples the pixels take.
    pub fn pixel_samples(&self) -> Option<usize> {
        usize::try_from(u64::from(self.width) * u64::from(self.height) * 4).ok()
    }

    /// The f16 samples the gain map takes.
    pub fn gain_map_samples(&self) -> Option<usize> {
        self.gain_map.as_ref().map_or(Some(0), |map| {
            let pixels = u64::from(map.width) * u64::from(map.height);
            usize::try_from(pixels.checked_mul(u64::from(map.channels))?).ok()
        })
    }

    /// The image, reading its samples from `memory`: pixels first, then the gain map.
    pub fn into_image(self, memory: &Arc<dyn SampleMemory>) -> Result<DecodedImage, TransportError> {
        let pixel_samples = self
            .pixel_samples()
            .ok_or(TransportError::InvalidHeader("pixel count"))?;
        let map_samples = self
            .gain_map_samples()
            .ok_or(TransportError::InvalidHeader("gain map size"))?;
        let shared = |range| {
            SampleBuffer::shared(Arc::clone(memory), range)
                .ok_or(TransportError::InvalidHeader("sample range"))
        };
        let pixels = shared(0..pixel_samples)?;
        let gain_map = self
            .gain_map
            .map(|map| map.into_gain_map(shared(pixel_samples..pixel_samples + map_samples)?))
            .transpose()?;
        let source = SourceEncoding::new(
            self.codec,
            self.bits_per_sample,
            self.float_samples,
            self.signal,
            self.content_peak_nits.map(f32::from_bits),
        )?;
        let working = DecodedImage::working_description(f32::from_bits(self.headroom))?;
        Ok(DecodedImage::new(
            self.width,
            self.height,
            pixels,
            source,
            working,
            gain_map,
        )?)
    }
}

impl GainMapDescription {
    fn of(map: &GainMap) -> Self {
        let metadata = map.metadata();
        Self {
            width: map.width(),
            height: map.height(),
            channels: map.channels(),
            base_headroom: metadata.base_hdr_headroom().to_bits(),
            alternate_headroom: metadata.alternate_hdr_headroom().to_bits(),
            use_base_color_space: metadata.use_base_color_space(),
            parameters: metadata
                .channels()
                .iter()
                .map(|c| {
                    [
                        c.gain_min(),
                        c.gain_max(),
                        c.gamma(),
                        c.base_offset(),
                        c.alternate_offset(),
                    ]
                    .map(f64::to_bits)
                })
                .collect(),
            primaries: map.application_primaries(),
        }
    }

    fn into_gain_map(self, samples: SampleBuffer) -> Result<GainMap, TransportError> {
        let channels = self
            .parameters
            .iter()
            .map(|parameters| {
                let [min, max, gamma, base, alternate] = parameters.map(f64::from_bits);
                GainMapChannel::new(min, max, gamma, base, alternate)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let metadata = GainMapMetadata::new(
            f64::from_bits(self.base_headroom),
            f64::from_bits(self.alternate_headroom),
            self.use_base_color_space,
            channels,
        )?;
        Ok(GainMap::new(
            self.width,
            self.height,
            self.channels,
            samples,
            metadata,
            self.primaries,
        )?)
    }
}
