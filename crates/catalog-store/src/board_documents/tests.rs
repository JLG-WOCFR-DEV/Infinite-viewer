use super::*;
use crate::{AssetLocationRecord, AssetRecord, BrowseClassificationFilter, CatalogStoreConfig, RootRecord};
use rusqlite::Connection;
use std::path::Path;
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn source(store: &CatalogStore, folder: &Path) -> Result<(Uuid, Uuid, Uuid), Box<dyn std::error::Error>> {
    let root = Uuid::new_v4();
    let asset = Uuid::new_v4();
    store.upsert_root(&RootRecord {
        id: root,
        path: folder.to_path_buf(),
        volume_id: None,
        created_at: 1,
    })?;
    store.upsert_asset(&AssetRecord {
        id: asset,
        content_hash: None,
        media_type: "image/png".into(),
        width: Some(400),
        height: Some(200),
        captured_at: None,
        rating: 0,
        favorite: false,
        label: None,
        missing: false,
        geometry_revision: 0,
        created_at: 1,
        updated_at: 1,
    })?;
    store.upsert_asset_location(&AssetLocationRecord {
        asset_id: asset,
        root_id: root,
        relative_path: "private-subfolder/image.png".into(),
        file_id: None,
        byte_size: 100,
        modified_at: 1,
        last_seen_at: 1,
    })?;
    let location = store.connection.query_row(
        "SELECT location_id FROM asset_locations WHERE root_id = ?1",
        [root],
        |row| row.get(0),
    )?;
    Ok((root, asset, location))
}
fn rect() -> Result<CanvasRect, CatalogError> {
    CanvasRect::new(10.0, 20.0, 320.0, 160.0)
}

#[test]
fn occurrences_cross_roots_and_survive_source_removal() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (_, a, l) = source(&store, &folder.path().join("first"))?;
    let (_, b, m) = source(&store, &folder.path().join("second"))?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "Composition", 1)?;
    let n1 = BoardNodeId::new(Uuid::new_v4())?;
    let n2 = BoardNodeId::new(Uuid::new_v4())?;
    let n3 = BoardNodeId::new(Uuid::new_v4())?;
    store.add_board_asset_node(board, 0, n1, (a, l), rect()?, 2)?;
    store.add_board_asset_node(
        board,
        1,
        n2,
        (a, l),
        CanvasRect::new(900.0, 400.0, 120.0, 80.0)?,
        3,
    )?;
    store.add_board_asset_node(board, 2, n3, (b, m), rect()?, 4)?;
    let before = store.board_asset_nodes(board, None, 256)?.nodes;
    assert_eq!(before.len(), 3);
    assert_eq!(before.iter().filter(|n| n.asset_id == Some(a)).count(), 2);
    assert!(
        before
            .iter()
            .all(|n| !n.missing && n.file_name.as_deref() == Some("image.png"))
    );
    let page = store.board_asset_nodes(board, None, 1)?;
    let cursor = page.next_after_id.ok_or("missing cursor")?;
    assert_eq!(store.board_asset_nodes(board, Some(cursor), 256)?.nodes.len(), 2);
    store
        .connection
        .execute("DELETE FROM asset_locations WHERE location_id = ?1", [l])?;
    store
        .connection
        .execute("DELETE FROM assets WHERE id = ?1", [a])?;
    let after = store.board_asset_nodes(board, None, 256)?.nodes;
    assert_eq!(after.len(), 3);
    for node in after.iter().filter(|n| n.id == n1 || n.id == n2) {
        assert!(node.missing);
        assert!(node.asset_id.is_none() && node.location_key.is_none());
        assert_eq!(
            node.rect,
            before
                .iter()
                .find(|n| n.id == node.id)
                .ok_or("missing occurrence")?
                .rect
        );
        assert_eq!(node.file_name.as_deref(), Some("image.png"));
    }
    let preserved: i64 = store.connection.query_row(
        "SELECT COUNT(*) FROM board_node_sources WHERE original_asset_id = ?1 AND original_location_id = ?2",
        params![a, l],
        |r| r.get(0),
    )?;
    assert_eq!(preserved, 2);
    store.quick_check()?;
    Ok(())
}

