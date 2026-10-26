use super::{TestResult, apply, document, source, transform};
use crate::{BoardAppendAsset, BoardCommand, BoardNodeId, CatalogError, CatalogStore, CatalogStoreConfig};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

fn presence(ids: &[Uuid], present: bool) -> Value {
    json!({"kind": "presence-v1", "present": present, "ids": ids})
}

// Include hidden composition, source evidence, spatial rows, receipts and the cursor.
// Hash the rows so assertion failures cannot expose private catalogue source fields.
pub(super) fn persistent_state(store: &CatalogStore) -> Result<[u8; 32], Box<dyn std::error::Error>> {
    super::state_hash::digest(&store.connection)
}

fn replace_payloads(store: &CatalogStore, board: Uuid, before: &Value, after: &Value) -> TestResult {
    let before = before.to_string();
    let after = after.to_string();
    assert_eq!(
        store.connection.execute(
            "UPDATE board_history SET before_json=?2,after_json=?3,byte_count=?4 WHERE board_id=?1",
            params![board, before, after, i64::try_from(before.len() + after.len())?],
        )?,
        1
    );
    Ok(())
}

fn fixture(
    store: &mut CatalogStore,
    path: &std::path::Path,
) -> Result<(Uuid, Vec<Uuid>, Uuid), Box<dyn std::error::Error>> {
    let board = document(store)?;
    let (asset_id, location_key) = source(store, path)?;
    let ids = vec![Uuid::new_v4(), Uuid::new_v4()];
    apply(
        store,
        board,
        &BoardCommand::AppendAssets {
            assets: ids
                .iter()
                .map(|id| {
                    Ok(BoardAppendAsset {
                        id: BoardNodeId::new(*id)?,
                        asset_id,
                        location_key,
                    })
                })
                .collect::<Result<_, CatalogError>>()?,
        },
    )?;
    Ok((board, ids, location_key))
}

#[test]
fn presence_history_reopens_undoes_and_redoes_without_resurrecting_removed_sources() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let (board, ids, location) = fixture(&mut store, folder.path())?;
    let before = store.board_nodes_page(board, None, 256)?.nodes;
    replace_payloads(&store, board, &presence(&ids, false), &presence(&ids, true))?;
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(store.board_nodes_page(board, None, 256)?.nodes.is_empty());
    assert_eq!(store.board_history_status(board)?.redo_count, 1);
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, before);
    apply(&mut store, board, &BoardCommand::Undo)?;
    store
        .connection
        .execute("DELETE FROM asset_locations WHERE location_id=?1", [location])?;
    apply(&mut store, board, &BoardCommand::Redo)?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    assert_eq!(nodes.len(), ids.len());
    assert!(nodes.iter().all(|node| node.location_key.is_none()));
    store.quick_check()?;
    Ok(())
}

#[test]
fn presence_history_rejects_mixed_legacy_payload_without_false_undo() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, ids, _) = fixture(&mut store, folder.path())?;
    let mixed = json!({"header": null, "nodes": [], "kind": "presence-v1", "present": false, "ids": ids});
    replace_payloads(&store, board, &mixed, &presence(&ids, true))?;
    let before = store.board_nodes_page(board, None, 256)?.nodes;
    let history = store.board_history_status(board)?;
    let state = persistent_state(&store)?;
    assert!(matches!(
        apply(&mut store, board, &BoardCommand::Undo),
        Err(CatalogError::InvalidBoardOperation)
    ));
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, before);
    assert_eq!(store.board_history_status(board)?, history);
    assert_eq!(persistent_state(&store)?, state);
    Ok(())
}

