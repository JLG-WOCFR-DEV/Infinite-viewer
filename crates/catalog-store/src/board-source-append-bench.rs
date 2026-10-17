//! Opt-in test-only timing of the real append transaction. No observer is compiled in production.
#[path = "board-append-reopen-probe.rs"]
mod reopen_probe;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::board_append_sql_probe::{
    AppendSqlWork, CacheMode, CachePolicy, SqliteSettings, StatementWork, resident_bytes,
};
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

#[derive(Clone, Copy, PartialEq, Eq)]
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

#[derive(Clone, Copy)]
pub enum WritePhase {
    Setup,
    Identity,
    NodeInsert,
    SourceEvidence,
    CollectIds,
}
const WRITE_PHASE_NAMES: [&str; 5] = [
    "setup",
    "identity",
    "node-insert",
    "source-evidence",
    "collect-ids",
];

struct Recording {
    phase: Phase,
    write_phase: Option<WritePhase>,
    tick: Instant,
    milliseconds: [f64; 9],
    entries: [usize; 9],
    write_milliseconds: [f64; 5],
    write_entries: [usize; 5],
    sql_work: Option<AppendSqlWork>,
}
impl Recording {
    fn accumulate(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.tick).as_secs_f64() * 1000.0;
        self.milliseconds[self.phase as usize] += elapsed;
        if let Some(phase) = self.write_phase {
            self.write_milliseconds[phase as usize] += elapsed;
        }
        self.tick = now;
    }
}
thread_local! {
    static RECORDING: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

/// Test-only transitions partition one calling-thread clock, including observer overhead.
/// The nested write counters use the same intervals as their parent, never an extra clock read.
pub fn mark(phase: Phase) {
    RECORDING.with_borrow_mut(|recording| {
        if let Some(recording) = recording {
            recording.accumulate(Instant::now());
            recording.phase = phase;
            recording.write_phase = None;
            recording.entries[phase as usize] += 1;
        }
    });
}
pub fn mark_write(phase: WritePhase) {
    RECORDING.with_borrow_mut(|recording| {
        if let Some(recording) = recording {
            recording.accumulate(Instant::now());
            if recording.phase != Phase::Write {
                recording.entries[Phase::Write as usize] += 1;
            }
            recording.phase = Phase::Write;
            recording.write_phase = Some(phase);
            recording.write_entries[phase as usize] += 1;
        }
    });
}

pub fn record_sql_work(node: &rusqlite::Statement<'_>, evidence: &rusqlite::Statement<'_>) {
    RECORDING.with_borrow_mut(|recording| {
        if let Some(recording) = recording {
            recording.sql_work = Some(AppendSqlWork {
                node_insert: StatementWork::read(node),
                source_evidence: StatementWork::read(evidence),
            });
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
struct Captured {
    phases: Trace,
    write_phases: Trace,
    sql_work: Option<AppendSqlWork>,
}
fn phase_trace<const N: usize>(
    names: [&'static str; N],
    milliseconds: [f64; N],
    entries: [usize; N],
) -> Trace {
    names
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            (
                name,
                PhaseSample {
                    wall_ms: milliseconds[index],
                    entries: entries[index],
                },
            )
        })
        .collect()
}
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
                write_phase: None,
                tick: Instant::now(),
                milliseconds: [0.0; 9],
                entries,
                write_milliseconds: [0.0; 5],
                write_entries: [0; 5],
                sql_work: None,
            });
            Ok(Self { active: true })
        })
    }
    fn finish(mut self) -> BenchResult<Captured> {
        let trace = RECORDING.with_borrow_mut(|recording| {
            let mut recording = recording.take().ok_or("missing phase capture")?;
            recording.accumulate(Instant::now());
            Ok(Captured {
                phases: phase_trace(PHASE_NAMES, recording.milliseconds, recording.entries),
                write_phases: phase_trace(
                    WRITE_PHASE_NAMES,
                    recording.write_milliseconds,
                    recording.write_entries,
                ),
                sql_work: recording.sql_work,
            })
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
    write_phases: Option<Trace>,
    sql_work: Option<AppendSqlWork>,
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
            write_phases: None,
            sql_work: None,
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
    cache_mode: CacheMode,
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
            cache_mode: parameter("INFINITE_VIEWER_APPEND_CACHE", "default")?.parse()?,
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
    if let Some(trace) = trace {
        sample.phases = Some(trace.phases);
        sample.write_phases = Some(trace.write_phases);
        sample.sql_work = trace.sql_work;
    }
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
    sqlite: SqliteSettings,
}
impl Fixture {
    fn new(parent: &Path, settings: &Settings, policy: CachePolicy) -> BenchResult<Self> {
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
        policy.configure(&store.connection)?;
        let sqlite = SqliteSettings::read(&store.connection)?;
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
            sqlite,
        })
    }
    fn finish(self) -> BenchResult<Value> {
        let Self {
            store,
            directory,
            open,
            seed,
            sqlite,
            ..
        } = self;
        let ((), cleanup) = measure(|| {
            drop(store);
            directory.close()?;
            Ok(())
        })?;
        Ok(json!({"open": open, "seed": seed, "cleanup": cleanup, "sqlite": sqlite}))
    }
}

