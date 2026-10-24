//! Independent writers/readers on macOS (ImageIO / CoreImage) via `scripts/apple_imageio.swift`.

use std::path::{Path, PathBuf};
use std::process::Command;

use half::f16;

use crate::color::{self, Primaries};
use crate::contract::{ColorSignal, DecodedImage, SourceEncoding};
use crate::fixtures::{self, COLUMNS, PATCH};

pub struct Helper {
    pub binary: PathBuf,
    pub work: PathBuf,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageIoDecode {
    pub summary: serde_json::Value,
    #[serde(skip)]
    pub image: Option<DecodedImage>,
}

impl Helper {
    /// Compiles the helper with `swiftc -O` into `work`.
    ///
    /// # Errors
    /// Fails when `swiftc` is unavailable or the script does not compile.
    pub fn build(script: &Path, work: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
        let binary = work.join("apple_imageio");
        let status = Command::new("swiftc").args(["-O", "-suppress-warnings"]).arg(script).arg("-o").arg(&binary).status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("swiftc failed".into());
        }
        Ok(Self { binary, work: work.to_path_buf() })
    }

    fn run(&self, args: &[&str]) -> Result<String, String> {
        let out = Command::new(&self.binary).args(args).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn path(&self, name: &str) -> String {
        self.work.join(name).to_string_lossy().into_owned()
    }

    /// PQ chart → 16-bit PQ samples → ImageIO AVIF/HEIC.
    ///
    /// # Errors
    /// Propagates helper failures.
    pub fn encode_pq(&self, chart: &fixtures::Chart, extension: &str) -> Result<Vec<u8>, String> {
        let (w, h) = chart.size();
        let raw: Vec<u8> = chart.rgba16().as_raw().iter().flat_map(|v| v.to_le_bytes()).collect();
        let input = self.path("pq.u16");
        std::fs::write(&input, raw).map_err(|e| e.to_string())?;
        let output = self.path(&format!("pq.{extension}"));
        self.run(&["encode-pq", &input, &w.to_string(), &h.to_string(), &output])?;
        std::fs::read(&output).map_err(|e| e.to_string())
    }

    /// Gain-map chart → CoreImage gain-map HEIC / JPEG.
    ///
    /// # Errors
    /// Propagates helper failures.
    pub fn encode_gain_map(&self, extension: &str) -> Result<Vec<u8>, String> {
        let patches = fixtures::gain_map_patches();
        let rows = (patches.len() as u32).div_ceil(COLUMNS);
        let (w, h) = (COLUMNS * PATCH, rows * PATCH);
        let mut sdr = vec![0f32; (w * h * 4) as usize];
        let mut hdr = vec![0f32; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y / PATCH) * COLUMNS + x / PATCH) as usize;
                let o = ((y * w + x) * 4) as usize;
                let (s, d) = patches.get(i).map_or(([0.0; 3], [0.0; 3]), |p| (p.sdr, p.hdr));
                sdr[o..o + 4].copy_from_slice(&[s[0] as f32, s[1] as f32, s[2] as f32, 1.0]);
                hdr[o..o + 4].copy_from_slice(&[d[0] as f32, d[1] as f32, d[2] as f32, 1.0]);
            }
        }
        let (sp, hp) = (self.path("gm-sdr.f32"), self.path("gm-hdr.f32"));
        std::fs::write(&sp, bytemuck::cast_slice::<f32, u8>(&sdr)).map_err(|e| e.to_string())?;
        std::fs::write(&hp, bytemuck::cast_slice::<f32, u8>(&hdr)).map_err(|e| e.to_string())?;
        let output = self.path(&format!("gainmap.{extension}"));
        self.run(&["encode-gainmap", &sp, &hp, &w.to_string(), &h.to_string(), &output])?;
        std::fs::read(&output).map_err(|e| e.to_string())
    }

    /// ImageIO HDR decode into extended linear Rec.2020, rescaled so 1.0 = `white_scale` input.
    ///
    /// # Errors
    /// Propagates helper failures.
    pub fn decode_hdr(&self, bytes: &[u8], extension: &str, codec: &'static str, scale: f64) -> Result<ImageIoDecode, String> {
        let input = self.path(&format!("decode-in.{extension}"));
        std::fs::write(&input, bytes).map_err(|e| e.to_string())?;
        let output = self.path("decode-out.f32");
        let stdout = self.run(&["decode-hdr", &input, &output])?;
        let summary: serde_json::Value = serde_json::from_str(stdout.trim()).map_err(|e| e.to_string())?;
        let raw = std::fs::read(&output).map_err(|e| e.to_string())?;
        let floats: &[f32] = bytemuck::cast_slice(&raw);
        let w = summary["width"].as_u64().unwrap_or(0) as u32;
        let h = summary["height"].as_u64().unwrap_or(0) as u32;
        // CoreGraphics bitmap rows start at the top for this context; un-premultiply (alpha is 1).
        let pixels: Vec<f16> = floats
            .chunks_exact(4)
            .flat_map(|p| [p[0] as f64 * scale, p[1] as f64 * scale, p[2] as f64 * scale, p[3] as f64].map(f16::from_f64))
            .collect();
        let peak = pixels.chunks_exact(4).map(|p| color::luminance(Primaries::Rec2020, [p[0].to_f64(), p[1].to_f64(), p[2].to_f64()])).fold(0.0, f64::max);
        let source = SourceEncoding {
            codec,
            bits_per_sample: summary["depth"].as_u64().unwrap_or(0) as u8,
            float_samples: false,
            signal: ColorSignal::Assumed { reason: "ImageIO kCGImageSourceDecodeToHDR → extended linear Rec.2020" },
            content_peak_nits: None,
        };
        let image = DecodedImage {
            width: w,
            height: h,
            pixels,
            source,
            working: DecodedImage::working_description(peak as f32),
            gain_map: None,
        };
        Ok(ImageIoDecode { summary, image: Some(image) })
    }
}
