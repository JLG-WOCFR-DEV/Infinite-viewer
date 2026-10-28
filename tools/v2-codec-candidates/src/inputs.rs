//! Inputs encoded locally from synthetic sources, with the tools a user's files come from: `sips` (Apple's AVIF),
//! `ffmpeg` with libaom (lossless 12-bit RGB AVIF and camera-like 10-bit 4:2:0) and `cjxl` (libjxl).
//!
//! - charts: the P2.0 fixtures, encoded losslessly where the format allows, so exit criterion 3 measures the decoder;
//! - large: the benchmark pattern at 24 MP (and 100 MP on request), for robustness, speed and memory.
//!
//! No photo is involved; `inputs.json` lists what was made and with which command.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use v2_conformance::{bench, fixtures};

use crate::Result;

/// Fixture → ffmpeg colour tags (primaries, transfer) for its CICP-equivalent AVIF.
const CHARTS: &[(&str, &str, &str)] = &[
    ("png16-srgb", "bt709", "iec61966-2-1"),
    ("png16-display-p3-icc", "smpte432", "iec61966-2-1"),
    ("png16-rec2020-pq-cicp", "bt2020", "smpte2084"),
    ("png16-rec2020-hlg-cicp", "bt2020", "arib-std-b67"),
];

fn tool(program: &str, args: &[&str]) -> Result<()> {
    let output = Command::new(program).args(args).output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into())
    }
}

fn path(dir: &Path, name: &str) -> String {
    dir.join(name).display().to_string()
}

pub fn generate(dir: &Path, megapixels: &[u32]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut inputs: Vec<Value> = Vec::new();
    let all = fixtures::all()?;
    for (id, primaries, transfer) in CHARTS {
        let fixture = all.iter().find(|f| f.id == *id).ok_or("missing fixture")?;
        let png = format!("{id}.png");
        std::fs::write(dir.join(&png), &fixture.bytes)?;
        // 4:4:4 at 12 bits and crf 0: lossless in YCbCr, close to lossless in RGB. RGB (gbrp) AVIF from ffmpeg
        // leaves the AV1 sequence header at BT.709/sRGB/identity whatever the tags, so it would mislabel the colour.
        let lossless = format!("{id}.yuv444p12.avif");
        tool(
            "ffmpeg",
            &[
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-i",
                &path(dir, &png),
                "-c:v",
                "libaom-av1",
                "-crf",
                "0",
                "-still-picture",
                "1",
                "-pix_fmt",
                "yuv444p12le",
                "-color_primaries",
                primaries,
                "-color_trc",
                transfer,
                "-colorspace",
                "bt709",
                "-color_range",
                "pc",
                &path(dir, &lossless),
            ],
        )?;
        inputs.push(
            json!({ "id": format!("{id}/avif-yuv444p12"), "file": lossless, "fixture": id,
            "encoder": "ffmpeg libaom crf 0 yuv444p12le full range" }),
        );
        let sips = format!("{id}.sips.avif");
        tool(
            "sips",
            &[
                "-s",
                "format",
                "avif",
                &path(dir, &png),
                "--out",
                &path(dir, &sips),
            ],
        )?;
        inputs.push(json!({ "id": format!("{id}/avif-sips"), "file": sips, "fixture": id, "encoder": "sips (lossy)" }));
        let jxl = format!("{id}.lossless.jxl");
        tool(
            "cjxl",
            &[&path(dir, &png), &path(dir, &jxl), "-d", "0", "--quiet"],
        )?;
        inputs.push(
            json!({ "id": format!("{id}/jxl-lossless"), "file": jxl, "fixture": id, "encoder": "cjxl -d 0" }),
        );
    }
    for &mp in megapixels {
        // 3:2 frames, as cameras make them.
        let height = (f64::from(mp) * 1e6 / 1.5).sqrt().round();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few thousand pixels"
        )]
        let (width, height) = ((height * 1.5).round() as u32, height as u32);
        for source in bench::sources(width, height)? {
            let (stem, avif_tags) = match source.id {
                "png16-rec2020-pq-cicp" => ("pq16", ["bt2020", "smpte2084", "bt2020nc"]),
                "png8-srgb" => ("srgb8", ["bt709", "iec61966-2-1", "bt709"]),
                _ => continue,
            };
            let png = format!("large-{mp}mp-{stem}.png");
            std::fs::write(dir.join(&png), &source.bytes)?;
            let camera = format!("large-{mp}mp-{stem}.yuv420p10.avif");
            tool(
                "ffmpeg",
                &[
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-i",
                    &path(dir, &png),
                    "-c:v",
                    "libaom-av1",
                    "-crf",
                    "28",
                    "-cpu-used",
                    "8",
                    "-still-picture",
                    "1",
                    "-pix_fmt",
                    "yuv420p10le",
                    "-color_primaries",
                    avif_tags[0],
                    "-color_trc",
                    avif_tags[1],
                    "-colorspace",
                    avif_tags[2],
                    &path(dir, &camera),
                ],
            )?;
            inputs.push(
                json!({ "id": format!("large-{mp}mp-{stem}/avif-yuv420p10"), "file": camera,
                "encoder": "ffmpeg libaom crf 28 yuv420p10le", "size": [width, height] }),
            );
            let sips = format!("large-{mp}mp-{stem}.sips.avif");
            tool(
                "sips",
                &[
                    "-s",
                    "format",
                    "avif",
                    &path(dir, &png),
                    "--out",
                    &path(dir, &sips),
                ],
            )?;
            inputs.push(
                json!({ "id": format!("large-{mp}mp-{stem}/avif-sips"), "file": sips, "encoder": "sips",
                "size": [width, height] }),
            );
            let jxl = format!("large-{mp}mp-{stem}.d1.jxl");
            tool(
                "cjxl",
                &[
                    &path(dir, &png),
                    &path(dir, &jxl),
                    "-d",
                    "1",
                    "-e",
                    "3",
                    "--quiet",
                ],
            )?;
            inputs.push(
                json!({ "id": format!("large-{mp}mp-{stem}/jxl-d1"), "file": jxl, "encoder": "cjxl -d 1 -e 3",
                "size": [width, height] }),
            );
            std::fs::remove_file(dir.join(&png))?;
        }
    }
    let listing = json!({ "megapixels": megapixels, "inputs": inputs });
    std::fs::write(
        dir.join("inputs.json"),
        serde_json::to_string_pretty(&listing)? + "\n",
    )?;
    Ok(())
}
