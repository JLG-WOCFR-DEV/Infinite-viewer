//! Test-only single-operation probe. Preparation and measurement can use separate OS processes.
use super::{
    BenchResult, BoardCommand, CacheMode, CachePolicy, CatalogStore, CatalogStoreConfig, OpenOptions, Path,
    PathBuf, Settings, SqliteSettings, SystemTime, UNIX_EPOCH, Uuid, Write, apply, clean_source, json,
    measure, nodes, output_path, parameter, resident_bytes, seed,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize)]
struct Prepared {
    board: Uuid,
    command: BoardCommand,
    expected: Vec<Uuid>,
    source: String,
    count: u32,
}

fn prepare(directory: &Path, settings: &Settings) -> BenchResult<Value> {
    // Refuse existing directories so the probe cannot replace an existing catalogue.
    std::fs::create_dir(directory)?;
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(
        directory.join("catalog.sqlite"),
    ))?;
    let sqlite = SqliteSettings::read(&store.connection)?;
    let ((command, expected), timing) = measure(|| seed(&mut store, directory, settings))?;
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Synthetic reopened append".into(),
        },
        1,
    )?;
    store.quick_check()?;
    drop(store);
    let prepared = Prepared {
        board,
        command,
        expected,
        source: settings.source.clone(),
        count: settings.count,
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("request.json"))?;
    file.write_all(&serde_json::to_vec(&prepared)?)?;
    Ok(json!({"seed": timing, "sqlite": sqlite, "source": settings.source, "nodeCount": settings.count}))
}

fn run_reopened(directory: &Path, policy: CachePolicy) -> BenchResult<Value> {
    let rss_entry = resident_bytes();
    let prepared: Prepared = serde_json::from_slice(&std::fs::read(directory.join("request.json"))?)?;
    let config = CatalogStoreConfig::local_default(directory.join("catalog.sqlite"));
    // The prepared database must exist; a typo must not silently create and migrate a new one.
    if !config.database_path.is_file() {
        return Err("prepared catalogue is missing".into());
    }
    let (mut store, open) = measure(|| Ok(CatalogStore::open(&config)?))?;
    let sqlite_before_policy = SqliteSettings::read(&store.connection)?;
    policy.configure(&store.connection)?;
    let sqlite = SqliteSettings::read(&store.connection)?;
    assert_eq!(prepared.expected.len(), prepared.count as usize);
    assert!(nodes(&store, prepared.board)?.is_empty());
    let rss_before_append = resident_bytes();
    let append = apply(&mut store, prepared.board, 0, &prepared.command, false)?;
    let rss_after_append = resident_bytes();
    let original = nodes(&store, prepared.board)?;
    assert_eq!(
        original.iter().map(|node| node.1).collect::<Vec<_>>(),
        prepared.expected
    );
    let undo = apply(&mut store, prepared.board, 1, &BoardCommand::Undo, false)?;
    assert!(nodes(&store, prepared.board)?.is_empty());
    let redo = apply(&mut store, prepared.board, 2, &BoardCommand::Redo, false)?;
    assert_eq!(nodes(&store, prepared.board)?, original);
    let history = store.board_history_status(prepared.board)?;
    assert_eq!((history.undo_count, history.redo_count), (1, 0));
    store.quick_check()?;
    drop(store);
    let reopened = CatalogStore::open(&config)?;
    assert_eq!(nodes(&reopened, prepared.board)?, original);
    reopened.quick_check()?;
    Ok(json!({
        "source": prepared.source, "nodeCount": prepared.count, "cachePolicy": policy.label(),
        "sqliteBeforePolicy": sqlite_before_policy, "sqlite": sqlite,
        "open": open, "append": append, "undo": undo, "redo": redo,
        "rssEntryBytes": rss_entry, "rssBeforeAppendBytes": rss_before_append,
        "rssAfterAppendBytes": rss_after_append, "exactReplayAndReopenVerified": true
    }))
}

#[test]
#[ignore = "explicit optimized reopened append probe; prepare and measure in separate processes"]
fn optimized_reopened_append_report() -> BenchResult<()> {
    if cfg!(debug_assertions) {
        return Err("release build required".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let sha = clean_source(&root)?;
    let output = output_path(&root)?;
    let directory = PathBuf::from(std::env::var("INFINITE_VIEWER_APPEND_FIXTURE")?);
    if !directory.is_absolute() {
        return Err("absolute temporary fixture directory required".into());
    }
    let mode = parameter("INFINITE_VIEWER_APPEND_PROCESS", "measure")?;
    let settings = Settings::load()?;
    if settings.storage != "temporary-file" {
        return Err("reopened probe requires temporary-file storage".into());
    }
    let result = match mode.as_str() {
        "prepare" => prepare(&directory, &settings)?,
        "measure" => {
            let policy = match settings.cache_mode {
                CacheMode::Default => CachePolicy::Default,
                CacheMode::Cache64MiB => CachePolicy::Cache64MiB,
                CacheMode::Compare => return Err("one cache policy per measuring process required".into()),
            };
            let result = run_reopened(&directory, policy)?;
            assert_eq!(result["source"], settings.source);
            assert_eq!(result["nodeCount"], settings.count);
            result
        }
        _ => return Err("process mode must be prepare or measure".into()),
    };
    assert_eq!(clean_source(&root)?, sha);
    let report = json!({
        "schemaVersion": 1, "profile": "catalogue-append-reopen-process-diagnostic",
        "releaseBuild": true, "gitSha": sha, "gitDirty": false, "mode": mode,
        "processId": std::process::id(),
        "generatedAtUnixMs": SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        "settings": settings, "result": result, "diagnosticOnly": true,
        "productionCachePolicyChanged": false,
        "scope": "One append followed by exact Undo/Redo and reopen checks. Preparation runs separately. No phase observer; inactive test-only TLS checks remain. Open, request decoding and correctness checks are outside append timing. OS file caches are not flushed. RSS is whole-process snapshot data, not a SQLite allocation or peak."
    });
    let mut file = OpenOptions::new().write(true).create_new(true).open(output)?;
    file.write_all(serde_json::to_string_pretty(&report)?.as_bytes())?;
    file.write_all(b"\n")?;
    Ok(())
}

#[test]
fn reopened_probe_preserves_order_history_and_connection_policy() -> BenchResult<()> {
    let parent = tempfile::tempdir()?;
    for source in ["library", "query"] {
        for (index, policy) in [CachePolicy::Default, CachePolicy::Cache64MiB]
            .into_iter()
            .enumerate()
        {
            let directory = parent.path().join(format!("{source}-{index}"));
            let settings = Settings {
                count: 3,
                samples: 1,
                warmup: 0,
                source: source.into(),
                storage: "temporary-file".into(),
                cache_mode: CacheMode::Default,
            };
            let preparation = prepare(&directory, &settings)?;
            assert!(prepare(&directory, &settings).is_err());
            let report = run_reopened(&directory, policy)?;
            assert_eq!(report["sqliteBeforePolicy"], preparation["sqlite"]);
            assert_eq!(report["exactReplayAndReopenVerified"], true);
            assert_eq!(report["append"]["phases"], Value::Null);
            let expected_cache = if policy == CachePolicy::Cache64MiB {
                -65_536
            } else {
                -2000
            };
            assert_eq!(report["sqlite"]["cacheSizePragma"], expected_cache);
            for key in ["journalMode", "synchronous", "tempStore", "pageSizeBytes"] {
                assert_eq!(report["sqlite"][key], preparation["sqlite"][key]);
            }
        }
    }
    Ok(())
}