#[test]
fn document_lifecycle_revision_and_camera_survive_reopen() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let id = Uuid::new_v4();
    assert_eq!(store.create_board_document(id, "  Board  ", 1)?.name, "Board");
    let renamed = store.rename_board_document(id, 0, "Reference", 2)?;
    assert!(matches!(
        store.rename_board_document(id, 0, "stale", 3),
        Err(CatalogError::BoardRevisionConflict)
    ));
    assert_eq!(store.board_document(id)?, renamed);
    let camera = BoardCamera::new(50.0, -90.0, 1.25)?;
    store.save_board_camera(id, 1, camera, 3)?;
    store.set_board_document_deleted(id, 2, true, 4)?;
    assert!(store.board_documents(None, 100, false)?.documents.is_empty());
    assert_eq!(store.board_documents(None, 100, true)?.documents.len(), 1);
    assert!(matches!(
        store.rename_board_document(id, 3, "hidden", 5),
        Err(CatalogError::BoardDocumentNotFound(_))
    ));
    drop(store);
    let mut store = CatalogStore::open(&config)?;
    let reopened = store.board_document(id)?;
    assert_eq!(reopened.camera, camera);
    assert_eq!(reopened.deleted_at_ms, Some(4));
    assert_eq!(reopened.revision, 3);
    let restored = store.set_board_document_deleted(id, 3, false, 6)?;
    assert_eq!(restored.revision, 4);
    assert!(restored.deleted_at_ms.is_none());
    assert_eq!(store.board_documents(None, 100, false)?.documents[0], restored);
    store.quick_check()?;
    Ok(())
}

#[test]
fn invalid_and_foreign_commands_leave_no_partial_changes() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (_, a, l) = source(&store, folder.path())?;
    let id = Uuid::new_v4();
    store.create_board_document(id, "Board", 1)?;
    assert!(store.create_board_document(Uuid::nil(), "Board", 1).is_err());
    for name in ["", "\n", &"a".repeat(201)] {
        assert!(store.rename_board_document(id, 0, name, 2).is_err());
    }
    assert!(BoardNodeId::new(Uuid::nil()).is_err());
    assert!(BoardCamera::new(f64::NAN, 0.0, 0.0).is_err());
    let node = BoardNodeId::new(Uuid::new_v4())?;
    assert!(
        store
            .add_board_asset_node(id, 0, node, (Uuid::new_v4(), l), rect()?, 2)
            .is_err()
    );
    assert!(
        store
            .add_board_asset_node(
                id,
                0,
                node,
                (a, l),
                CanvasRect {
                    x: f64::INFINITY,
                    ..rect()?
                },
                2
            )
            .is_err()
    );
    assert!(
        store
            .save_board_camera(
                id,
                0,
                BoardCamera {
                    x: 0.0,
                    y: 0.0,
                    log2_zoom: 33.0
                },
                2
            )
            .is_err()
    );
    assert_eq!(store.board_document(id)?.revision, 0);
    assert!(store.board_asset_nodes(id, None, 256)?.nodes.is_empty());
    store.add_board_asset_node(id, 0, node, (a, l), rect()?, 2)?;
    assert!(
        store
            .add_board_asset_node(id, 1, node, (a, l), rect()?, 3)
            .is_err()
    );
    assert_eq!(store.board_document(id)?.revision, 1);
    assert_eq!(store.board_asset_nodes(id, None, 256)?.nodes.len(), 1);
    assert!(store.board_documents(None, 101, true).is_err());
    assert!(store.board_asset_nodes(id, None, 257).is_err());
    Ok(())
}

#[test]
fn legacy_adapter_keeps_stable_occurrence_and_does_not_join_named_duplicates() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, a, l) = source(&store, folder.path())?;
    store.set_canvas_position(root, l, rect()?, 1)?;
    let old: Uuid = store.connection.query_row(
        "SELECT node_id FROM board_legacy_locations WHERE location_id = ?1",
        [l],
        |r| r.get(0),
    )?;
    let changed = CanvasRect::new(800.0, 900.0, 100.0, 200.0)?;
    store.set_canvas_position(root, l, changed, 2)?;
    let current: Uuid = store.connection.query_row(
        "SELECT node_id FROM board_legacy_locations WHERE location_id = ?1",
        [l],
        |r| r.get(0),
    )?;
    assert_eq!(old, current);
    let board = Uuid::new_v4();
    store.create_board_document(board, "Independent", 1)?;
    store.add_board_asset_node(board, 0, BoardNodeId::new(Uuid::new_v4())?, (a, l), rect()?, 2)?;
    store.add_board_asset_node(board, 1, BoardNodeId::new(Uuid::new_v4())?, (a, l), rect()?, 3)?;
    let layout = store.list_browse_layout(root, None, &BrowseClassificationFilter::default())?;
    assert_eq!(layout.len(), 1);
    assert_eq!(layout[0].canvas_rect, Some(changed));
    assert_eq!(store.list_browse_assets(root, 0, 10)?.assets.len(), 1);
    Ok(())
}

