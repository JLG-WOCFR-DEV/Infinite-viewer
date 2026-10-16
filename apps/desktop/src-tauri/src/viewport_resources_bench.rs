use super::{ResidentResourceBindings, tests::scene};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[test]
#[ignore = "optimized resident resource routing evidence; output and machine environment required"]
fn optimized_resident_resource_routing_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("benchmark requires --release".into());
    }
    let workspace = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = std::path::PathBuf::from(std::env::var("INFINITE_VIEWER_RESOURCE_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if !output.starts_with(workspace.join("artifacts")) || machine.trim().is_empty() {
        return Err("artifact output and machine identity required".into());
    }
    let mut scenarios = Vec::new();
    for count in [32, 1024] {
        let identities = (0..count)
            .map(|_| (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()))
            .collect::<Vec<_>>();
        let assets = identities
            .iter()
            .map(|(item, asset, location)| scene(*item, *asset, Some(*location)))
            .collect::<Result<Vec<_>, _>>()?;
        let bindings = ResidentResourceBindings::from_scene(&assets);
        for rebuilding in [true, false] {
            let started = Instant::now();
            let mut samples = Vec::new();
            while samples.len() < 200_000
                && (samples.len() < 1000 || started.elapsed() < Duration::from_secs(2))
            {
                let measured = Instant::now();
                if rebuilding {
                    std::hint::black_box(ResidentResourceBindings::from_scene(&assets));
                } else {
                    for (_, asset, location) in identities.iter().take(24) {
                        std::hint::black_box(
                            bindings
                                .unique_target(*asset, *location)
                                .ok_or("binding absent")?,
                        );
                    }
                }
                samples.push(measured.elapsed().as_secs_f64() * 1_000_000.0);
            }
            let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
            samples.sort_by(f64::total_cmp);
            let percentile =
                |percent: usize| samples[(samples.len() * percent).div_ceil(100).saturating_sub(1)];
            scenarios.push(serde_json::json!({"name":format!("{}-{count}",if rebuilding {"scene-bindings"} else {"24-resource-lookups"}),"residentCount":count,"sampleCount":samples.len(),"durationMs":duration_ms,"p50Us":percentile(50),"p95Us":percentile(95),"p99Us":percentile(99),"maxUs":samples.last().copied().ok_or("empty samples")?}));
        }
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success() {
        return Err("git identity unavailable".into());
    }
    let mut fingerprint = blake3::Hasher::new();
    for relative in [
        "apps/desktop/src-tauri/src/viewport_resources.rs",
        "apps/desktop/src-tauri/src/viewport_resources_bench.rs",
        "apps/desktop/src-tauri/src/viewport_host.rs",
        "apps/desktop/src-tauri/src/lib.rs",
        "apps/desktop/src-tauri/src/photo_edit.rs",
    ] {
        fingerprint.update(relative.as_bytes());
        fingerprint.update(&std::fs::read(workspace.join(relative))?);
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"resident-real-resource-to-display-routing","phase":"after","releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFingerprint":fingerprint.finalize().to_hex().as_str(),"fingerprintAlgorithm":"blake3","machine":machine,"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"qualification":"new resource/display identity protocol; complete resident binding construction and bounded resource lookups only, excluding decode, disk, cache, IPC, texture upload and frame; no historical comparable report and no budget changed"});
    std::fs::create_dir_all(output.parent().ok_or("output parent absent")?)?;
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
