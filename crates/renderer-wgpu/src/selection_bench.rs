use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};
#[test]
#[ignore = "optimized native batch selection report; explicit output and machine required"]
fn optimized_scene_selection_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_SELECTION_GPU_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let (device, queue) = tests::request_test_gpu().ok_or("GPU required")?;
    let mut scenarios = Vec::new();
    for count in [1024_u32, 50_000] {
        let mut renderer = SyntheticRenderer::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb, count);
        renderer.set_layout(&queue, LayoutMode::Canvas, count);
        let assets = (0..count)
            .map(|index| {
                Ok(SceneAsset {
                    grid_rect: None,
                    asset_key: u128::from(index + 1),
                    media_key: 11,
                    layout_index: usize::try_from(index)?,
                    resident: true,
                    aspect_ratio: 1.0,
                    color_seed: 0,
                    quarter_turns: 0,
                    straighten_degrees: 0.0,
                    crop_rect: [0.0, 0.0, 1.0, 1.0],
                    crop_editing: false,
                    canvas_rect: Some([f64::from(index).mul_add(40.0, 900_000_000.0), 0.0, 32.0, 32.0]),
                    canvas_rotation_degrees: 0.0,
                    selected: false,
                    active: false,
                })
            })
            .collect::<Result<Vec<_>, std::num::TryFromIntError>>()?;
        renderer.set_scene(&queue, &assets);
        let all = assets
            .iter()
            .map(|a| a.asset_key)
            .collect::<std::collections::HashSet<_>>();
        let empty = std::collections::HashSet::new();
        for operation in ["selection-change", "selection-same"] {
            renderer.set_scene_selection(&queue, &all, Some(1));
            let before = renderer.stats().upload_bytes;
            let started = Instant::now();
            let mut samples = Vec::new();
            while samples.len() < 2000 && (samples.len() < 128 || started.elapsed().as_secs_f64() < 1.0) {
                let changed = operation == "selection-change" && samples.len().is_multiple_of(2);
                let tick = Instant::now();
                renderer.set_scene_selection(
                    &queue,
                    if changed { &empty } else { &all },
                    if changed { None } else { Some(1) },
                );
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                // Flush staged copies outside the timed CPU update; otherwise repeated writes
                // accumulate staging allocations instead of modelling the native render loop.
                queue.submit([]);
            }
            let uploaded = renderer.stats().upload_bytes - before;
            if operation == "selection-same" {
                assert_eq!(uploaded, 0);
            }
            let duration = started.elapsed().as_secs_f64() * 1000.0;
            samples.sort_by(f64::total_cmp);
            let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("{operation}-{count}"),"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"uploadedVertexBytes":uploaded,"scope":"native batch selection flag update and queue upload; metadata only, no textures, GPU completion, IPC or frame time; native document residency remains 1024"}));
        }
    }
    let source_files = [
        "crates/renderer-wgpu/src/lib.rs",
        "crates/renderer-wgpu/src/selection_bench.rs",
        "crates/renderer-wgpu/src/shaders/synthetic.wgsl",
        "crates/viewport-engine/src/lib.rs",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for file in source_files {
        fingerprint.update(file.as_bytes());
        fingerprint.update(std::fs::read(root.join(file))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("missing SHA".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"renderer-native-selection","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"scope":"warmed batch occurrence flags and instance queue upload; excludes GPU completion, IPC, media and full frames","baselineAvailable":false,"existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