#[test]
fn migration_preserves_all_node_fields_and_rolls_back_as_a_unit() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut connection = Connection::open_in_memory()?;
    crate::schema::configure_connection(&connection, false)?;
    crate::schema::apply_migrations_through(&mut connection, false, 21, &mut |_| Ok(()))?;
    let mut store = CatalogStore {
        connection,
        fts5_enabled: false,
        viewer_session_cache: crate::viewer_session::ValidationCache::default(),
    };
    let (root, a, l) = source(&store, folder.path())?;
    let board = Uuid::new_v4();
    let group = Uuid::new_v4();
    let node = Uuid::new_v4();
    let text_id = Uuid::new_v4();
    store.connection.execute("INSERT INTO boards(id,name,camera_x,camera_y,camera_log2_zoom,created_at,updated_at,root_id,is_default) VALUES (?1,'Canvas',45,-21,1.5,1,2,?2,1)",params![board,root])?;
    store.connection.execute("INSERT INTO board_nodes(id,board_id,node_kind,x,y,width,height,updated_at) VALUES (?1,?2,'group',0,0,500,600,1)",params![group,board])?;
    store.connection.execute("INSERT INTO board_nodes(id,board_id,asset_id,location_id,parent_id,node_kind,x,y,width,height,rotation_degrees,z_order,locked,collapsed,payload_json,updated_at) VALUES (?1,?2,?3,?4,?5,'asset',12,24,320,160,15,7,1,1,'{\"custom\":42}',2)",params![node,board,a,l,group])?;
    store.connection.execute("INSERT INTO board_nodes(id,board_id,parent_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,?3,'note',1,2,100,40,'{\"text\":\"Preserved\"}',2)",params![text_id,board,group])?;
    let snapshot = |s: &CatalogStore| -> rusqlite::Result<Vec<String>> {
        s.connection.prepare("SELECT hex(id)||':'||hex(board_id)||':'||hex(asset_id)||':'||hex(location_id)||':'||hex(parent_id)||':'||node_kind||':'||x||':'||y||':'||width||':'||height||':'||rotation_degrees||':'||z_order||':'||locked||':'||collapsed||':'||COALESCE(payload_json,'')||':'||updated_at FROM board_nodes ORDER BY id")?.query_map([],|r| r.get(0))?.collect()
    };
    let before = snapshot(&store)?;
    let faulty = format!(
        "{}\nSELECT missing_column FROM roots;",
        include_str!("../../migrations/0022_moodboard_documents.sql")
    );
    assert!(crate::schema::apply_migration(&mut store.connection, 22, &faulty).is_err());
    assert_eq!(store.schema_version()?, 21);
    assert_eq!(snapshot(&store)?, before);
    let old_index: bool = store.connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'board_nodes_location_idx')",
        [],
        |r| r.get(0),
    )?;
    assert!(old_index);
    crate::schema::apply_migration(
        &mut store.connection,
        22,
        include_str!("../../migrations/0022_moodboard_documents.sql"),
    )?;
    assert_eq!(snapshot(&store)?, before);
    let mapped: Uuid = store.connection.query_row(
        "SELECT node_id FROM board_legacy_locations WHERE board_id=?1 AND location_id=?2",
        params![board, l],
        |r| r.get(0),
    )?;
    assert_eq!(mapped, node);
    let camera: (f64, f64, f64) = store.connection.query_row(
        "SELECT camera_x,camera_y,camera_log2_zoom FROM boards WHERE id=?1",
        [board],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    assert_eq!(camera, (45.0, -21.0, 1.5));
    let violations: i64 =
        store
            .connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
    assert_eq!(violations, 0);
    store.quick_check()?;
    Ok(())
}

