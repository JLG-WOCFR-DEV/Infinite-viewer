use super::*;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "optimized native note planner; explicit clean build provenance and output required"]
fn optimized_note_planner_report() -> Result<(), Box<dyn std::error::Error>> {
    let (output, git_sha, binary_sha, machine) = inputs()?;
    let campaign = Instant::now();
    let mut scenarios = Vec::new();
    for count in [1_u32, 64, 1024] {
        for dpi in [1_u16, 2] {
            for rotated in [false, true] {
                let (assets, contents, camera) = fixture(count, dpi, rotated);
                let frame = |index: u32| {
                    let moved = Camera {
                        world_center: camera.world_center + glam::DVec2::new(f64::from(index % 2), 0.0),
                        ..camera
                    };
                    plan(tests::context(), moved, false, &assets, &contents)
                };
                for index in 0..8 {
                    std::hint::black_box(frame(index)?);
                }
                let started = Instant::now();
                let mut samples = Vec::with_capacity(128);
                let mut tile_count = 0;
                let mut reduced = false;
                for index in 8..136 {
                    let tick = Instant::now();
                    let plan = std::hint::black_box(frame(index)?);
                    samples.push(tick.elapsed().as_secs_f64() * 1000.0);
                    tile_count = plan.tiles.len();
                    reduced = plan.reduced;
                    assert_eq!(
                        plan.tiles
                            .iter()
                            .map(|tile| tile.gpu.node_key)
                            .collect::<std::collections::HashSet<_>>()
                            .len(),
                        count as usize
                    );
                }
                let duration = started.elapsed().as_secs_f64() * 1000.0;
                let mut sorted = samples.clone();
                sorted.sort_by(f64::total_cmp);
                let p = |q: usize| sorted[(sorted.len() * q).div_ceil(100) - 1];
                scenarios.push(serde_json::json!({"name":"visible-note-planning","noteCount":count,"dpiScale":dpi,"rotationDegrees":if rotated{15}else{0},"textTiles":tile_count,"reduced":reduced,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":sorted.last(),"sampleCount":samples.len(),"warmupCount":8,"durationMs":duration,"samplesMs":samples}));
            }
        }
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-note-visible-planning","gitSha":git_sha,"gitDirty":false,"binarySha256":binary_sha,"machine":machine,"releaseBuild":true,"evidenceEligible":true,"hostWorkloadsControlled":false,"durationMs":campaign.elapsed().as_secs_f64()*1000.0,"scenarios":scenarios,"existingBudgetChanged":false,"scope":"Actual native host planning function: visible bounds, note occlusion, raster resolution reduction, identity hashing and complete 4 MiB page admission. Disjoint notes at distant coordinates, alternating one-world-unit camera translation. Includes all visible nodes. Excludes raster worker, renderer reconciliation, GPU, SQLite, IPC, window presentation and input latency.","qualification":"New planner diagnostic, no historical baseline; uncontrolled host load. Does not qualify application frame time."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

fn fixture(count: u32, dpi: u16, rotated: bool) -> (Vec<SceneAsset>, HashMap<u128, Content>, Camera) {
    let columns = match count {
        1 => 1,
        64 => 8,
        _ => 32,
    };
    let viewport_edge = match count {
        1 => 512_u16,
        64 => 1024,
        _ => 4096,
    };
    let edge = f64::from(viewport_edge);
    let center = glam::DVec2::new(900_000_000.125, -900_000_000.25);
    let assets = (0..count)
        .map(|i| {
            let rect = if count == 1 {
                [center.x - 160.0, center.y - 90.0, 320.0, 180.0]
            } else {
                [
                    f64::from(i % columns).mul_add(128.0, center.x - edge / 2.0 + 16.0),
                    f64::from(i / columns).mul_add(128.0, center.y - edge / 2.0 + 24.0),
                    80.0,
                    40.0,
                ]
            };
            SceneAsset {
                canvas_rotation_degrees: if rotated { 15.0 } else { 0.0 },
                ..tests::note(u128::from(i + 1), rect)
            }
        })
        .collect::<Vec<_>>();
    let content = assets
        .iter()
        .map(|a| (a.asset_key, Content::new("Bonjour — note visible")))
        .collect();
    (
        assets,
        content,
        Camera {
            world_center: center,
            viewport_px: glam::Vec2::splat(f32::from(viewport_edge)),
            dpi_scale: f32::from(dpi),
            ..tests::camera()
        },
    )
}

fn inputs() -> Result<(PathBuf, String, String, String), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_TEXT_HOST_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    let evidence: serde_json::Value =
        serde_json::from_slice(&std::fs::read(std::env::var("INFINITE_VIEWER_TEXT_HOST_BUILD")?)?)?;
    let git_sha = evidence["gitSha"].as_str().ok_or("build SHA required")?;
    let binary_sha = format!("{:x}", Sha256::digest(std::fs::read(std::env::current_exe()?)?));
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if evidence["passed"] != true
        || evidence["gitDirty"] != false
        || evidence["testBinarySha256"].as_str() != Some(binary_sha.as_str())
        || machine.trim().is_empty()
        || output.exists()
        || !output.starts_with(root.join("artifacts"))
        || !git.status.success()
        || String::from_utf8(git.stdout)?.trim() != git_sha
        || !status.status.success()
        || !status.stdout.is_empty()
    {
        return Err("invalid benchmark provenance or output".into());
    }
    Ok((output, git_sha.to_owned(), binary_sha, machine))
}
