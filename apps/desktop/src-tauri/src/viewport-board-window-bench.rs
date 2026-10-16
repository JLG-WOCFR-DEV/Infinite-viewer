use super::*;
use catalog_store::{BoardNode, BoardNodeId, BoardNodeKind, BoardTransform, CanvasRect};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Instant};
#[test]
#[ignore = "optimized native window report; explicit machine and artifact destination required"]
fn optimized_board_window_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_WINDOW_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let camera = Camera {
        viewport_px: glam::Vec2::splat(800.0),
        ..Camera::default()
    };
    let fixture = (0..1024)
        .map(|index| {
            Ok(BoardViewportNode {
                resource: None,
                node: BoardNode {
                    id: BoardNodeId::new(Uuid::new_v4())?,
                    kind: BoardNodeKind::Note,
                    parent: None,
                    transform: BoardTransform {
                        rect: CanvasRect::new(0.0, 0.0, 10.0, 10.0)?,
                        rotation_degrees: 0.0,
                        crop: None,
                    },
                    z_order: i64::from(index),
                    locked: false,
                    collapsed: false,
                    text: Some("Synthetic".into()),
                    asset_id: None,
                    location_key: None,
                },
            })
        })
        .collect::<Result<Vec<_>, catalog_store::CatalogError>>()?;
    let mut scenarios = Vec::new();
    for name in [
        "cached-pan",
        "zoom-refinement",
        "settled-fit-refinement",
        "unchanged-scene-rescope",
    ] {
        let started = Instant::now();
        let mut samples = Vec::new();
        while samples.len() < 2000 && (samples.len() < 128 || started.elapsed().as_secs_f64() < 1.0) {
            let mut window = BoardWindow::new(BoardContext {
                id: Uuid::new_v4(),
                revision: 0,
                scope_generation: 1,
            });
            window.bounds = Some(bounds(camera.overscan_world_bounds(1.75)));
            window.phase = WindowPhase::Complete;
            window.nodes.clone_from(&fixture);
            if name == "settled-fit-refinement" {
                let request = window.begin_fit();
                window.mark_fit_applied(request);
            }
            let target = if name == "zoom-refinement" {
                Camera {
                    log2_zoom: 4.0,
                    ..camera
                }
            } else {
                Camera {
                    world_center: camera.world_center + glam::DVec2::new(1.0, 0.0),
                    ..camera
                }
            };
            let tick = Instant::now();
            if name == "unchanged-scene-rescope" {
                window.rescope(BoardContext {
                    scope_generation: window.context.scope_generation + 1,
                    ..window.context
                });
            }
            window.prepare_fit_window(false);
            let request = window.request(target);
            // Observe the scope as well as the request, including cached/no-request paths.
            std::hint::black_box((&window.context, &request));
            let elapsed = tick.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(
                request.is_some(),
                matches!(name, "zoom-refinement" | "settled-fit-refinement")
            );
            if name == "unchanged-scene-rescope" {
                assert_eq!(window.nodes.len(), 1024);
            }
            assert!(window.nodes.len() <= 1024);
            std::hint::black_box(request);
            samples.push(elapsed);
        }
        let duration = started.elapsed().as_secs_f64() * 1000.0;
        samples.sort_by(f64::total_cmp);
        let p = |q: usize| samples[(samples.len() * q).div_ceil(100).saturating_sub(1)];
        scenarios.push(serde_json::json!({"name":name,"residentNodes":1024,"p50Ms":p(50),"p95Ms":p(95),"p99Ms":p(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"warmupCount":0}));
    }
    let source_files = [
        "apps/desktop/src-tauri/src/viewport-board-runtime.rs",
        "apps/desktop/src-tauri/src/viewport-board-window-bench.rs",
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
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"native-board-window","releaseBuild":true,"machine":machine,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFiles":source_files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios,"scope":"CPU native window request/refinement with 1024 synthetic note records; fixture allocation/cloning excluded from samples but included in duration; excludes paging IO, hierarchy, previews, Tokio notification, IPC, GPU and frames","baselineAvailable":false,"existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