#[test]
fn schemas_16_17_18_upgrade_with_identical_legacy_canvas_and_classification() -> TestResult {
    for version in [16, 17, 18] {
        let folder = tempfile::tempdir()?;
        let database = folder.path().join("catalog.sqlite3");
        let mut connection = crate::tests::prepare_v14_catalog(&database)?;
        for (migration, sql) in [
            (15, include_str!("../../migrations/0015_canvas_boards.sql")),
            (16, include_str!("../../migrations/0016_scan_scope.sql")),
            (17, include_str!("../../migrations/0017_source_queries.sql")),
            (
                18,
                include_str!("../../migrations/0018_source_selection_state.sql"),
            ),
        ] {
            if migration <= version {
                crate::schema::apply_migration(&mut connection, migration, sql)?;
            }
        }
        let mut store = CatalogStore {
            connection,
            fts5_enabled: false,
            viewer_session_cache: crate::viewer_session::ValidationCache::default(),
        };
        let root = Uuid::new_v4();
        let asset = Uuid::new_v4();
        let location = Uuid::new_v4();
        let board = Uuid::new_v4();
        let node = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root,
            path: folder.path().join("source"),
            volume_id: None,
            created_at: 1,
        })?;
        store.upsert_asset(&AssetRecord {
            id: asset,
            content_hash: None,
            media_type: "image/png".into(),
            width: Some(400),
            height: Some(200),
            captured_at: None,
            rating: 5,
            favorite: true,
            label: Some("yellow".into()),
            missing: false,
            geometry_revision: 0,
            created_at: 1,
            updated_at: 1,
        })?;
        let key = crate::NativePathKey::from_relative_path(Path::new("image.png"))?;
        store.connection.execute("INSERT INTO asset_locations(location_id,asset_id,root_id,relative_path,relative_path_key,relative_path_display,path_key_verified,byte_size,modified_at,last_seen_at,asset_id_search) VALUES (?1,?2,?3,'image.png',?4,'image.png',1,100,1,1,?5)",params![location,asset,root,key.as_blob(),asset.to_string()])?;
        store.connection.execute("INSERT INTO asset_metadata(asset_id,namespace,key,value_json) VALUES (?1,'user','note',json_quote('Preserved note'))",[asset])?;
        store.save_geometry_edit(
            asset,
            &atlas_geometry_core::GeometryEdit::default().rotate_clockwise(),
            2,
        )?;
        store.connection.execute("INSERT INTO boards(id,name,root_id,is_default,created_at,updated_at) VALUES (?1,'Canvas',?2,1,1,2)",params![board,root])?;
        store.connection.execute("INSERT INTO board_nodes(id,board_id,asset_id,location_id,node_kind,x,y,width,height,updated_at) VALUES (?1,?2,?3,?4,'asset',10,20,320,160,2)",params![node,board,asset,location])?;
        assert_eq!(store.schema_version()?, version);
        let before = crate::tests::legacy_v16_browse_fixture(&store, root)?;
        drop(store);
        let store = CatalogStore::open(&CatalogStoreConfig {
            database_path: database,
            enable_wal: false,
            enable_fts5: false,
        })?;
        assert_eq!(store.schema_version()?, crate::schema::CURRENT_SCHEMA_VERSION);
        assert_eq!(store.list_browse_assets(root, 0, 10)?, before);
        assert_eq!(store.asset_note(asset)?.as_deref(), Some("Preserved note"));
        let mapped: Uuid = store.connection.query_row(
            "SELECT node_id FROM board_legacy_locations WHERE board_id=?1 AND location_id=?2",
            params![board, location],
            |r| r.get(0),
        )?;
        assert_eq!(mapped, node);
        assert!(store.board_documents(None, 100, true)?.documents.is_empty());
        store.quick_check()?;
    }
    Ok(())
}

#[test]
fn independent_document_nodes_survive_root_deletion_and_reopen() -> TestResult {
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let mut store = CatalogStore::open(&config)?;
    let (root, asset, location) = source(&store, &folder.path().join("source"))?;
    let board = Uuid::new_v4();
    store.create_board_document(board, "References", 1)?;
    let node = BoardNodeId::new(Uuid::new_v4())?;
    store.add_board_asset_node(board, 0, node, (asset, location), rect()?, 2)?;
    store
        .connection
        .execute("DELETE FROM roots WHERE id=?1", [root])?;
    drop(store);
    let store = CatalogStore::open(&config)?;
    let nodes = store.board_asset_nodes(board, None, 256)?.nodes;
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].id, node);
    assert!(nodes[0].missing && nodes[0].location_key.is_none());
    assert_eq!(nodes[0].rect, rect()?);
    assert_eq!(store.board_document(board)?.revision, 1);
    store.quick_check()?;
    Ok(())
}

