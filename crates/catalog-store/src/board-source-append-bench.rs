//! Opt-in test-only timing of the real append transaction. No observer is compiled in production.
use std::cell::RefCell;
use std::collections::BTreeMap;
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

use crate::{
    BoardCommand, BoardSourceSelection, BrowseClassificationFilter, BrowseSort, CatalogStore,
    CatalogStoreConfig, RootRecord,
};

type BenchResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy)]
pub enum Phase {
    Preflight,
    Capacity,
    Resolution,
    Placement,
    Write,
    History,
    Receipt,
    Commit,
    Return,
}
const PHASE_NAMES: [&str; 9] = [
    "preflight",
    "capacity",
    "resolution",
    "placement",
    "write",
    "history",
    "receipt",
    "commit",
    "return",
];

struct Recording {
    phase: Phase,
    tick: Instant,
    milliseconds: [f64; 9],
    entries: [usize; 9],
}
thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

/// This is called only under cfg(test), including when the observer is disabled.
/// Every transition reads a clock; placement's tiny per-node work includes that overhead.
pub fn mark(phase: Phase) {
    RECORDING.with_borrow_mut(|recording| {
        if let Some(recording) = recording {
            let now = Instant::now();
            let accumulated = &mut recording.milliseconds[recording.phase as usize];
            *accumulated = now
                .duration_since(recording.tick)
                .as_secs_f64()
                .mul_add(1000.0, *accumulated);
            recording.tick = now;
            recording.phase = phase;
            recording.entries[phase as usize] += 1;
        }
    });
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PhaseSample {
    wall_ms: f64,
    entries: usize,
}
type Trace = BTreeMap<&'static str, PhaseSample>;
struct Capture {
    active: bool,
}
impl Capture {
    fn start() -> BenchResult<Self> {
        RECORDING.with_borrow_mut(|recording| {
            if recording.is_some() {
                return Err("nested phase capture is unsupported".into());
            }
            let mut entries = [0; 9];
            entries[0] = 1;
            *recording = Some(Recording {
                phase: Phase::Preflight,
                tick: Instant::now(),
                milliseconds: [0.0; 9],
                entries,
            });
            Ok(Self { active: true })
        })
    }
    fn finish(mut self) -> BenchResult<Trace> {
        let trace = RECORDING.with_borrow_mut(|recording| {
            let mut recording = recording.take().ok_or("missing phase capture")?;
            let accumulated = &mut recording.milliseconds[recording.phase as usize];
            *accumulated = recording
                .tick
                .elapsed()
                .as_secs_f64()
                .mul_add(1000.0, *accumulated);
            Ok(PHASE_NAMES
                .into_iter()
                .enumerate()
                .map(|(index, name)| {
                    (
                        name,
                        PhaseSample {
                            wall_ms: recording.milliseconds[index],
                            entries: recording.entries[index],
                        },
                    )
                })
                .collect())
        });
        self.active = false;
        trace
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        if self.active {
            RECORDING.with_borrow_mut(|recording| *recording = None);
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    wall_ms: f64,
    thread_cpu_ms: f64,
    phases: Option<Trace>,
}
fn measure<T>(operation: impl FnOnce() -> BenchResult<T>) -> BenchResult<(T, Sample)> {
    let tick = Instant::now();
    let cpu = ThreadTime::try_now()?;
    let value = operation()?;
    let thread_cpu_ms = cpu.try_elapsed()?.as_secs_f64() * 1000.0;
    Ok((
        value,
        Sample {
            wall_ms: tick.elapsed().as_secs_f64() * 1000.0,
            thread_cpu_ms,
            phases: None,
        },
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    count: u32,
    samples: usize,
    warmup: usize,
    source: String,
    storage: String,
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
            count: parameter("INFINITE_VIEWER_APPEND_COUNT", "50000")?.parse()?,
            samples: parameter("INFINITE_VIEWER_APPEND_SAMPLES", "6")?.parse()?,
            warmup: parameter("INFINITE_VIEWER_APPEND_WARMUP", "4")?.parse()?,
            source: parameter("INFINITE_VIEWER_APPEND_SOURCE", "library")?,
            storage: parameter("INFINITE_VIEWER_APPEND_STORAGE", "temporary-file")?,
        };
        if ![300, 5001, 50_000].contains(&settings.count)
            || !(1..=256).contains(&settings.samples)
            || settings.warmup > 16
            || !["library", "query"].contains(&settings.source.as_str())
            || !["memory", "temporary-file"].contains(&settings.storage.as_str())
        {
            return Err("invalid complete append probe settings".into());
        }
        Ok(settings)
    }
}

fn seed(
    store: &mut CatalogStore,
    directory: &Path,
    settings: &Settings,
) -> BenchResult<(BoardCommand, Vec<Uuid>)> {
    let roots = [Uuid::from_u128(1), Uuid::from_u128(2)];
    let query = settings.source == "query";
    let tx = store.connection.unchecked_transaction()?;
    for (index, id) in roots.iter().enumerate().take(if query { 2 } else { 1 }) {
        store.upsert_root(&RootRecord {
            id: *id,
            path: directory.join(format!("source-{index}")),
            volume_id: None,
            created_at: 1,
        })?;
    }
    let mut locations = Vec::new();
    {
        let mut asset = tx.prepare("INSERT INTO assets(id,media_type,width,height,created_at,updated_at) VALUES (?1,'image/png',?2,?3,1,1)")?;
        let mut location = tx.prepare("INSERT INTO asset_locations(location_id,asset_id,root_id,relative_path,relative_path_key,relative_path_display,path_key_verified,byte_size,modified_at,last_seen_at,asset_id_search) VALUES (?1,?2,?3,?4,?5,?4,1,100,1,1,?6)")?;
        for index in 0..settings.count {
            let asset_id = Uuid::from_u128(100 + u128::from(index) * 2);
            let location_id = Uuid::from_u128(101 + u128::from(index) * 2);
            let path = format!("image-{index:06}.png");
            let key = atlas_native_path_key::NativePathKey::from_relative_path(Path::new(&path))?;
            asset.execute(params![asset_id, 400 + index % 700, 200 + index % 500])?;
            location.execute(params![
                location_id,
                asset_id,
                roots[usize::from(query && index % 2 == 1)],
                path,
                key.as_blob(),
                asset_id.to_string()
            ])?;
            locations.push(location_id);
        }
    }
    tx.commit()?;
    let source = if query {
        store.choose_sources(
            &[
                (roots[0], "Synthetic first".into()),
                (roots[1], "Synthetic second".into()),
            ],
            1,
        )?;
        let query = store.create_source_query(&roots, 1)?;
        let mut layout = store.source_query_layout(
            query.query_id,
            query.revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
        )?;
        layout.items.reverse();
        locations = layout.items.iter().map(|item| item.asset.location_key).collect();
        BoardSourceSelection::Query {
            query_id: query.query_id,
            expected_revision: query.revision,
            filter: BrowseClassificationFilter::default(),
            sort: BrowseSort::default(),
            item_ids: layout.items.iter().map(|item| item.item_id).collect(),
        }
    } else {
        locations.reverse();
        BoardSourceSelection::Library {
            root_id: roots[0],
            location_ids: locations.clone(),
        }
    };
    Ok((BoardCommand::AppendSourceSelection { source }, locations))
}

fn apply(
    store: &mut CatalogStore,
    board: Uuid,
    revision: u64,
    command: &BoardCommand,
    observe: bool,
) -> BenchResult<Sample> {
    let operation = Uuid::new_v4();
    let (trace, mut sample) = measure(|| {
        let capture = observe.then(Capture::start).transpose()?;
        let receipt = store.apply_board_operation(board, revision, operation, command, 2)?;
        let trace = capture.map(Capture::finish).transpose()?;
        assert!(!receipt.replayed);
        assert_eq!(receipt.committed_revision, revision + 1);
        Ok(trace)
    })?;
    sample.phases = trace;
    Ok(sample)
}

type NodeState = (Uuid, Uuid, [f64; 4]);
fn nodes(store: &CatalogStore, board: Uuid) -> BenchResult<Vec<NodeState>> {
    let mut statement = store.connection.prepare("SELECT id,location_id,x,y,width,height FROM board_nodes WHERE board_id=?1 AND present=1 ORDER BY z_order,id")?;
    Ok(statement
        .query_map([board], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                [row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?],
            ))
        })?
        .collect::<Result<_, _>>()?)
}

