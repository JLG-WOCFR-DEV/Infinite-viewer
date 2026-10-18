//! Optimized scalar/status costs only; excludes GPU, `WebView` transport and native interaction.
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
    let installation = Uuid::new_v4();
    let mut view = View {
        context: BoardContext {
            id: Uuid::new_v4(),
            revision: 0,
            scope_generation: 1,
        },
        installation,
        stamp: Some(CaptureStamp::initial(installation)),
        dirty: true,
        moving: false,
        stream_input: None,
    };
    let mut reports = Vec::new();
    for kind in ["detached", "automatic-only", "status-only", "both"] {
        let mut signal = Signal::default();
        let status = Arc::new(Notify::new());
        let automatic = Arc::new(Notify::new());
        if kind == "status-only" || kind == "both" {
            signal.attach_status(Arc::clone(&status));
        }
        if kind == "automatic-only" || kind == "both" {
            signal.attach(Arc::clone(&automatic));
        }
        signal.observe(Some(view));
        let mut samples = Vec::new();
        let started = WallInstant::now();
        for _ in 0..128 {
            let tick = WallInstant::now();
            for _ in 0..4096 {
                if signal.attached() {
                    view.stamp.as_mut().ok_or("stamp")?.sequence += 1;
                    signal.observe(Some(black_box(view)));
                }
                black_box(&signal);
            }
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        reports.push(statistics(
            &format!("dirty-frames-{kind}-4096"),
            &samples,
            started.elapsed().as_secs_f64() * 1000.0,
            4096,
        ));
    }
    Ok(reports)
}

fn read_scenario() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let registry = BoardWriteRegistry::default();
    let current = Current {
        board_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        modified: true,
    };
    let mut samples = Vec::new();
    let started = WallInstant::now();
    for _ in 0..128 {
        let tick = WallInstant::now();
        for _ in 0..512 {
            let snapshot = registry.session_status(Some(black_box(current)))?;
            black_box(serde_json::to_vec(&snapshot)?);
        }
        samples.push(tick.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(statistics(
        "unchanged-read-serialize-512",
        &samples,
        started.elapsed().as_secs_f64() * 1000.0,
        512,
    ))
}

async fn observer_scenario() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let registry = Arc::new(BoardWriteRegistry::default());
    let changed = Arc::new(Notify::new());
    let current = Current {
        board_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        modified: false,
    };
    let (reads, mut read_events) = mpsc::unbounded_channel();
    let (emitted, mut events) = mpsc::unbounded_channel();
    let mock = Arc::new(Mock {
        registry: Arc::clone(&registry),
        current: Mutex::new(Some(current)),
        changed: Arc::clone(&changed),
        reads,
        emitted,
        change_during_read: AtomicBool::new(false),
        fail: AtomicBool::new(false),
        fail_emit: AtomicBool::new(false),
    });
    let task = tokio::spawn(run(Arc::clone(&mock), registry, Arc::clone(&changed)));
    events.recv().await.ok_or("initial status")?;
    read_events.recv().await.ok_or("initial read")?;
    let mut samples = Vec::new();
    let started = WallInstant::now();
    for _ in 0..128 {
        let tick = WallInstant::now();
        for _ in 0..256 {
            {
                let mut current = mock.current.lock().map_err(|_| "current")?;
                let view = current.as_mut().ok_or("view")?;
                view.modified = !view.modified;
                drop(current);
            }
            changed.notify_waiters();
            let status = events.recv().await.ok_or("event")?.ok_or("status")?;
            black_box(serde_json::to_vec(&status)?);
            read_events.recv().await.ok_or("read")?;
        }
        samples.push(tick.elapsed().as_secs_f64() * 1000.0);
    }
    task.abort();
    assert!(task.await.is_err());
    Ok(statistics(
        "observer-dirty-edges-serialize-256",
        &samples,
        started.elapsed().as_secs_f64() * 1000.0,
        256,
    ))
}

#[test]
#[ignore = "optimized local benchmark; explicit output and machine provenance required"]
fn optimized_status_report() -> TestResult {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()?;
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_SESSION_STATUS_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if machine.trim().is_empty() || !output.starts_with(root.join("artifacts")) {
        return Err("invalid provenance".into());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let started = WallInstant::now();
    let mut scenarios = signal_scenarios()?;
    scenarios.push(read_scenario()?);
    scenarios.push(runtime.block_on(observer_scenario())?);
    let files = [
        "apps/desktop/src-tauri/src/board-session-status.rs",
        "apps/desktop/src-tauri/src/board-session-status-observer.rs",
        "apps/desktop/src-tauri/src/board-session-status-observer-tests.rs",
        "apps/desktop/src-tauri/src/board-session-status-bench.rs",
        "apps/desktop/src-tauri/src/board-session-producer.rs",
        "apps/desktop/src-tauri/src/board-session-outcome.rs",
        "apps/desktop/src-tauri/src/board-write-registry.rs",
        "apps/desktop/src-tauri/src/viewport-session-status.rs",
        "apps/desktop/src-tauri/src/viewport_host/session.rs",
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
    let report = serde_json::json!({"benchmark":"native-session-status","releaseBuild":true,
        "durationMs":started.elapsed().as_secs_f64()*1000.0,
        "gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":!dirty.stdout.is_empty(),"machine":machine,
        "sourceFiles":files,"sourceFingerprint":format!("{:x}",fingerprint.finalize()),
        "hostWorkloadsControlled":false,"existingBudgetChanged":false,"automaticRuntimeEnabled":false,
        "scenarios":scenarios,"scope":"Actual scalar Signal, registry semantic sequencer and generic observer with synthetic scalar host. Frame batches exclude locks and IPC. Read batches include registry locks, journal projection and JSON serialization. Observer batches add a synthetic host mutex, broadcast wake, scheduler and two mock channels, with no competing host. Excludes real host/GPU, Tauri event transport, native window/motion, disk and durability. No end-to-end native or performance-budget qualification."});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