fn collect(
    settings: &Settings,
    mut create_fixture: impl FnMut(CachePolicy) -> BenchResult<Fixture>,
) -> BenchResult<(Vec<Value>, Vec<Value>)> {
    let mut groups: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    let mut fixtures = Vec::new();
    for iteration in 0..settings.warmup + settings.samples {
        // Alternate capture order to reduce systematic warming bias. No automatic retries.
        for (policy, observe) in settings.cache_mode.cases(iteration) {
            let mut fixture = create_fixture(policy)?;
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
            let rss_before_append = resident_bytes();
            let append = apply(store, board, 0, &fixture.command, observe)?;
            let rss_after_append = resident_bytes();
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
                            "{}-{}-{operation}",
                            policy.label(),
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
            setup["cachePolicy"] = json!(policy.label());
            setup["iteration"] = json!(iteration);
            setup["rssBeforeAppendBytes"] = json!(rss_before_append);
            setup["rssAfterAppendBytes"] = json!(rss_after_append);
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
        let mut write_phases = BTreeMap::new();
        for phase in WRITE_PHASE_NAMES {
            let values = samples
                .iter()
                .filter_map(|sample| sample.write_phases.as_ref().map(|trace| trace[phase].wall_ms))
                .collect::<Vec<_>>();
            if !values.is_empty() {
                write_phases.insert(phase, statistics(&values)?);
            }
        }
        scenario["writePhases"] = json!(write_phases);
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
    let (scenarios, fixtures) = collect(&settings, |policy| {
        Fixture::new(directory.path(), &settings, policy)
    })?;
    if clean_source(&root)? != sha {
        return Err("source changed during probe".into());
    }
    let report = json!({"schemaVersion": 5, "benchmark": "complete-source-append-phases", "profile": "catalogue-append-sql-cache-diagnostic",
        "releaseBuild": true, "gitSha": sha, "gitDirty": false, "machine": machine,
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "settings": settings,
        "generatedAtUnixMs": SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        "durationMs": started.elapsed().as_secs_f64() * 1000.0, "fixtures": fixtures, "scenarios": scenarios,
        "diagnosticOnly": true, "hostWorkloadsControlled": false, "existingBudgetChanged": false, "budgetStatus": "not-evaluated",
        "scope": "Actual catalogue API including validation, immediate transaction, resolution, placement, source evidence, spatial triggers, presence history, receipt and commit. Fresh seeded catalogue and empty document per observer mode and iteration; opening, seeding, correctness assertions, database close and directory removal excluded from operation timings. Setup and cleanup samples are separate. Warmup heats process and OS caches; every SQLite connection is new. Query fixture spans two roots. No source images are created or decoded. Excludes IPC, GPU, installed application and end-to-end latency.",
        "measurementOverhead": "Instrumented phases partition clock-to-clock intervals on the calling thread; each placement, write and nested-write transition reads Instant. The five nested write counters partition the parent write duration using the same clock intervals; they are not additional work or additive to the parent. Additional transitions change observer overhead compared with schema 2. Small phases include observer overhead. Observer-disabled samples retain test-only inactive TLS checks but no per-phase clock reads. Both modes execute the same application functions; production excludes all observer calls. Order alternates; raw observations are retained. Do not subtract percentile values to estimate overhead.",
        "sqlWorkScope": "Safe prepared-statement counters on observed appends only. VM steps include SQLite statement execution; virtual-table internals are not a wall-time attribution. Negative counters indicate overflow and invalidate counter analysis. Statement memory is not connection page-cache memory.",
        "cacheExperimentScope": "Only cache_size changes after catalogue opening/migration and before synthetic seeding; default mode leaves it unchanged. Compare mode alternates cache-policy and observer order per iteration, preserving all transaction, integrity, spatial, history and receipt logic. Effective PRAGMAs are recorded per fixture.",
        "memoryScope": "Current process RSS snapshots before and after append, outside operation timing, on macOS/Linux; null elsewhere/unavailable. Not a peak, sustained plateau or SQLite-only allocation. Allocator retention across fixtures limits attribution; fresh-process checks are needed before adopting a production memory policy.",
        "writePhaseScope": {"setup": "Prepared SQL and result allocation", "identity": "UUID generation and ordinal calculation", "node-insert": "Node insertion including synchronous bounds, spatial indexes and RTree triggers; does not isolate the RTree", "source-evidence": "Source metadata lookup and recovery-evidence insertion", "collect-ids": "Collect returned occurrence identities and loop/destructor overhead until the next phase"},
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
    let trace = capture.finish()?.phases;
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
            cache_mode: CacheMode::Default,
        };
        let mut fixture_paths = Vec::new();
        let (scenarios, fixtures) = collect(&settings, |policy| {
            let fixture = Fixture::new(directory.path(), &settings, policy)?;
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
            if scenario["name"]
                .as_str()
                .is_some_and(|name| name.contains("observer-disabled"))
            {
                assert!(
                    samples
                        .iter()
                        .all(|sample| sample["writePhases"].is_null() && sample["sqlWork"].is_null())
                );
            }
            if scenario["name"] == "default-instrumented-append" {
                for sample in samples {
                    assert_eq!(sample["sqlWork"]["sourceEvidence"]["runs"], 1);
                    assert!(
                        sample["sqlWork"]["nodeInsert"]["runs"]
                            .as_i64()
                            .is_some_and(|value| value >= 3)
                    );
                    assert!(
                        sample["sqlWork"]["nodeInsert"]["vmSteps"]
                            .as_i64()
                            .is_some_and(|value| value > 0)
                    );
                    assert_eq!(sample["phases"]["placement"]["entries"], 4);
                    assert_eq!(sample["phases"]["write"]["entries"], 4);
                    assert_eq!(sample["writePhases"]["setup"]["entries"], 1);
                    for phase in &WRITE_PHASE_NAMES[1..] {
                        let expected = if *phase == "source-evidence" { 1 } else { 3 };
                        assert_eq!(sample["writePhases"][phase]["entries"], expected);
                    }
                    let write_total = WRITE_PHASE_NAMES
                        .iter()
                        .map(|name| {
                            sample["writePhases"][name]["wallMs"]
                                .as_f64()
                                .ok_or("missing write time")
                        })
                        .collect::<Result<Vec<_>, _>>()?
                        .iter()
                        .sum::<f64>();
                    let write_parent = sample["phases"]["write"]["wallMs"]
                        .as_f64()
                        .ok_or("missing parent write time")?;
                    assert!((write_total - write_parent).abs() <= 1e-9 * write_parent.max(1.0));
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

#[test]
fn cache_comparison_runs_both_policies_with_exact_replay() -> BenchResult<()> {
    let directory = tempfile::tempdir()?;
    for source in ["library", "query"] {
        let settings = Settings {
            count: 3,
            samples: 2,
            warmup: 1,
            source: source.into(),
            storage: "temporary-file".into(),
            cache_mode: CacheMode::Compare,
        };
        let (scenarios, fixtures) = collect(&settings, |policy| {
            Fixture::new(directory.path(), &settings, policy)
        })?;
        assert_eq!(scenarios.len(), 12);
        assert_eq!(fixtures.len(), 12);
        let policies = fixtures
            .iter()
            .map(|fixture| fixture["cachePolicy"].as_str().ok_or("missing policy"))
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(
            policies,
            [
                "default", "default", "64mib", "64mib", "64mib", "64mib", "default", "default", "default",
                "default", "64mib", "64mib"
            ]
        );
        let baseline = &fixtures[0]["sqlite"];
        for fixture in &fixtures {
            assert_eq!(fixture["sqlite"]["journalMode"], "wal");
            assert_eq!(fixture["sqlite"]["synchronous"], baseline["synchronous"]);
            assert_eq!(fixture["sqlite"]["tempStore"], baseline["tempStore"]);
            assert_eq!(fixture["sqlite"]["pageSizeBytes"], baseline["pageSizeBytes"]);
            if fixture["cachePolicy"] == "64mib" {
                assert_eq!(fixture["sqlite"]["cacheSizePragma"], -65_536);
            } else {
                assert_eq!(fixture["sqlite"], *baseline);
            }
            assert_eq!(fixture["warmup"], fixture["iteration"] == 0);
        }
        for scenario in scenarios {
            assert_eq!(scenario["sampleCount"], 2);
            assert_eq!(scenario["totalInvocationCount"], 3);
            assert_eq!(scenario["samples"].as_array().ok_or("missing samples")?.len(), 2);
        }
    }
    Ok(())
}