#[test]
fn presence_history_rejects_inconsistent_pairs_and_foreign_or_duplicate_ids_atomically() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, ids, _) = fixture(&mut store, folder.path())?;
    let other_folder = tempfile::tempdir()?;
    let (other, foreign, _) = fixture(&mut store, other_folder.path())?;
    let before = store.board_nodes_page(board, None, 256)?.nodes;
    let other_before = store.board_nodes_page(other, None, 256)?.nodes;
    let history = store.board_history_status(board)?;
    let cases = [
        (presence(&[], false), presence(&[], true)),
        (
            presence(&[ids[0], ids[0]], false),
            presence(&[ids[0], ids[0]], true),
        ),
        (presence(&[Uuid::nil()], false), presence(&[Uuid::nil()], true)),
        (presence(&[ids[0]], false), presence(&ids, true)),
        (
            presence(&[ids[0], foreign[0]], false),
            presence(&[ids[0], foreign[0]], true),
        ),
        (presence(&ids, true), presence(&ids, false)),
        (
            json!({"kind": "presence-v2", "present": false, "ids": ids}),
            presence(&ids, true),
        ),
        (presence(&ids, false), presence(&[ids[1], ids[0]], true)),
        (presence(&ids, false), presence(&ids, false)),
        (
            presence(&[ids[0], Uuid::new_v4()], false),
            presence(&[ids[0], Uuid::new_v4()], true),
        ),
        (presence(&ids, false), json!({"header": null, "nodes": []})),
        (json!({"header": null, "nodes": []}), presence(&ids, true)),
        (
            presence(&ids, false),
            json!({"kind": "presence-v1", "present": true, "ids": ids, "nodes": []}),
        ),
        (json!({"kind": "presence-v1", "ids": ids}), presence(&ids, true)),
    ];
    for (before_json, after_json) in cases {
        replace_payloads(&store, board, &before_json, &after_json)?;
        let state = persistent_state(&store)?;
        assert!(matches!(
            apply(&mut store, board, &BoardCommand::Undo),
            Err(CatalogError::InvalidBoardOperation)
        ));
        assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, before);
        assert_eq!(store.board_nodes_page(other, None, 256)?.nodes, other_before);
        assert_eq!(store.board_history_status(board)?, history);
        assert_eq!(persistent_state(&store)?, state);
    }
    Ok(())
}

#[test]
fn presence_history_is_incompatible_with_the_legacy_reader_instead_of_an_empty_success() -> TestResult {
    #[derive(Deserialize)]
    struct LegacySnapshot {
        nodes: Vec<Value>,
    }
    let ids = [Uuid::new_v4()];
    let unsafe_extension =
        json!({"header": null, "nodes": [], "kind": "presence-v1", "present": false, "ids": ids});
    assert!(
        serde_json::from_value::<LegacySnapshot>(unsafe_extension)?
            .nodes
            .is_empty()
    );
    assert!(serde_json::from_value::<LegacySnapshot>(presence(&ids, false)).is_err());
    assert!(serde_json::from_value::<LegacySnapshot>(presence(&ids, true)).is_err());
    Ok(())
}

#[test]
fn presence_history_requires_schema_27() -> TestResult {
    let store = CatalogStore::open_in_memory(false)?;
    assert!(store.schema_version()? >= 27);
    assert!(store.connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=27)",
        [],
        |row| row.get::<_, bool>(0)
    )?);
    Ok(())
}

#[test]
fn presence_history_rejects_wrong_presence_and_geometry_hybrid_before_any_writes() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, ids, _) = fixture(&mut store, folder.path())?;
    replace_payloads(&store, board, &presence(&ids, false), &presence(&ids, true))?;
    store.connection.execute(
        "UPDATE board_history SET geometry_count=2 WHERE board_id=?1",
        [board],
    )?;
    let state = persistent_state(&store)?;
    assert!(matches!(
        apply(&mut store, board, &BoardCommand::Undo),
        Err(CatalogError::InvalidBoardOperation)
    ));
    assert_eq!(persistent_state(&store)?, state);
    store.connection.execute(
        "UPDATE board_history SET geometry_count=0 WHERE board_id=?1",
        [board],
    )?;
    for (present, command) in [(false, BoardCommand::Undo), (true, BoardCommand::Redo)] {
        if present {
            store
                .connection
                .execute("UPDATE board_nodes SET present=1 WHERE board_id=?1", [board])?;
            apply(&mut store, board, &BoardCommand::Undo)?;
        }
        store.connection.execute(
            "UPDATE board_nodes SET present=?2 WHERE id=?1",
            params![ids[1], present],
        )?;
        let state = persistent_state(&store)?;
        assert!(matches!(
            apply(&mut store, board, &command),
            Err(CatalogError::InvalidBoardOperation)
        ));
        assert_eq!(persistent_state(&store)?, state);
    }
    Ok(())
}

