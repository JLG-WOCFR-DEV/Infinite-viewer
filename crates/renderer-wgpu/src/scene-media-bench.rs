use super::*;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::{Duration, Instant};
#[test]
#[ignore = "optimized renderer metadata benchmark, explicit machine and output required"]
fn optimized_scene_media_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_SCENE_MEDIA_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(workspace.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let mut reports = Vec::new();
    for count in [1024_usize, 50_000] {
        let assets = (0..count)
            .map(|index| SceneAsset {
                grid_rect: Some([
                    f64::from(u16::try_from(index % 250).unwrap_or(0)) * 140.0,
                    f64::from(u16::try_from(index / 250).unwrap_or(0)) * 100.0,
                    124.0,
                    88.0,
                ]),
                asset_key: index as u128,
                media_key: index as u128,
                layout_index: index,
                resident: index < 1024,
                aspect_ratio: 1.4,
                color_seed: 0,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop_rect: [0.0, 0.0, 1.0, 1.0],
                crop_editing: false,
                canvas_rotation_degrees: 0.0,
                canvas_rect: None,
                selected: index == 0,
                active: index == 0,
            })
            .collect::<Vec<_>>();
        let allocations = HashMap::from([(
            PreviewKey {
                asset_key: 0,
                lod: 160,
            },
            AtlasAllocation {
                page: 0,
                x: 2,
                y: 2,
                width: 160,
                height: 120,
            },
        )]);
        for _ in 0..16 {
            std::hint::black_box(generate_scene_instances(
                SceneView::new(LayoutMode::Grid),
                &assets,
                &allocations,
                1.0,
                CompareDetail::default(),
                None,
                &HashMap::new(),
            ));
        }
        let started = Instant::now();
        let mut samples = Vec::new();
        while samples.len() < 2000 && (samples.len() < 128 || started.elapsed() < Duration::from_secs(1)) {
            let tick = Instant::now();
            let instances = generate_scene_instances(
                SceneView::new(LayoutMode::Grid),
                &assets,
                &allocations,
                1.0,
                CompareDetail::default(),
                None,
                &HashMap::new(),
            );
            assert_eq!(instances.len(), count);
            std::hint::black_box(instances);
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        samples.sort_by(f64::total_cmp);
        let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
        reports.push(serde_json::json!({"name":format!("unique-instance-geometry-{count}"),"instanceCount":count,"residentResources":1,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"warmupCount":16}));
    }
    let source_files = [
        "crates/renderer-wgpu/src/lib.rs",
        "crates/viewport-engine/src/lib.rs",
        "crates/renderer-wgpu/src/gallery.rs",
        "crates/renderer-wgpu/src/shaders/synthetic.wgsl",
        "crates/renderer-wgpu/src/scene-media-bench.rs",
        "crates/renderer-wgpu/Cargo.toml",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for path in source_files {
        fingerprint.update(path.as_bytes());
        fingerprint.update(std::fs::read(workspace.join(path))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success() {
        return Err("missing SHA".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"renderer-scene-metadata","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":reports,"scope":"warmed CPU geometry synthesis and texture-slot lookup with one resident allocation; excludes GPU execution, upload, frame, decode, disk and IPC; the 50k case is metadata, not 50k detailed textures","existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
