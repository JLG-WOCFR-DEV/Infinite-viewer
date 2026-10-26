use super::*;
use catalog_store::{BoardCamera, BoardNodeId, BoardSelectionToken, CatalogStoreConfig};
use std::{path::PathBuf, time::Instant};

fn statistics(name: &str, samples: &[f64], duration: f64) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    serde_json::json!({"name":name, "sampleCount":samples.len(), "durationMs":duration,
        "p50Ms":percentile(50), "p95Ms":percentile(95), "p99Ms":percentile(99), "maxMs":sorted.last(), "samplesMs":samples})
}

#[test]
#[ignore = "optimized write registry comparison; explicit output and machine required"]
fn optimized_board_write_registry_report() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_WRITE_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let registry = Arc::new(BoardWriteRegistry::default());
    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(
        directory.path().join("bench.sqlite"),
    ))?;
    let boards = [Uuid::new_v4(), Uuid::new_v4()];
    for board in boards {
        store.apply_board_operation(
            board,
            0,
            Uuid::new_v4(),
            &BoardCommand::CreateDocument {
                name: "Benchmark".into(),
            },
            1,
        )?;
    }
    let mut samples = [Vec::new(), Vec::new()];
    let started = Instant::now();
    for index in 1_u32..=128 {
        // Alternate the pair order; both paths use the same connection and schema.
        let order = if index % 2 == 0 { [0, 1] } else { [1, 0] };
        for variant in order {
            let camera = BoardCamera::new(f64::from(index), -f64::from(index), 1.0)?;
            let request = BoardWriteRequest {
                board_id: boards[variant],
                expected_revision: u64::from(index) - 1,
                operation_id: Uuid::new_v4(),
                command: BoardCommand::SaveCamera { camera },
            };
            let tick = Instant::now();
            let revision = if variant == 0 {
                let current = store.board_document(request.board_id)?;
                assert_eq!(current.revision, request.expected_revision);
                if current.camera == camera {
                    current.revision
                } else {
                    store
                        .apply_board_operation(
                            request.board_id,
                            request.expected_revision,
                            request.operation_id,
                            &request.command,
                            i64::from(index) + 1,
                        )?
                        .current_revision
                }
            } else {
                let mut operation = registry.admit(request, WriteOrigin::Camera { scope_generation: 1 })?;
                let revision = operation.apply_camera(&mut store, i64::from(index) + 1)?.revision;
                operation.finish()?;
                revision
            };
            samples[variant].push(tick.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(revision, u64::from(index));
        }
    }
    let duration = started.elapsed().as_secs_f64() * 1000.0;
    let mut scenarios = vec![
        statistics("camera-direct-control", &samples[0], duration),
        statistics("camera-registered", &samples[1], duration),
    ];
    for count in [0_u32, 50_000, 100_000] {
        let mut selection = BoardSelectionToken::all();
        for index in 1..=count {
            selection.point(Some(BoardNodeId::new(Uuid::from_u128(u128::from(index)))?), true)?;
        }
        let request = BoardWriteRequest {
            board_id: Uuid::new_v4(),
            expected_revision: 1,
            operation_id: Uuid::new_v4(),
            command: BoardCommand::TranslateSelection {
                selection,
                delta: [1.0, 0.0],
            },
        };
        let mut samples = Vec::new();
        let started = Instant::now();
        for _ in 0..128 {
            let envelope = request.clone(); // existing caller preparation excluded; admission owns the moved envelope
            let tick = Instant::now();
            registry.admit(envelope, WriteOrigin::Gesture)?.finish()?;
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        scenarios.push(statistics(
            &format!("admission-{count}-selection-exceptions"),
            &samples,
            started.elapsed().as_secs_f64() * 1000.0,
        ));
    }
    scenarios.extend(queued_admission_scenarios(&registry)?);
    let files = [
        "apps/desktop/src-tauri/src/board-write-registry.rs",
        "apps/desktop/src-tauri/src/board-write-queue.rs",
        "apps/desktop/src-tauri/src/board-session-write.rs",
        "apps/desktop/src-tauri/src/board-session-reservation.rs",
        "apps/desktop/src-tauri/src/board-session-outcome.rs",
        "apps/desktop/src-tauri/src/board-session-activation.rs",
        "apps/desktop/src-tauri/src/native-admission.rs",
        "apps/desktop/src-tauri/src/board-write-registry-bench.rs",
        "crates/catalog-store/src/board_operations.rs",
        "Cargo.lock",
    ];
    let mut fingerprint = Sha256::new();
    for file in files {
        fingerprint.update(file.as_bytes());
        fingerprint.update(std::fs::read(root.join(file))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() {
        return Err("missing git SHA".into());
    }
    let dirty = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if !dirty.status.success() {
        return Err("missing checkout status".into());
    }
    let report = serde_json::json!({"benchmark":"native-board-write-registry", "releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(), "gitDirty":!dirty.stdout.is_empty(), "machine":machine,
        "sourceFiles":files, "sourceFingerprint":format!("{:x}", fingerprint.finalize()),
        "hostWorkloadsControlled":false, "existingBudgetChanged":false, "scenarios":scenarios,
        "scope":"Paired SQLite camera write control versus registry; separate immediate and queued admission costs at 0/50k/100k exceptions. Queued reserve-release includes a cancelled View reservation and promotion, without host capture or SQLite checkpoint. Excludes host/GPU, IPC, selection evaluation, content mutation and window closure. No end-to-end viewport qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}

fn queued_admission_scenarios(
    registry: &Arc<BoardWriteRegistry>,
) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let mut scenarios = Vec::new();
    for count in [0_u32, 50_000, 100_000] {
        let mut selection = BoardSelectionToken::all();
        for index in 1..=count {
            selection.point(Some(BoardNodeId::new(Uuid::from_u128(u128::from(index)))?), true)?;
        }
        let request = BoardWriteRequest {
            board_id: Uuid::new_v4(),
            expected_revision: 1,
            operation_id: Uuid::new_v4(),
            command: BoardCommand::TranslateSelection {
                selection,
                delta: [1.0, 0.0],
            },
        };
        for reserve in [false, true] {
            let mut samples = Vec::new();
            let started = Instant::now();
            for _ in 0..128 {
                let envelope = request.clone(); // caller clone excluded, as in the immediate control
                let tick = Instant::now();
                runtime.block_on(async {
                    let reservation = if reserve {
                        Some(registry.reserve_session(
                            session::ReservationKind::View,
                            WritePermit::Activity(registry.admission.activity()?),
                        )?)
                    } else {
                        None
                    };
                    let queued = registry.queue(envelope, WriteOrigin::Gesture, false)?;
                    drop(reservation);
                    queued
                        .wait_for_test(std::time::Duration::from_secs(1))
                        .await?
                        .finish()?;
                    Ok::<(), Box<dyn std::error::Error>>(())
                })?;
                samples.push(tick.elapsed().as_secs_f64() * 1000.0);
            }
            let kind = if reserve { "reserve-release" } else { "uncontended" };
            scenarios.push(statistics(
                &format!("queued-{kind}-{count}-selection-exceptions"),
                &samples,
                started.elapsed().as_secs_f64() * 1000.0,
            ));
        }
    }
    Ok(scenarios)
}