#[test]
fn presence_history_checks_the_exact_write_count_and_rolls_back_a_partial_update() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, ids, _) = fixture(&mut store, folder.path())?;
    replace_payloads(&store, board, &presence(&ids, false), &presence(&ids, true))?;
    // One row is ignored only after another update has run. Replay must detect the short write,
    // and the surrounding operation must roll back nodes, spatial triggers and history together.
    store.connection.execute_batch(
        "CREATE TEMP TABLE ignored_presence_rows(id BLOB PRIMARY KEY) WITHOUT ROWID;
         CREATE TEMP TRIGGER ignore_second_presence BEFORE UPDATE OF present ON board_nodes
         WHEN (SELECT COUNT(*) FROM ignored_presence_rows)>0 BEGIN SELECT RAISE(IGNORE); END;
         CREATE TEMP TRIGGER note_first_presence AFTER UPDATE OF present ON board_nodes
         BEGIN INSERT INTO ignored_presence_rows VALUES(new.id); END;",
    )?;
    let state = persistent_state(&store)?;
    assert!(matches!(
        apply(&mut store, board, &BoardCommand::Undo),
        Err(CatalogError::InvalidBoardOperation)
    ));
    assert_eq!(persistent_state(&store)?, state);
    assert_eq!(
        store
            .connection
            .query_row("SELECT COUNT(*) FROM ignored_presence_rows", [], |row| row
                .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[test]
fn presence_history_migration_preserves_schema_26_nodes_receipts_and_legacy_history() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let (board, _, _) = fixture(&mut store, folder.path())?;
    // Remove additive session tables and format markers to reconstruct the exact schema-26 tables.
    // Migration 27 itself changes only the semantic-format version, without a table rewrite.
    store
        .connection
        .execute_batch("DROP TABLE viewer_session; DROP TABLE viewer_session_clock; DELETE FROM schema_migrations WHERE version>=27")?;
    assert_eq!(store.schema_version()?, 26);
    let state = persistent_state(&store)?;
    let nodes = store.board_nodes_page(board, None, 256)?.nodes;
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    assert_eq!(store.schema_version()?, crate::schema::CURRENT_SCHEMA_VERSION);
    assert_eq!(persistent_state(&store)?, state);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(store.board_nodes_page(board, None, 256)?.nodes.is_empty());
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, nodes);
    store.quick_check()?;
    Ok(())
}

#[test]
fn presence_history_composes_with_groups_flags_transforms_order_and_removal() -> TestResult {
    use crate::BoardNodeMutation;
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, ids, _) = fixture(&mut store, folder.path())?;
    replace_payloads(&store, board, &presence(&ids, false), &presence(&ids, true))?;
    let initial = store.board_nodes_page(board, None, 256)?.nodes;
    let target = BoardNodeId::new(ids[0])?;
    let group = BoardNodeId::new(Uuid::new_v4())?;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![
                BoardNodeMutation::AddGroup {
                    id: group,
                    parent: None,
                    transform: transform(0.0)?,
                },
                BoardNodeMutation::Transform {
                    id: target,
                    transform: transform(1234.5)?,
                },
                BoardNodeMutation::SetParent {
                    id: target,
                    parent: Some(group),
                },
                BoardNodeMutation::SetFlags {
                    id: target,
                    locked: true,
                    collapsed: true,
                },
                BoardNodeMutation::SetOrder {
                    id: target,
                    z_order: -42,
                },
            ],
        },
    )?;
    let composed = store.board_nodes_page(board, None, 256)?.nodes;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove { id: group }],
        },
    )?;
    let removed = store.board_nodes_page(board, None, 256)?.nodes;
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, composed);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, initial);
    apply(&mut store, board, &BoardCommand::Undo)?;
    assert!(store.board_nodes_page(board, None, 256)?.nodes.is_empty());
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, initial);
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, composed);
    apply(&mut store, board, &BoardCommand::Redo)?;
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, removed);
    store.quick_check()?;
    Ok(())
}