fn statistics(values: &[f64]) -> BenchResult<Value> {
    if values.is_empty() || values.iter().any(|value| !value.is_finite() || *value < 0.0) {
        return Err("invalid timing samples".into());
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |q: usize| sorted[(sorted.len() * q).div_ceil(100).saturating_sub(1)];
    Ok(
        json!({"p50Ms": percentile(50), "p95Ms": percentile(95), "p99Ms": percentile(99), "maxMs": sorted.last(),
        "sampleCount": sorted.len(), "quantileSampleCount": sorted.len(), "durationMs": values.iter().sum::<f64>()}),
    )
}

struct Fixture {
    // Close SQLite before removing its directory, including when an assertion unwinds.
    store: CatalogStore,
    directory: tempfile::TempDir,
    command: BoardCommand,
    expected: Vec<Uuid>,
    open: Sample,
    seed: Sample,
}
impl Fixture {
    fn new(parent: &Path, settings: &Settings) -> BenchResult<Self> {
        let directory = tempfile::tempdir_in(parent)?;
        let (mut store, open) = measure(|| {
            Ok(if settings.storage == "memory" {
                CatalogStore::open_in_memory(false)?
            } else {
                CatalogStore::open(&CatalogStoreConfig::local_default(
                    directory.path().join("catalog.sqlite"),
                ))?
            })
        })?;
        let ((command, expected), seed) = measure(|| seed(&mut store, directory.path(), settings))?;
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM board_nodes", [], |row| row.get::<_, i64>(0))?,
            0
        );
        Ok(Self {
            store,
            directory,
            command,
            expected,
            open,
            seed,
        })
    }
    fn finish(self) -> BenchResult<Value> {
        let Self {
            store,
            directory,
            open,
            seed,
            ..
        } = self;
        let ((), cleanup) = measure(|| {
            drop(store);
            directory.close()?;
            Ok(())
        })?;
        Ok(json!({"open": open, "seed": seed, "cleanup": cleanup}))
    }
}