#[test]
fn unsafe_stored_geometry_and_unverified_sources_fail_closed() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, asset, location) = source(&store, folder.path())?;
    let board = Uuid::new_v4();
    let node = BoardNodeId::new(Uuid::new_v4())?;
    store.create_board_document(board, "Board", 1)?;
    store.add_board_asset_node(board, 0, node, (asset, location), rect()?, 2)?;
    let root_key: Vec<u8> =
        store
            .connection
            .query_row("SELECT path_key FROM roots WHERE id=?1", [root], |row| row.get(0))?;
    let location_key: Vec<u8> = store.connection.query_row(
        "SELECT relative_path_key FROM asset_locations WHERE location_id=?1",
        [location],
        |row| row.get(0),
    )?;
    store.connection.execute(
        "UPDATE roots SET path_key_verified=0, path_key=NULL WHERE id=?1",
        [root],
    )?;
    assert!(store.board_asset_nodes(board, None, 1)?.nodes[0].missing);
    store.connection.execute(
        "UPDATE roots SET path_key_verified=1, path_key=?2 WHERE id=?1",
        params![root, root_key],
    )?;
    store.connection.execute(
        "UPDATE asset_locations SET path_key_verified=0, relative_path_key=NULL WHERE location_id=?1",
        [location],
    )?;
    assert!(store.board_asset_nodes(board, None, 1)?.nodes[0].missing);
    store.connection.execute(
        "UPDATE asset_locations SET path_key_verified=1, relative_path_key=?2 WHERE location_id=?1",
        params![location, location_key],
    )?;
    // Schema 24 rejects invalid geometry before updating its derived spatial index.
    assert!(
        store
            .connection
            .execute("UPDATE board_nodes SET x=1e300 WHERE id=?1", [node.uuid()])
            .is_err()
    );
    assert_eq!(store.board_asset_nodes(board, None, 1)?.nodes[0].rect, rect()?);
    // Simulate an already-corrupt database only inside this in-memory read-boundary fixture.
    store
        .connection
        .execute_batch("DROP TRIGGER board_spatial_node_update")?;
    store
        .connection
        .execute("UPDATE board_nodes SET x=1e300 WHERE id=?1", [node.uuid()])?;
    assert!(store.board_asset_nodes(board, None, 1).is_err());
    store.connection.execute(
        "UPDATE board_nodes SET x=10, rotation_degrees=1e999 WHERE id=?1",
        [node.uuid()],
    )?;
    assert!(store.board_asset_nodes(board, None, 1).is_err());
    store
        .connection
        .execute("UPDATE boards SET camera_log2_zoom=99 WHERE id=?1", [board])?;
    assert!(store.board_document(board).is_err());
    Ok(())
}

#[test]
#[ignore = "owned child process used only by the migration crash regression"]
fn migration_crash_child() -> TestResult {
    use rusqlite::functions::FunctionFlags;
    let database =
        std::env::var_os("INFINITE_VIEWER_BOARD_CRASH_DATABASE").ok_or("missing owned database")?;
    let barrier = std::env::var_os("INFINITE_VIEWER_BOARD_CRASH_BARRIER").ok_or("missing owned barrier")?;
    let mut connection = Connection::open(database)?;
    crate::schema::configure_connection(&connection, true)?;
    connection.create_scalar_function(
        "board_crash_barrier",
        0,
        FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i64> {
            std::fs::write(&barrier, b"migration rebuilt nodes inside transaction")
                .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
            loop {
                std::thread::park_timeout(std::time::Duration::from_millis(100));
            }
        },
    )?;
    let interrupted = format!(
        "{}\nSELECT board_crash_barrier();",
        include_str!("../../migrations/0022_moodboard_documents.sql")
    );
    crate::schema::apply_migration(&mut connection, 22, &interrupted)?;
    Err("child escaped the controlled crash barrier".into())
}

