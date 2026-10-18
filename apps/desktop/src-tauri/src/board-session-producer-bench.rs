//! Synthetic headless measurements of the real signal and producer; no native motion budget.
use super::*;
use sha2::{Digest, Sha256};
use std::{hint::black_box, path::PathBuf, time::Instant as WallInstant};

fn statistics(name: &str, samples: &[f64], duration: f64, batch: usize) -> serde_json::Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    serde_json::json!({"name":name,"sampleCount":samples.len(),"durationMs":duration,
        "operationsPerSample":batch,"p50Ms":percentile(50),"p95Ms":percentile(95),
        "p99Ms":percentile(99),"maxMs":sorted.last(),"samplesMs":samples})
}

fn signal_scenarios() -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let harness = Harness::new(Mode::Normal)?;
    let mut view = harness.mock.current()?;
    let mut scenarios = Vec::new();
    for kind in ["detached", "unchanged", "changed", "changed-with-waiter"] {
        let mut signal = Signal::default();
        let notify = Arc::new(Notify::new());
        if kind != "detached" {
            signal.attach(Arc::clone(&notify));
        }
        signal.observe(Some(view));
        let mut samples = Vec::new();
        let started = WallInstant::now();
        for _ in 0..128 {
            let tick = WallInstant::now();
            for _ in 0..4096 {
                if signal.attached() {
                    if kind != "unchanged" {
                        view.stamp.as_mut().ok_or("stamp")?.sequence += 1;
                    }
                    if kind == "changed-with-waiter" {
                        let notified = notify.notified();
                        tokio::pin!(notified);
                        notified.as_mut().enable();
                        signal.observe(Some(black_box(view)));
                    } else {
                        signal.observe(Some(black_box(view)));
                    }
                }
                black_box(&signal);
            }
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        scenarios.push(statistics(
            &format!("signal-{kind}-4096"),
            &samples,
            started.elapsed().as_secs_f64() * 1000.0,
            4096,
        ));
    }
    Ok(scenarios)
}

async fn waiting_scenarios() -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let mut scenarios = Vec::new();
    for scheduled in [false, true] {
        let mut h = Harness::new(Mode::Normal)?;
        let mut view = h.mock.current()?;
        let content = h.registry.admit(
            BoardWriteRequest {
                board_id: view.context.id,
                expected_revision: 0,
                operation_id: Uuid::new_v4(),
                command: BoardCommand::Rename {
                    name: "Held content".into(),
                },
            },
            WriteOrigin::Document,
        )?;
        let task = if scheduled {
            let task = h.start()?;
            h.observed(view).await?;
            Some(task)
        } else {
            None
        };
        let mut samples = Vec::new();
        let started = WallInstant::now();
        for _ in 0..128 {
            let tick = WallInstant::now();
            for _ in 0..256 {
                view.stamp.as_mut().ok_or("stamp")?.sequence += 1;
                h.mock.change(view)?;
                if !scheduled {
                    black_box(h.mock.snapshot().await);
                }
                h.observed(view).await?;
            }
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        let name = if scheduled {
            "producer-content-held-256"
        } else {
            "snapshot-control-256"
        };
        scenarios.push(statistics(
            name,
            &samples,
            started.elapsed().as_secs_f64() * 1000.0,
            256,
        ));
        assert_eq!(h.mock.captures.load(Ordering::Acquire), 0);
        assert_eq!(h.mock.writes.load(Ordering::Acquire), 0);
        if let Some(task) = task {
            task.abort();
            assert!(task.await.is_err());
        }
        drop(content);
    }
    Ok(scenarios)
}

async fn write_scenario() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut h = Harness::new(Mode::Normal)?;
    let mut view = View {
        dirty: false,
        ..h.mock.current()?
    };
    h.mock.change(view)?;
    let task = h.start()?;
    h.observed(view).await?;
    let mut samples = Vec::new();
    let started = WallInstant::now();
    for _ in 0..128 {
        view.stamp.as_mut().ok_or("stamp")?.sequence += 1;
        view.dirty = true;
        let tick = WallInstant::now();
        h.mock.change(view)?;
        h.next_write().await?;
        h.completion().await??;
        view.dirty = false;
        h.observed(view).await?;
        samples.push(tick.elapsed().as_secs_f64() * 1000.0);
    }
    let result = statistics(
        "producer-through-in-memory-commit-and-ack",
        &samples,
        started.elapsed().as_secs_f64() * 1000.0,
        1,
    );
    assert_eq!(h.mock.writes.load(Ordering::Acquire), 128);
    task.abort();
    assert!(task.await.is_err());
    Ok(result)
}

#[test]
#[ignore = "optimized producer measurements; explicit output and machine required"]
fn optimized_session_producer_report() -> TestResult {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_SESSION_PRODUCER_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let mut scenarios = signal_scenarios()?;
    scenarios.extend(runtime.block_on(waiting_scenarios())?);
    scenarios.push(runtime.block_on(write_scenario())?);
    let files = [
        "apps/desktop/src-tauri/src/board-session-producer.rs",
        "apps/desktop/src-tauri/src/board-session-producer-tests.rs",
        "apps/desktop/src-tauri/src/board-session-producer-bench.rs",
        "apps/desktop/src-tauri/src/board-session-outcome.rs",
        "apps/desktop/src-tauri/src/board-session-reservation.rs",
        "apps/desktop/src-tauri/src/board-session-write.rs",
        "apps/desktop/src-tauri/src/board-session-tracking.rs",
        "apps/desktop/src-tauri/src/board-write-registry.rs",
        "apps/desktop/src-tauri/src/native-admission.rs",
        "apps/desktop/src-tauri/src/viewport-session-automatic.rs",
        "apps/desktop/src-tauri/src/viewport_host/session.rs",
        "apps/desktop/src-tauri/src/viewport_host/board-gesture.rs",
        "apps/desktop/src-tauri/src/viewport-board-runtime.rs",
        "apps/desktop/src-tauri/Cargo.toml",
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
    let dirty = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&root)
        .output()?;
    if !git.status.success() || !dirty.status.success() {
        return Err("missing git provenance".into());
    }
    let report = serde_json::json!({"benchmark":"native-session-producer","releaseBuild":true,
        "gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":!dirty.stdout.is_empty(),"machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),
        "hostWorkloadsControlled":false,"existingBudgetChanged":false,"automaticRuntimeEnabled":false,
        "scenarios":scenarios,"scope":"Actual scalar Signal, generic producer and registry with a synthetic scalar backend; selection empty. Signal batches exclude host locking, rendering and input; waiting batches include mock mutex and observation channel; commit uses in-memory SQLite and a real owned blocking producer. Excludes native host/GPU, disk durability, IPC, window closure and wheel/pinch policy. No end-to-end native or performance-budget qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