fn collect(
    settings: &Settings,
    mut create_fixture: impl FnMut() -> BenchResult<Fixture>,
) -> BenchResult<(Vec<Value>, Vec<Value>)> {
    let mut groups: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    let mut fixtures = Vec::new();
    for iteration in 0..settings.warmup + settings.samples {
        // Alternate capture order to reduce systematic warming bias. No automatic retries.
        for observe in [iteration % 2 == 0, iteration % 2 != 0] {
            let mut fixture = create_fixture()?;
            let store = &mut fixture.store;
            let board = Uuid::new_v4();
            store.apply_board_operation(
                board,
                0,
                Uuid::new_v4(),
                &BoardCommand::CreateDocument {
                    name: "Synthetic append phases".into(),
                },
                1,
            )?;
            let append = apply(store, board, 0, &fixture.command, observe)?;
            let original = nodes(store, board)?;
            assert_eq!(
                original.iter().map(|node| node.1).collect::<Vec<_>>(),
                fixture.expected
            );
            let undo = apply(store, board, 1, &BoardCommand::Undo, observe)?;
            assert!(nodes(store, board)?.is_empty());
            let redo = apply(store, board, 2, &BoardCommand::Redo, observe)?;
            assert_eq!(nodes(store, board)?, original);
            let history = store.board_history_status(board)?;
            assert_eq!((history.undo_count, history.redo_count), (1, 0));
            if iteration >= settings.warmup {
                for (operation, sample) in [("append", append), ("undo", undo), ("redo", redo)] {
                    groups
                        .entry(format!(
                            "{}-{operation}",
                            if observe {
                                "instrumented"
                            } else {
                                "observer-disabled"
                            }
                        ))
                        .or_default()
                        .push(sample);
                }
            }
            store.quick_check()?;
            // Drop the whole synthetic catalogue. SQL cascades are not part of this benchmark.
            let mut setup = fixture.finish()?;
            setup["warmup"] = json!(iteration < settings.warmup);
            setup["observerEnabled"] = json!(observe);
            fixtures.push(setup);
        }
    }
    let mut scenarios = Vec::new();
    for (name, samples) in groups {
        let mut scenario = statistics(&samples.iter().map(|sample| sample.wall_ms).collect::<Vec<_>>())?;
        scenario["name"] = json!(name);
        scenario["warmupCount"] = json!(settings.warmup);
        scenario["totalInvocationCount"] = json!(settings.samples + settings.warmup);
        scenario["nodeCount"] = json!(settings.count);
        scenario["threadCpu"] = statistics(
            &samples
                .iter()
                .map(|sample| sample.thread_cpu_ms)
                .collect::<Vec<_>>(),
        )?;
        let mut phases = BTreeMap::new();
        for phase in PHASE_NAMES {
            let values = samples
                .iter()
                .filter_map(|sample| sample.phases.as_ref().map(|trace| trace[phase].wall_ms))
                .collect::<Vec<_>>();
            if !values.is_empty() {
                phases.insert(phase, statistics(&values)?);
            }
        }
        scenario["phases"] = json!(phases);
        scenario["samples"] = json!(samples);
        scenarios.push(scenario);
    }
    Ok((scenarios, fixtures))
}

