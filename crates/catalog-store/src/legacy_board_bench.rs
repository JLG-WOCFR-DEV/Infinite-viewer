use super::*;
#[test]
#[ignore = "optimized legacy Canvas query evidence; explicit output and machine identity required"]
fn optimized_legacy_board_layout_report() -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    if cfg!(debug_assertions) {
        return Err("optimized build required".into());
    }
    let output = PathBuf::from(std::env::var("INFINITE_VIEWER_BOARD_BENCH_OUTPUT")?);
    let machine = std::env::var("INFINITE_VIEWER_BENCH_MACHINE")?;
    let phase = std::env::var("INFINITE_VIEWER_BOARD_BENCH_PHASE")?;
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    if machine.is_empty() || !output.starts_with(workspace.join("artifacts")) {
        return Err("invalid benchmark provenance".into());
    }
    let mut scenarios = Vec::new();
    for count in [1_000_usize, 10_000, 50_000] {
        let folder = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let root = Uuid::new_v4();
        store.upsert_root(&RootRecord {
            id: root,
            path: folder.path().to_path_buf(),
            volume_id: None,
            created_at: 1,
        })?;
        for index in 0..count {
            let id = Uuid::new_v4();
            store.upsert_asset(&AssetRecord {
                id,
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
                asset_id: id,
                root_id: root,
                relative_path: format!("image-{index:06}.png").into(),
                file_id: None,
                byte_size: 100,
                modified_at: 1,
                last_seen_at: 1,
            })?;
        }
        let locations = store
            .connection
            .prepare("SELECT location_id FROM asset_locations ORDER BY location_id")?
            .query_map([], |row| row.get::<_, Uuid>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let positions = locations
            .into_iter()
            .enumerate()
            .filter(|(index, _)| index % 5 == 0)
            .map(|(index, id)| {
                Ok((
                    id,
                    CanvasRect::new(
                        f64::from(u32::try_from(index % 20)?) * 340.0,
                        f64::from(u32::try_from(index / 20)?) * 180.0,
                        320.0,
                        160.0,
                    )?,
                ))
            })
            .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
        for batch in positions.chunks(MAX_CANVAS_POSITION_BATCH) {
            store.set_canvas_positions(root, batch, 1)?;
        }
        let filter = BrowseClassificationFilter::default();
        let first = store.list_browse_layout(root, None, &filter)?;
        assert_eq!(first.len(), count);
        assert_eq!(
            first.iter().filter(|row| row.canvas_rect.is_some()).count(),
            count.div_ceil(5)
        );
        let started = Instant::now();
        let mut samples = Vec::new();
        for _ in 0..200 {
            let tick = Instant::now();
            let rows = store.list_browse_layout(root, None, &filter)?;
            assert_eq!(rows.len(), count);
            std::hint::black_box(rows);
            samples.push(tick.elapsed().as_secs_f64() * 1_000.0);
            if samples.len() >= 20 && started.elapsed() >= Duration::from_secs(2) {
                break;
            }
        }
        let duration = started.elapsed().as_secs_f64() * 1_000.0;
        samples.sort_by(f64::total_cmp);
        let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100).saturating_sub(1)];
        scenarios.push(serde_json::json!({"name":format!("legacy-layout-{count}-20-percent-placed"),"itemCount":count,"placedCount":positions.len(),"p50Ms":percentile(50),"p95Ms":percentile(95),"p99Ms":percentile(99),"maxMs":samples.last(),"sampleCount":samples.len(),"durationMs":duration,"scope":"complete legacy root layout SQL including actual persisted Canvas placements; in-memory metadata only, excluding disk durability, native IPC, decode, GPU and frame"}));
    }
    let mut hash = Sha256::new();
    for path in [
        "crates/catalog-store/src/lib.rs",
        "crates/catalog-store/src/assets.rs",
        "crates/catalog-store/src/canvas.rs",
        "crates/catalog-store/src/browse.rs",
        "crates/catalog-store/src/cache.rs",
        "crates/catalog-store/src/collections.rs",
        "crates/catalog-store/src/file_type.rs",
        "crates/catalog-store/src/geometry.rs",
        "crates/catalog-store/src/rename.rs",
        "crates/catalog-store/src/scan.rs",
        "crates/catalog-store/src/schema.rs",
        "crates/catalog-store/src/search.rs",
        "crates/catalog-store/src/storage.rs",
        "crates/catalog-store/src/legacy_board_bench.rs",
        "Cargo.lock",
    ] {
        hash.update(path.as_bytes());
        hash.update(std::fs::read(workspace.join(path))?);
    }
    let git = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()?;
    if !git.status.success() {
        return Err("git SHA unavailable".into());
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"legacy-canvas-layout","phase":phase,"releaseBuild":true,"gitSha":String::from_utf8(git.stdout)?.trim(),"gitDirty":true,"sourceFingerprint":format!("{:x}",hash.finalize()),"machine":machine,"generatedAtUnixMs":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis(),"hostWorkloadsControlled":false,"scenarios":scenarios});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