#[test]
fn presence_history_replays_300_5001_and_50000_with_exact_byte_accounting() -> TestResult {
    use super::super::{MAX_COMMAND_BYTES, presence::Snapshot, record_history, serialize};
    // This fixture exercises the history layer independently of the future source resolver.
    // Null source links represent legitimate unavailable images; all composition is native.
    for count in [300_u32, 5_001, 50_000] {
        let mut store = CatalogStore::open_in_memory(false)?;
        let board = document(&mut store)?;
        let ids = (0..count).map(|_| Uuid::new_v4()).collect::<Vec<_>>();
        let unrelated = Uuid::new_v4();
        let before: Snapshot = serde_json::from_value(presence(&ids, false))?;
        let after: Snapshot = serde_json::from_value(presence(&ids, true))?;
        let before_json = serialize(&before)?;
        let after_json = serialize(&after)?;
        assert!(before_json.len() <= MAX_COMMAND_BYTES);
        assert!(after_json.len() <= MAX_COMMAND_BYTES);
        assert!(!before_json.contains("\"nodes\""));
        let tx = store.connection.transaction()?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,z_order,updated_at)
                 VALUES (?1,?2,'asset',?3,?4,320,160,?5,1)",
            )?;
            for (index, id) in ids.iter().chain(std::iter::once(&unrelated)).enumerate() {
                let index = u32::try_from(index)?;
                insert.execute(params![
                    id,
                    board,
                    f64::from(index % 100) * 340.0,
                    f64::from(index / 100) * 180.0,
                    i64::from(index)
                ])?;
            }
        }
        record_history(&tx, board, Uuid::new_v4(), &before, &after)?;
        tx.commit()?;
        let bytes: i64 = store.connection.query_row(
            "SELECT byte_count FROM board_history WHERE board_id=?1",
            [board],
            |row| row.get(0),
        )?;
        assert_eq!(usize::try_from(bytes)?, before_json.len() + after_json.len());
        let composition = |store: &CatalogStore| -> Result<Vec<(Uuid, f64, f64, i64)>, CatalogError> {
            let mut statement = store
                .connection
                .prepare("SELECT id,x,y,z_order FROM board_nodes WHERE board_id=?1 ORDER BY id")?;
            let rows = statement.query_map([board], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        };
        let original = composition(&store)?;
        apply(&mut store, board, &BoardCommand::Undo)?;
        let nodes = store.board_nodes_page(board, None, 256)?.nodes;
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].id.uuid(), unrelated);
        assert_eq!(composition(&store)?, original);
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM board_spatial_index", [], |row| row
                    .get::<_, i64>(0))?,
            1
        );
        apply(&mut store, board, &BoardCommand::Redo)?;
        assert_eq!(store.board_document_status(board)?.2, usize::try_from(count)? + 1);
        assert_eq!(composition(&store)?, original);
        let (spatial_count, wrong_bounds): (i64, i64) = store.connection.query_row(
            "SELECT COUNT(*),COALESCE(SUM(e.min_x!=n.x OR e.max_x!=n.x+n.width OR e.min_y!=n.y OR e.max_y!=n.y+n.height),0)
             FROM board_spatial_entries e JOIN board_nodes n ON n.id=e.node_id WHERE n.board_id=?1",
            [board], |row| Ok((row.get(0)?,row.get(1)?)),
        )?;
        assert_eq!(spatial_count, i64::from(count) + 1);
        assert_eq!(wrong_bounds, 0);
        assert_eq!(
            store
                .connection
                .query_row("SELECT COUNT(*) FROM board_spatial_index", [], |row| row
                    .get::<_, i64>(0))?,
            spatial_count
        );
        store.quick_check()?;
    }
    Ok(())
}

#[test]
fn presence_history_retention_and_branching_keep_absent_nodes_and_source_evidence() -> TestResult {
    use crate::BoardNodeMutation;
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, ids, _) = fixture(&mut store, folder.path())?;
    replace_payloads(&store, board, &presence(&ids, false), &presence(&ids, true))?;
    let initial = store.board_nodes_page(board, None, 256)?.nodes;
    apply(
        &mut store,
        board,
        &BoardCommand::EditNodes {
            mutations: vec![BoardNodeMutation::Remove {
                id: BoardNodeId::new(ids[0])?,
            }],
        },
    )?;
    for index in 0..127 {
        apply(
            &mut store,
            board,
            &BoardCommand::Rename {
                name: format!("Version {index}"),
            },
        )?;
    }
    assert_eq!(store.board_history_status(board)?.undo_count, 128);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM board_history WHERE board_id=?1 AND before_json LIKE '%presence-v1%'",
            [board],
            |row| row.get::<_, i64>(0)
        )?,
        0
    );
    for _ in 0..128 {
        apply(&mut store, board, &BoardCommand::Undo)?;
    }
    assert_eq!(store.board_nodes_page(board, None, 256)?.nodes, initial);
    assert!(matches!(
        apply(&mut store, board, &BoardCommand::Undo),
        Err(CatalogError::BoardHistoryUnavailable)
    ));

    let second_folder = tempfile::tempdir()?;
    let (other, other_ids, _) = fixture(&mut store, second_folder.path())?;
    replace_payloads(
        &store,
        other,
        &presence(&other_ids, false),
        &presence(&other_ids, true),
    )?;
    apply(&mut store, other, &BoardCommand::Undo)?;
    apply(
        &mut store,
        other,
        &BoardCommand::Rename {
            name: "New branch".into(),
        },
    )?;
    assert_eq!(store.board_history_status(other)?.redo_count, 0);
    assert_eq!(
        store.connection.query_row(
            "SELECT COUNT(*) FROM board_nodes WHERE board_id=?1 AND present=0",
            [other],
            |row| row.get::<_, i64>(0)
        )?,
        2
    );
    assert_eq!(store.connection.query_row("SELECT COUNT(*) FROM board_node_sources s JOIN board_nodes n ON n.id=s.node_id WHERE n.board_id=?1", [other], |row| row.get::<_, i64>(0))?, 2);
    store.quick_check()?;
    Ok(())
}