fn git(root: &Path, arguments: &[&str]) -> BenchResult<String> {
    let output = Command::new("git").args(arguments).current_dir(root).output()?;
    if !output.status.success() {
        return Err("source provenance unavailable".into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().into())
}
fn clean_source(root: &Path) -> BenchResult<String> {
    let sha = git(root, &["rev-parse", "HEAD"])?;
    if sha.len() != 40
        || !sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !git(root, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty()
    {
        return Err("probe requires a clean committed source tree".into());
    }
    Ok(sha)
}
fn output_path(root: &Path) -> BenchResult<PathBuf> {
    let path = PathBuf::from(std::env::var("INFINITE_VIEWER_APPEND_OUTPUT")?);
    if !path.is_absolute()
        || path.components().any(|part| matches!(part, Component::ParentDir))
        || !path.starts_with(root.join("artifacts"))
    {
        return Err("output must be absolute below artifacts without parent traversal".into());
    }
    let parent = path.parent().ok_or("missing output parent")?;
    std::fs::create_dir_all(parent)?;
    if !parent
        .canonicalize()?
        .starts_with(root.join("artifacts").canonicalize()?)
        || path.exists()
    {
        return Err("output exists or escaped artifacts".into());
    }
    Ok(path)
}

#[test]
#[ignore = "explicit optimized append probe; clean source, output and machine required"]
fn optimized_complete_append_phase_report() -> BenchResult<()> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let sha = clean_source(&root)?;
    let settings = Settings::load()?;
    let output = output_path(&root)?;
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    if !(3..=120).contains(&machine.len())
        || !machine
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return Err("machine must be a non-personal benchmark alias".into());
    }
    let started = Instant::now();
    let directory = tempfile::tempdir()?;
    let (scenarios, fixtures) = collect(&settings, || Fixture::new(directory.path(), &settings))?;
    if clean_source(&root)? != sha {
        return Err("source changed during probe".into());
    }
    let report = json!({"schemaVersion": 2, "benchmark": "complete-source-append-phases", "profile": "catalogue-append-fresh-fixture-diagnostic",
        "releaseBuild": true, "gitSha": sha, "gitDirty": false, "machine": machine,
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "settings": settings,
        "generatedAtUnixMs": SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        "durationMs": started.elapsed().as_secs_f64() * 1000.0, "fixtures": fixtures, "scenarios": scenarios,
        "diagnosticOnly": true, "hostWorkloadsControlled": false, "existingBudgetChanged": false, "budgetStatus": "not-evaluated",
        "scope": "Actual catalogue API including validation, immediate transaction, resolution, placement, source evidence, spatial triggers, presence history, receipt and commit. Fresh seeded catalogue and empty document per observer mode and iteration; opening, seeding, correctness assertions, database close and directory removal excluded from operation timings. Setup and cleanup samples are separate. Warmup heats process and OS caches; every SQLite connection is new. Query fixture spans two roots. No source images are created or decoded. Excludes IPC, GPU, installed application and end-to-end latency.",
        "measurementOverhead": "Instrumented phases partition clock-to-clock intervals on the calling thread; each placement and write transition reads Instant. Small phases include observer overhead. Observer-disabled samples retain test-only inactive TLS checks but no per-phase clock reads. Both modes execute the same application functions; production excludes all observer calls. Order alternates; raw observations are retained. Do not subtract percentile values to estimate overhead.",
        "phaseScope": {"preflight": "Validation, JSON request hash, transaction acquisition, receipt lookup and revision fence", "capacity": "Retained node capacity and order checks", "resolution": "Complete ordered source resolution including temporary request tables", "placement": "Initial spatial extent and per-item rectangle calculation", "write": "Prepared SQL, UUID generation, insertion, spatial triggers and source evidence", "history": "Presence serialization, history write/pruning; Undo/Redo includes presence replay and spatial triggers", "receipt": "Revision, receipt and receipt pruning", "commit": "SQLite commit", "return": "Post-commit hook and API return"}});
    let mut file = OpenOptions::new().write(true).create_new(true).open(output)?;
    file.write_all(serde_json::to_string_pretty(&report)?.as_bytes())?;
    file.write_all(b"\n")?;
    Ok(())
}

