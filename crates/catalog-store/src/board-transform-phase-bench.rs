//! Explicit diagnostic producer; fixture work and catalogue calls are timed separately.
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use cpu_time::ThreadTime;
use rusqlite::params;
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{BoardCommand, BoardSelectionToken, CatalogStore, CatalogStoreConfig};

type BenchResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    wall_ms: f64,
    thread_cpu_ms: f64,
}

fn measure<T>(operation: impl FnOnce() -> BenchResult<T>) -> BenchResult<(T, Sample)> {
    let wall = Instant::now();
    let cpu = ThreadTime::try_now()?;
    let value = operation()?;
    let thread_cpu_ms = cpu.try_elapsed()?.as_secs_f64() * 1000.0;
    Ok((
        value,
        Sample {
            wall_ms: wall.elapsed().as_secs_f64() * 1000.0,
            thread_cpu_ms,
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    node_count: u32,
    sample_count: usize,
    warmup_count: usize,
    operation: String,
    storage: String,
    host_workloads_controlled: bool,
}

fn parameter(name: &str, default: &str) -> BenchResult<String> {
    match std::env::var(name) {
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => Ok(default.into()),
        Err(error) => Err(error.into()),
    }
}

impl Settings {
    fn load() -> BenchResult<Self> {
        let settings = Self {
            node_count: parameter("INFINITE_VIEWER_BOARD_PROBE_NODES", "50000")?.parse()?,
            sample_count: parameter("INFINITE_VIEWER_BOARD_PROBE_SAMPLES", "128")?.parse()?,
            warmup_count: parameter("INFINITE_VIEWER_BOARD_PROBE_WARMUP", "4")?.parse()?,
            operation: parameter("INFINITE_VIEWER_BOARD_PROBE_OPERATION", "scale")?,
            storage: parameter("INFINITE_VIEWER_BOARD_PROBE_STORAGE", "memory")?,
            host_workloads_controlled: parameter("INFINITE_VIEWER_BENCH_HOST_CONTROLLED", "false")?
                .parse()?,
        };
        if ![1, 1000, 10_000, 50_000].contains(&settings.node_count)
            || !(1..=512).contains(&settings.sample_count)
            || settings.warmup_count > 16
            || !["scale", "translate"].contains(&settings.operation.as_str())
            || !["memory", "temporary-file"].contains(&settings.storage.as_str())
        {
            return Err("invalid board phase probe settings".into());
        }
        Ok(settings)
    }

    fn command(&self) -> BoardCommand {
        if self.operation == "scale" {
            BoardCommand::ScaleSelection {
                selection: BoardSelectionToken::all(),
                anchor: [0.0, 0.0],
                factor: 1.0005,
            }
        } else {
            BoardCommand::TranslateSelection {
                selection: BoardSelectionToken::all(),
                delta: [0.125, 0.25],
            }
        }
    }
}

fn git_value(root: &Path, args: &[&str]) -> BenchResult<String> {
    let output = Command::new("git").args(args).current_dir(root).output()?;
    if !output.status.success() {
        return Err("unable to capture benchmark source provenance".into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().into())
}

fn clean_source(root: &Path) -> BenchResult<String> {
    let sha = git_value(root, &["rev-parse", "HEAD"])?;
    if sha.len() != 40
        || !sha.bytes().all(|b| b.is_ascii_hexdigit())
        || !git_value(root, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty()
    {
        return Err("board phase reports require a clean committed source tree".into());
    }
    Ok(sha)
}

fn output_path(root: &Path) -> BenchResult<PathBuf> {
    let path = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_PROBE_OUTPUT")?);
    if path.components().any(|part| matches!(part, Component::ParentDir)) || !path.is_absolute() {
        return Err("board phase output must be absolute and cannot traverse parents".into());
    }
    let artifacts = root.join("artifacts");
    std::fs::create_dir_all(&artifacts)?;
    if !path.starts_with(&artifacts) {
        return Err("board phase output must be below artifacts".into());
    }
    let parent = path.parent().ok_or("missing output parent")?;
    std::fs::create_dir_all(parent)?;
    if !parent.canonicalize()?.starts_with(artifacts.canonicalize()?) {
        return Err("board phase output escaped artifacts through a symlink".into());
    }
    Ok(path)
}

fn fixture_node_id(index: u32) -> Uuid {
    // Fixed, scattered keys make repeated reports comparable without private media or random seeds.
    Uuid::from_u128(u128::from(
        u64::from(index + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15),
    ))
}

fn populate(store: &mut CatalogStore, count: u32) -> BenchResult<Uuid> {
    let board = Uuid::from_u128(1);
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Synthetic phases".into(),
        },
        1,
    )?;
    let transaction = store.connection.transaction()?;
    {
        let mut insert = transaction.prepare(
            "INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,payload_json,updated_at) VALUES (?1,?2,'note',?3,20,100,100,?4,'{\"text\":\"Synthetic\"}',1)",
        )?;
        for index in 0..count {
            insert.execute(params![
                fixture_node_id(index),
                board,
                f64::from(index) * 120.0,
                index
            ])?;
        }
    }
    transaction.commit()?;
    Ok(board)
}

fn apply(store: &mut CatalogStore, board: Uuid, command: &BoardCommand) -> BenchResult<Sample> {
    let revision = store.board_document(board)?.revision;
    let operation = Uuid::new_v4();
    let ((), sample) = measure(|| {
        std::hint::black_box(store.apply_board_operation(board, revision, operation, command, 2)?);
        Ok(())
    })?;
    Ok(sample)
}

fn statistics(samples: &[f64]) -> BenchResult<Value> {
    if samples.is_empty() || samples.iter().any(|value| !value.is_finite() || *value < 0.0) {
        return Err("percentile input must contain finite nonnegative samples".into());
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    Ok(
        json!({ "p50Ms": percentile(50), "p95Ms": percentile(95), "p99Ms": percentile(99),
        "maxMs": sorted.last(), "sampleCount": sorted.len(), "quantileSampleCount": sorted.len(),
        "durationMs": samples.iter().sum::<f64>() }),
    )
}

fn collect(store: &mut CatalogStore, board: Uuid, settings: &Settings) -> BenchResult<Vec<Value>> {
    let commands = [settings.command(), BoardCommand::Undo, BoardCommand::Redo];
    let names = [settings.operation.as_str(), "undo", "redo"];
    let mut samples = [Vec::new(), Vec::new(), Vec::new()];
    for iteration in 0..settings.warmup_count + settings.sample_count {
        for (index, command) in commands.iter().enumerate() {
            let sample = apply(store, board, command)?;
            if iteration >= settings.warmup_count {
                samples[index].push(sample);
            }
        }
    }
    let mut scenarios = Vec::new();
    for (name, samples) in names.into_iter().zip(samples) {
        let mut scenario = statistics(&samples.iter().map(|sample| sample.wall_ms).collect::<Vec<_>>())?;
        scenario["name"] = json!(name);
        scenario["nodeCount"] = json!(settings.node_count);
        scenario["warmupCount"] = json!(settings.warmup_count);
        scenario["totalInvocationCount"] = json!(settings.warmup_count + settings.sample_count);
        scenario["threadCpu"] = statistics(
            &samples
                .iter()
                .map(|sample| sample.thread_cpu_ms)
                .collect::<Vec<_>>(),
        )?;
        scenario["samples"] = json!(samples);
        scenarios.push(scenario);
    }
    Ok(scenarios)
}

#[test]
#[ignore = "explicit optimized phase probe; clean commit, output and machine are required"]
fn optimized_board_transform_phase_report() -> BenchResult<()> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let sha = clean_source(&root)?;
    let settings = Settings::load()?;
    let output = output_path(&root)?;
    if output.exists() {
        return Err("refusing to replace an existing phase report".into());
    }
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if !(3..=120).contains(&machine.len())
        || !machine
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("machine must be a non-personal benchmark alias".into());
    }
    let total = Instant::now();
    let directory = tempfile::tempdir()?;
    let (mut store, open) = measure(|| {
        Ok(if settings.storage == "memory" {
            CatalogStore::open_in_memory(false)?
        } else {
            CatalogStore::open(&CatalogStoreConfig::local_default(
                directory.path().join("fixture.sqlite"),
            ))?
        })
    })?;
    let (board, fixture) = measure(|| populate(&mut store, settings.node_count))?;
    println!(
        "board probe fixture: wall {:.3} ms, thread CPU {:.3} ms",
        fixture.wall_ms, fixture.thread_cpu_ms
    );
    let scenarios = collect(&mut store, board, &settings)?;
    let retained_history_bytes: i64 = store.connection.query_row(
        "SELECT COALESCE(SUM(byte_count),0) FROM board_history WHERE board_id=?1",
        [board],
        |row| row.get(0),
    )?;
    assert!(retained_history_bytes <= 32 * 1024 * 1024);
    if clean_source(&root)? != sha {
        return Err("source changed while the probe ran".into());
    }
    let report = json!({ "schemaVersion": 1, "benchmark": "board-transform-phases", "releaseBuild": true,
        "gitSha": sha, "gitDirty": false, "machine": machine, "settings": settings,
        "profile": "board-transform-phase-probe", "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "hostWorkloadsControlled": settings.host_workloads_controlled,
        "diagnosticOnly": !settings.host_workloads_controlled || settings.sample_count < 100 || settings.warmup_count < 4,
        "budgetStatus": "not-evaluated",
        "generatedAtUnixMs": SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        "durationMs": total.elapsed().as_secs_f64() * 1000.0, "open": open, "fixture": fixture,
        "retainedHistoryBytes": retained_history_bytes, "scenarios": scenarios, "existingBudgetChanged": false,
        "scope": "Catalogue API including revision, receipt, exact geometry history, spatial triggers, pruning and transaction. Fixed synthetic keys; fixture and opening measured separately. Temporary-file mode uses the host temporary filesystem. Excludes IPC, native preview, GPU and frames. Thread CPU is diagnostic; wall-time budgets remain authoritative." });
    let mut file = OpenOptions::new().write(true).create_new(true).open(output)?;
    file.write_all(serde_json::to_string_pretty(&report)?.as_bytes())?;
    file.write_all(b"\n")?;
    Ok(())
}

#[test]
fn statistics_keep_tail_latency_and_reject_invalid_observations() -> BenchResult<()> {
    let values = [100.0, 2.0, 1.0, 3.0];
    let result = statistics(&values)?;
    assert_eq!(result["p50Ms"], 2.0);
    assert_eq!(result["p95Ms"], 100.0);
    assert_eq!(result["p99Ms"], 100.0);
    assert_eq!(result["maxMs"], 100.0);
    assert_eq!(result["durationMs"], 106.0);
    assert!(statistics(&[]).is_err());
    assert!(statistics(&[f64::NAN]).is_err());
    assert!(statistics(&[-1.0]).is_err());
    Ok(())
}

#[test]
fn phase_probe_exercises_exact_production_undo_and_retains_raw_samples() -> BenchResult<()> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = populate(&mut store, 1)?;
    let settings = Settings {
        node_count: 1,
        sample_count: 2,
        warmup_count: 1,
        operation: "scale".into(),
        storage: "memory".into(),
        host_workloads_controlled: false,
    };
    let scenarios = collect(&mut store, board, &settings)?;
    assert_eq!(scenarios.len(), 3);
    assert!(
        scenarios
            .iter()
            .all(|scenario| scenario["sampleCount"] == 2 && scenario["warmupCount"] == 1)
    );
    assert_eq!(
        scenarios[0]["samples"].as_array().ok_or("missing samples")?.len(),
        2
    );
    for _ in 0..3 {
        apply(&mut store, board, &BoardCommand::Undo)?;
    }
    let width: f64 = store.connection.query_row(
        "SELECT width FROM board_nodes WHERE id=?1",
        [fixture_node_id(0)],
        |row| row.get(0),
    )?;
    assert_eq!(width.to_bits(), 100.0_f64.to_bits());
    Ok(())
}
