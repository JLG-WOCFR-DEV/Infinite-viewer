use serde::Serialize;

use crate::wgpu;

/// HDR colour spaces tried on `Rgba16Float`, best first. The first one the surface advertises wins.
pub const PREFERRED_HDR_COLOR_SPACES: [wgpu::SurfaceColorSpace; 4] = [
    wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
    wgpu::SurfaceColorSpace::ExtendedDisplayP3,
    wgpu::SurfaceColorSpace::ExtendedSrgb,
    wgpu::SurfaceColorSpace::Bt2100Pq,
];

/// Format, colour space and alpha mode chosen for the viewport surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceChoice {
    pub format: wgpu::TextureFormat,
    pub color_space: wgpu::SurfaceColorSpace,
    pub alpha_mode: wgpu::CompositeAlphaMode,
    /// Whether presented textures can be copied back (readback evidence).
    pub copy_src: bool,
}

impl SurfaceChoice {
    #[must_use]
    pub const fn is_hdr(self) -> bool {
        self.color_space.is_hdr()
    }

    /// Usages to configure: always a render target, and a copy source when the surface allows it.
    #[must_use]
    pub fn usages(self) -> wgpu::TextureUsages {
        if self.copy_src {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        }
    }
}

/// Chooses the surface configuration, in this order (ADR 0035):
///
/// 1. `Rgba16Float` with the first of [`PREFERRED_HDR_COLOR_SPACES`] the surface advertises;
/// 2. `Rgb10a2Unorm` with BT.2100 PQ;
/// 3. the first non-sRGB-encoded format in sRGB (SDR), or `Bgra8Unorm` when nothing is advertised.
///
/// The SDR fallback avoids `*Srgb` formats because the output pass encodes the transfer itself.
#[must_use]
pub fn negotiate(capabilities: &wgpu::SurfaceCapabilities) -> SurfaceChoice {
    let f16_spaces = capabilities.color_spaces(wgpu::TextureFormat::Rgba16Float);
    let hdr = PREFERRED_HDR_COLOR_SPACES
        .iter()
        .copied()
        .find(|space| {
            space
                .to_color_spaces()
                .is_some_and(|flag| f16_spaces.contains(flag))
        })
        .map(|space| (wgpu::TextureFormat::Rgba16Float, space));
    let pq = capabilities
        .color_spaces(wgpu::TextureFormat::Rgb10a2Unorm)
        .contains(wgpu::SurfaceColorSpaces::BT2100_PQ)
        .then_some((
            wgpu::TextureFormat::Rgb10a2Unorm,
            wgpu::SurfaceColorSpace::Bt2100Pq,
        ));
    let (format, color_space) = hdr.or(pq).unwrap_or_else(|| {
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| !format.is_srgb())
            .unwrap_or(wgpu::TextureFormat::Bgra8Unorm);
        (format, wgpu::SurfaceColorSpace::Srgb)
    });
    let alpha_mode = if capabilities
        .alpha_modes
        .contains(&wgpu::CompositeAlphaMode::Opaque)
    {
        wgpu::CompositeAlphaMode::Opaque
    } else {
        capabilities
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto)
    };
    SurfaceChoice {
        format,
        color_space,
        alpha_mode,
        copy_src: capabilities.usages.contains(wgpu::TextureUsages::COPY_SRC),
    }
}

/// Display headroom as wgpu reports it for the surface's current display. All values are optional: platforms
/// report different subsets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct DisplayHeadroom {
    /// Ratio of the display's current peak to SDR white, for tone mapping. 1.0 on an SDR display.
    pub tone_map_headroom: Option<f32>,
    pub current: Option<f32>,
    pub potential: Option<f32>,
    pub reference: Option<f32>,
    pub max_nits: Option<f32>,
    pub sdr_white_nits: Option<f32>,
    pub high_dynamic_range: Option<bool>,
}

impl DisplayHeadroom {
    #[must_use]
    pub fn from_info(info: &wgpu::DisplayHdrInfo) -> Self {
        Self {
            tone_map_headroom: info.tone_map_headroom(),
            current: info.headroom.and_then(|headroom| headroom.current),
            potential: info.headroom.and_then(|headroom| headroom.potential),
            reference: info.headroom.and_then(|headroom| headroom.reference),
            max_nits: info.luminance.and_then(|luminance| luminance.max_nits),
            sdr_white_nits: info.luminance.and_then(|luminance| luminance.sdr_white_nits),
            high_dynamic_range: info.coarse.and_then(|coarse| coarse.high_dynamic_range),
        }
    }

    /// Headroom the output pass uses: the tone-map headroom, at least 1.0, or 1.0 when unknown or invalid.
    #[must_use]
    pub fn effective(self) -> f32 {
        self.tone_map_headroom
            .filter(|headroom| headroom.is_finite())
            .map_or(1.0, |headroom| headroom.max(1.0))
    }
}