#[test]
fn phase_capture_cleans_up_on_failure_and_rejects_nesting() -> BenchResult<()> {
    let capture = Capture::start()?;
    assert!(Capture::start().is_err());
    mark(Phase::Resolution);
    mark(Phase::Placement);
    let trace = capture.finish()?;
    assert_eq!(trace["preflight"].entries, 1);
    assert_eq!(trace["resolution"].entries, 1);
    assert_eq!(trace["write"].entries, 0);
    assert!(
        trace
            .values()
            .all(|phase| phase.wall_ms.is_finite() && phase.wall_ms >= 0.0)
    );
    let failed: BenchResult<()> = (|| {
        let _capture = Capture::start()?;
        Err("injected failure".into())
    })();
    assert!(failed.is_err());
    drop(Capture::start()?);
    Ok(())
}

#[test]
fn probe_keeps_raw_samples_and_exact_replay_for_both_source_kinds() -> BenchResult<()> {
    let directory = tempfile::tempdir()?;
    for (source, storage) in [
        ("library", "memory"),
        ("query", "memory"),
        ("library", "temporary-file"),
        ("query", "temporary-file"),
    ] {
        let settings = Settings {
            count: 3,
            samples: 2,
            warmup: 1,
            source: source.into(),
            storage: storage.into(),
        };
        let mut fixture_paths = Vec::new();
        let (scenarios, fixtures) = collect(&settings, || {
            let fixture = Fixture::new(directory.path(), &settings)?;
            // A regression to per-row cascade cleanup must fail even on a three-node fixture.
            fixture.store.connection.execute_batch("CREATE TEMP TRIGGER reject_bench_row_cleanup BEFORE DELETE ON boards BEGIN SELECT RAISE(ABORT, 'fixture cleanup must close the database'); END")?;
            fixture_paths.push(fixture.directory.path().to_path_buf());
            Ok(fixture)
        })?;
        assert_eq!(fixtures.len(), 6);
        assert_eq!(fixture_paths.len(), 6);
        assert!(fixture_paths.iter().all(|path| !path.exists()));
        assert_eq!(
            fixtures
                .iter()
                .filter(|fixture| fixture["warmup"] == true)
                .count(),
            2
        );
        assert_eq!(scenarios.len(), 6);
        for scenario in scenarios {
            assert_eq!(scenario["sampleCount"], 2);
            assert_eq!(scenario["totalInvocationCount"], 3);
            let samples = scenario["samples"].as_array().ok_or("missing raw samples")?;
            assert_eq!(samples.len(), 2);
            if scenario["name"] == "instrumented-append" {
                for sample in samples {
                    assert_eq!(sample["phases"]["placement"]["entries"], 4);
                    assert_eq!(sample["phases"]["write"]["entries"], 4);
                    assert_eq!(sample["phases"]["resolution"]["entries"], 1);
                    assert_eq!(sample["phases"]["history"]["entries"], 1);
                    assert_eq!(sample["phases"]["commit"]["entries"], 1);
                    let phase_total = PHASE_NAMES
                        .iter()
                        .map(|name| {
                            sample["phases"][name]["wallMs"]
                                .as_f64()
                                .ok_or("missing phase time")
                        })
                        .collect::<Result<Vec<_>, _>>()?
                        .iter()
                        .sum::<f64>();
                    assert!(phase_total <= sample["wallMs"].as_f64().ok_or("missing total time")?);
                }
            }
        }
    }
    let summary = statistics(&[1.0, 3.0, 2.0, 100.0])?;
    assert_eq!(summary["p50Ms"], 2.0);
    assert_eq!(summary["p99Ms"], 100.0);
    assert_eq!(summary["durationMs"], 106.0);
    assert!(statistics(&[]).is_err());
    assert!(statistics(&[f64::NAN]).is_err());
    assert!(statistics(&[-1.0]).is_err());
    Ok(())
}