#[test]
#[ignore = "explicit debug-only state-hash cost diagnostic; not a product performance gate"]
fn state_hash_cost_on_100000_hidden_nodes() -> TestResult {
    let started = std::time::Instant::now();
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (board, ids, _) = fixture(&mut store, folder.path())?;
    apply(&mut store, board, &BoardCommand::Undo)?;
    let tx = store.connection.unchecked_transaction()?;
    tx.execute(
        "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<99998)
         INSERT INTO board_nodes(id,board_id,asset_id,location_id,node_kind,x,y,width,height,z_order,updated_at,present)
         SELECT randomblob(16),seed.board_id,seed.asset_id,seed.location_id,seed.node_kind,
                seed.x,seed.y,seed.width,seed.height,seq.n+1,seed.updated_at,0
         FROM seq JOIN board_nodes seed ON seed.id=?1",
        [ids[0]],
    )?;
    tx.execute(
        "INSERT INTO board_node_sources
         SELECT n.id,s.original_asset_id,s.original_location_id,s.original_root_id,
                s.root_path_key,s.relative_path_key,s.file_id_key,s.byte_size,s.modified_at_seconds,
                s.modified_at_nanoseconds,s.relative_path_display,s.media_type,s.image_width,s.image_height
         FROM board_nodes n JOIN board_node_sources s ON s.node_id=?1
         WHERE n.board_id=?2 AND n.id NOT IN (?1,?3)",
        params![ids[0], board, ids[1]],
    )?;
    tx.commit()?;
    for table in ["board_nodes", "board_node_sources"] {
        assert_eq!(
            store
                .connection
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                    .get::<_, i64>(0))?,
            100_000
        );
    }
    let setup_ms = started.elapsed().as_secs_f64() * 1000.0;
    let mut measurements = Vec::new();
    for name in ["legacy-debug-format", "typed-bytes"] {
        let tick = std::time::Instant::now();
        let cpu = cpu_time::ThreadTime::now();
        let digest = if name == "legacy-debug-format" {
            super::state_hash::legacy_digest(&store.connection)?
        } else {
            super::state_hash::digest(&store.connection)?
        };
        std::hint::black_box(digest);
        measurements.push(json!({"name":name,"wallMs":tick.elapsed().as_secs_f64()*1000.0,"threadCpuMs":cpu.elapsed().as_secs_f64()*1000.0}));
    }
    store.quick_check()?;
    eprintln!(
        "IV_STATE_HASH_PROBE {}",
        json!({"nodeCount":100_000,"sourceEvidenceCount":100_000,"setupMs":setup_ms,"measurements":measurements,
        "scope":"One debug-build diagnostic pair on the same in-memory synthetic catalogue; 100k hidden asset nodes and source evidence, small two-node history. Legacy first, typed second. All eight state queries retained. Not an optimized product benchmark or a whole-test result."})
    );
    Ok(())
}

#[test]
fn state_fingerprint_covers_every_persistent_board_table() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    fixture(&mut store, folder.path())?;
    let original = persistent_state(&store)?;
    for sql in [
        "UPDATE boards SET name='changed'",
        "UPDATE board_nodes SET locked=1",
        "UPDATE board_node_sources SET relative_path_display='changed.png'",
        "UPDATE board_spatial_entries SET min_x=min_x-1",
        "UPDATE board_spatial_index SET min_x=min_x-1",
        "UPDATE board_history SET byte_count=byte_count+1",
        "UPDATE board_history_state SET next_sequence=next_sequence+1",
        "UPDATE board_operation_receipts SET request_hash=zeroblob(32)",
    ] {
        let tx = store.connection.unchecked_transaction()?;
        assert!(tx.execute(sql, [])? > 0);
        assert_ne!(persistent_state(&store)?, original, "state change missed: {sql}");
        tx.rollback()?;
        assert_eq!(persistent_state(&store)?, original);
    }
    Ok(())
}