#[test]
fn killed_migration_rolls_back_on_disk_and_reopens_safely() -> TestResult {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let folder = tempfile::tempdir()?;
    let config = CatalogStoreConfig::local_default(folder.path().join("catalog.sqlite3"));
    let store = crate::schema::open_fixture_at(&config, 21)?;
    let (root, asset, location) = source(&store, &folder.path().join("source"))?;
    let board = Uuid::new_v4();
    let node = Uuid::new_v4();
    store.connection.execute(
        "INSERT INTO boards(id,name,root_id,is_default,created_at,updated_at) VALUES (?1,'Canvas',?2,1,1,2)",
        params![board, root],
    )?;
    store.connection.execute("INSERT INTO board_nodes(id,board_id,asset_id,location_id,node_kind,x,y,width,height,payload_json,updated_at) VALUES (?1,?2,?3,?4,'asset',10,20,320,160,'{\"retained\":true}',2)",params![node,board,asset,location])?;
    drop(store);
    let barrier = folder.path().join("owned-barrier");
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "board_documents::tests::migration_crash_child",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("INFINITE_VIEWER_BOARD_CRASH_DATABASE", &config.database_path)
        .env("INFINITE_VIEWER_BOARD_CRASH_BARRIER", &barrier)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    while !barrier.is_file() {
        if let Some(status) = child.try_wait()? {
            return Err(format!("migration child exited before barrier: {status}").into());
        }
        if started.elapsed() > Duration::from_secs(10) {
            child.kill()?;
            child.wait()?;
            return Err("migration child barrier timeout".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill()?;
    let status = child.wait()?;
    assert!(!status.success());
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(9));
    }
    let connection = Connection::open(&config.database_path)?;
    crate::schema::configure_connection(&connection, true)?;
    let version: i64 =
        connection.query_row("SELECT MAX(version) FROM schema_migrations", [], |r| r.get(0))?;
    assert_eq!(version, 21);
    let new_tables:i64=connection.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('board_nodes_v22','board_legacy_locations','board_node_sources')",[],|r|r.get(0))?;
    assert_eq!(new_tables, 0);
    let header_columns:i64=connection.query_row("SELECT COUNT(*) FROM pragma_table_info('boards') WHERE name IN ('document_kind','revision','deleted_at')",[],|r|r.get(0))?;
    assert_eq!(header_columns, 0);
    let retained: (Uuid, String) = connection.query_row(
        "SELECT id,payload_json FROM board_nodes WHERE board_id=?1",
        [board],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(retained, (node, "{\"retained\":true}".into()));
    drop(connection);
    let store = CatalogStore::open(&config)?;
    assert_eq!(store.schema_version()?, crate::schema::CURRENT_SCHEMA_VERSION);
    let layout = store.list_browse_layout(root, None, &BrowseClassificationFilter::default())?;
    assert_eq!(layout.len(), 1);
    assert_eq!(layout[0].canvas_rect, Some(rect()?));
    let mapped: Uuid = store.connection.query_row(
        "SELECT node_id FROM board_legacy_locations WHERE board_id=?1 AND location_id=?2",
        params![board, location],
        |r| r.get(0),
    )?;
    assert_eq!(mapped, node);
    store.quick_check()?;
    Ok(())
}

#[test]
fn new_legacy_placements_keep_private_source_evidence_after_location_removal() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(false)?;
    let (root, asset, location) = source(&store, folder.path())?;
    store.set_canvas_position(root, location, rect()?, 1)?;
    store.set_canvas_position(root, location, rect()?, 2)?;
    let evidence: (Uuid, Uuid, String, i64) = store.connection.query_row("SELECT original_asset_id, original_location_id, relative_path_display, byte_size FROM board_node_sources", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
    assert_eq!(
        evidence,
        (asset, location, "private-subfolder/image.png".into(), 100)
    );
    store
        .connection
        .execute("DELETE FROM asset_locations WHERE location_id=?1", [location])?;
    let retained: i64 = store.connection.query_row("SELECT COUNT(*) FROM board_node_sources s JOIN board_nodes n ON n.id=s.node_id WHERE s.original_location_id=?1 AND n.location_id IS NULL", [location], |row| row.get(0))?;
    assert_eq!(retained, 1);
    store.quick_check()?;
    Ok(())
}
