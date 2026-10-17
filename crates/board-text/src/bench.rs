use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

pub fn inputs() -> Result<(PathBuf, String, String, serde_json::Value), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_TEXT_OUTPUT")?);
    let machine = serde_json::from_str(&std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?)?;
    let evidence: serde_json::Value =
        serde_json::from_slice(&std::fs::read(std::env::var("INFINITE_VIEWER_TEXT_BUILD")?)?)?;
    let binary_sha = format!("{:x}", Sha256::digest(std::fs::read(std::env::current_exe()?)?));
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    let sha = String::from_utf8(head.stdout)?.trim().to_owned();
    if !head.status.success()
        || !status.status.success()
        || !status.stdout.is_empty()
        || evidence["passed"] != true
        || evidence["gitDirty"] != false
        || evidence["gitSha"] != sha
        || evidence["testBinarySha256"] != binary_sha
        || output.exists()
        || !output.starts_with(root.join("artifacts"))
    {
        return Err("invalid benchmark provenance".into());
    }
    Ok((output, sha, binary_sha, machine))
}

#[test]
#[ignore = "optimized text raster; explicit clean build provenance and output required"]
fn optimized_note_text_report() -> Result<(), Box<dyn std::error::Error>> {
    let (output, sha, binary_sha, machine) = inputs()?;
    let started = Instant::now();
    let mut raster = TextRasterizer::new();
    let font_initialization_ms = started.elapsed().as_secs_f64() * 1000.0;
    let mut scenarios = Vec::new();
    for (name, text, width) in [
        (
            "latin",
            String::from("Une note en français, avec accents, des mots et plusieurs lignes."),
            320.0,
        ),
        (
            "unicode",
            String::from("Bonjour שלום العربية 日本語 中文 한글 e\u{301} 👩🏽‍💻\nUne autre ligne."),
            320.0,
        ),
        ("maximum-long-note", "a".repeat(MAX_TEXT_BYTES), 320.0),
        ("maximum-narrow-note", "a".repeat(MAX_TEXT_BYTES), 32.0),
    ] {
        for scale in [1.0, 2.0] {
            let mut request = tests::request(1, &text);
            request.note_size = [width, 1_000_000.0];
            request.size_px = [512, 512];
            request.scale = scale;
            for _ in 0..4 {
                let _ = raster.rasterize(&request, || false)?;
            }
            let start = Instant::now();
            let mut samples = Vec::new();
            let mut bytes = 0;
            let mut lines = 0;
            for _ in 0..32 {
                let tick = Instant::now();
                let tile = raster.rasterize(&request, || false)?;
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                bytes = tile.rgba.len();
                lines = tile.layout_lines;
                assert_eq!(tile.missing_glyphs, 0);
                assert!(tile.rgba.chunks_exact(4).any(|p| p[3] > 0));
            }
            let duration = start.elapsed().as_secs_f64() * 1000.0;
            let mut ordered = samples.clone();
            ordered.sort_by(f64::total_cmp);
            let p = |q: usize| ordered[(ordered.len() * q).div_ceil(100) - 1];
            scenarios.push(serde_json::json!({"name":name,"scale":scale,"textBytes":text.len(),"noteWidth":width,
                "tileSize":[512,512],"outputBytes":bytes,"layoutLines":lines,"sampleCount":samples.len(),"warmupCount":4,
                "p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":ordered.last(),"durationMs":duration,"samplesMs":samples}));
        }
    }
    let mut visual = tests::request(
        1,
        "Une note en français — été.\nBonjour שלום العربية 123\n日本語 中文 한글\ne\u{301} et 👩🏽‍💻 🌈",
    );
    visual.note_size = [340.0, 210.0];
    visual.scale = 1.5;
    visual.size_px = [512, 320];
    let tile = raster.rasterize(&visual, || false)?;
    let mut ppm = b"P6\n512 320\n255\n".to_vec();
    for pixel in tile.rgba.chunks_exact(4) {
        for color in &pixel[..3] {
            ppm.push(u8::try_from(
                (u32::from(*color) * u32::from(pixel[3]) + 30 * (255 - u32::from(pixel[3])) + 127) / 255,
            )?);
        }
    }
    std::fs::write(output.with_extension("ppm"), ppm)?;
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"note-text-raster","gitSha":sha,"gitDirty":false,
        "binarySha256":binary_sha,"releaseBuild":true,"machine":machine,"hostWorkloadsControlled":false,
        "fontInitializationMs":font_initialization_ms,"durationMs":started.elapsed().as_secs_f64()*1000.0,
        "scenarios":scenarios,"scope":"CPU shaping and clipped straight-alpha sRGB raster only. System fonts on this host. Font initialization measured separately once; retained font caches warmed. Per-tile glyph cache recreated, capped at 1 MiB plus one glyph. Excludes worker queue latency, GPU, IPC, UI and installed application.",
        "qualification":"No historical baseline; diagnostic evidence, not full note rendering qualification.","existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
