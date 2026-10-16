use std::path::PathBuf;

use catalog_store::BrowseSort;
use library_scanner::{ScanOptions, scan_root};

use super::*;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

struct Fixture {
    directory: tempfile::TempDir,
    store: CatalogStore,
    context: SourceQueryRenameContext,
    ids: Vec<String>,
    roots: Vec<Uuid>,
    paths: Vec<PathBuf>,
}

fn fixture() -> TestResult<Fixture> {
    let directory = tempfile::tempdir()?;
    let mut store = CatalogStore::open_in_memory(true)?;
    let mut roots = Vec::new();
    let mut paths = Vec::new();
    for name in ["first", "second"] {
        let path = directory.path().join(name);
        std::fs::create_dir(&path)?;
        image::ImageBuffer::from_pixel(7, 5, image::Rgba([11_u8, 23, 37, 255]))
            .save(path.join("before.png"))?;
        roots.push(
            store
                .apply_scan_report(&scan_root(&path, ScanOptions::default())?)?
                .root_id,
        );
        paths.push(path);
    }
    store.choose_sources(&[(roots[0], "First".into()), (roots[1], "Second".into())], 1)?;
    let query = store.create_source_query(&roots, 1)?;
    let page = store.source_query_page(
        query.query_id,
        query.revision,
        &BrowseClassificationFilter::default(),
        BrowseSort::default(),
        0,
        2,
    )?;
    let ids = page
        .items
        .iter()
        .rev()
        .map(|item| item.item_id.to_string())
        .collect();
    Ok(Fixture {
        directory,
        store,
        context: SourceQueryRenameContext {
            query_id: query.query_id,
            expected_revision: query.revision,
        },
        ids,
        roots,
        paths,
    })
}

fn request(fixture: &Fixture) -> QueryRenamePreviewRequest {
    QueryRenamePreviewRequest {
        query_id: fixture.context.query_id.to_string(),
        expected_revision: fixture.context.expected_revision.to_string(),
        item_ids: fixture.ids.clone(),
        filter: QueryRenameFilter {
            minimum_rating: None,
            favorite_only: false,
            label: None,
        },
        sort: QueryRenameSort {
            field: BrowseSortFieldPayload::Name,
            direction: BrowseSortDirectionPayload::Asc,
        },
        template: ["after-", "{seq:00}", ".", "{ext}"].concat(),
    }
}

fn preview(fixture: &mut Fixture, registry: &mut PreviewRegistry) -> TestResult<(Uuid, PreviewBinding)> {
    let input = request(fixture);
    let prepared = prepare_preview(&mut fixture.store, input).map_err(|_| "preview rejected")?;
    let result = register_preview(registry, prepared).map_err(|_| "registration rejected")?;
    assert_eq!(result.entry_count, 2);
    assert_eq!(result.entries[0].root_id, fixture.roots[1].to_string());
    assert_eq!(result.entries[1].root_id, fixture.roots[0].to_string());
    assert_eq!(result.entries[0].target_name, "after-01.png");
    assert_eq!(result.entries[1].target_name, "after-02.png");
    assert!(serde_json::to_value(&result)?.get("rootId").is_none());
    Ok((
        Uuid::parse_str(&result.preview_token)?,
        PreviewBinding {
            context: fixture.context,
            operation_id: Uuid::parse_str(&result.operation_id)?,
            plan_hash: hash(&result.plan_hash).map_err(|_| "invalid hash")?,
        },
    ))
}

fn confirm(
    fixture: &mut Fixture,
    registry: &mut PreviewRegistry,
    token: Uuid,
    binding: PreviewBinding,
    interrupt: bool,
) -> CommandResult<QueryRenameMutationResult> {
    let prepared = registry.authorize(token, binding, Instant::now())?;
    execute_confirmation(&mut fixture.store, prepared, binding, interrupt)
}

#[test]
fn one_query_capability_executes_replays_and_undoes_a_real_two_folder_batch_in_selection_order()
-> TestResult<()> {
    let mut fixture = fixture()?;
    let bytes = std::fs::read(fixture.paths[0].join("before.png"))?;
    let mut registry = PreviewRegistry::default();
    let (token, binding) = preview(&mut fixture, &mut registry)?;
    let foreign = PreviewBinding {
        context: SourceQueryRenameContext {
            query_id: Uuid::new_v4(),
            ..binding.context
        },
        ..binding
    };
    assert!(registry.authorize(token, foreign, Instant::now()).is_err());
    for changed in [
        PreviewBinding {
            operation_id: Uuid::new_v4(),
            ..binding
        },
        PreviewBinding {
            plan_hash: [0; 32],
            ..binding
        },
        PreviewBinding {
            context: SourceQueryRenameContext {
                expected_revision: binding.context.expected_revision + 1,
                ..binding.context
            },
            ..binding
        },
    ] {
        assert!(registry.authorize(token, changed, Instant::now()).is_err());
    }
    let first =
        confirm(&mut fixture, &mut registry, token, binding, false).map_err(|_| "execute rejected")?;
    let replay =
        confirm(&mut fixture, &mut registry, token, binding, false).map_err(|_| "replay rejected")?;
    assert_eq!(first, replay);
    assert_eq!(first.state, "completed");
    assert!(
        crate::rename_commands::validate_root_replay_owner(&fixture.store, binding.operation_id).is_err()
    );
    assert_eq!(std::fs::read(fixture.paths[1].join("after-01.png"))?, bytes);
    assert_eq!(std::fs::read(fixture.paths[0].join("after-02.png"))?, bytes);
    let query = fixture.store.source_query(binding.context.query_id)?;
    let context = SourceQueryRenameContext {
        query_id: query.query_id,
        expected_revision: query.revision,
    };
    let undo = prepare_source_query_batch_rename_undo(
        &mut fixture.store,
        context,
        binding.operation_id,
        Uuid::new_v4(),
        30,
    )?;
    let result = register_preview(&mut registry, undo).map_err(|_| "Undo registration rejected")?;
    let undo_binding = PreviewBinding {
        context,
        operation_id: Uuid::parse_str(&result.operation_id)?,
        plan_hash: hash(&result.plan_hash).map_err(|_| "invalid Undo hash")?,
    };
    let undone = confirm(
        &mut fixture,
        &mut registry,
        Uuid::parse_str(&result.preview_token)?,
        undo_binding,
        false,
    )
    .map_err(|_| "Undo rejected")?;
    assert_eq!(undone.state, "completed");
    assert_eq!(std::fs::read(fixture.paths[0].join("before.png"))?, bytes);
    assert_eq!(std::fs::read(fixture.paths[1].join("before.png"))?, bytes);
    Ok(())
}

#[test]
fn durable_query_resume_survives_source_removal_and_rejects_changed_hash_or_foreign_owner() -> TestResult<()>
{
    let mut fixture = fixture()?;
    let mut registry = PreviewRegistry::default();
    let (token, binding) = preview(&mut fixture, &mut registry)?;
    assert!(confirm(&mut fixture, &mut registry, token, binding, true).is_err());
    let current = status(&fixture.store, binding.context.query_id, binding.operation_id)
        .map_err(|_| "missing durable operation")?;
    let resume = resume_binding(
        &fixture.store,
        binding.context.query_id,
        binding.operation_id,
        current.revision,
    )
    .map_err(|_| "resume rejected")?;
    assert!(
        resume_binding(
            &fixture.store,
            Uuid::new_v4(),
            binding.operation_id,
            current.revision
        )
        .is_err()
    );
    fixture.store.remove_chosen_source(fixture.roots[0], 40)?;
    fixture.store.remove_chosen_source(fixture.roots[1], 41)?;
    assert!(
        resume_operation(
            &mut fixture.store,
            ResumeBinding {
                plan_hash: [0; 32],
                ..resume
            }
        )
        .is_err()
    );
    let resumed =
        resume_operation(&mut fixture.store, resume).map_err(|_| "resume failed after source removal")?;
    assert_eq!(resumed.state, "completed");
    assert_eq!(
        resume_operation(&mut fixture.store, resume).map_err(|_| "resume replay rejected")?,
        resumed
    );
    assert!(fixture.paths[1].join("after-01.png").is_file());
    Ok(())
}

#[test]
fn stale_query_confirmation_preserves_originals_and_has_no_durable_operation() -> TestResult<()> {
    let mut fixture = fixture()?;
    let mut registry = PreviewRegistry::default();
    let (token, binding) = preview(&mut fixture, &mut registry)?;
    fixture.store.remove_chosen_source(fixture.roots[1], 50)?;
    assert!(confirm(&mut fixture, &mut registry, token, binding, false).is_err());
    assert!(
        fixture
            .store
            .rename_operation_owner(binding.operation_id)?
            .is_none()
    );
    for path in fixture.paths {
        assert!(path.join("before.png").is_file());
    }
    Ok(())
}

#[test]
fn aggregate_mutation_payloads_reject_legacy_fields_and_invalid_context_before_io() -> TestResult<()> {
    let fixture = fixture()?;
    let valid = serde_json::json!({"queryId":fixture.context.query_id,"expectedRevision":fixture.context.expected_revision.to_string(),"itemIds":fixture.ids,"filter":{"minimumRating":null,"favoriteOnly":false,"label":null},"sort":{"field":"name","direction":"asc"},"template":"after.{ext}"});
    for field in ["rootId", "selections", "absolutePath"] {
        let mut extra = valid.clone();
        extra[field] = serde_json::json!("foreign");
        assert!(serde_json::from_value::<QueryRenamePreviewRequest>(extra).is_err());
    }
    let mut request = serde_json::from_value::<QueryRenamePreviewRequest>(valid)?;
    request.item_ids = vec![Uuid::new_v4().to_string(); MAX_SELECTION + 1];
    assert!(validate_preview_input(&request).is_err());
    request.item_ids.truncate(1);
    request.expected_revision = "01".into();
    assert!(validate_preview_input(&request).is_err());
    assert!(hash(&"A".repeat(64)).is_err());
    assert!(hash(&"0".repeat(63)).is_err());
    Ok(())
}

#[test]
fn native_preview_resolves_all_5001_display_items_across_the_catalogue_page_limit() -> TestResult<()> {
    let mut fixture = fixture()?;
    let path = fixture.directory.path().join("large");
    std::fs::create_dir(&path)?;
    let bytes = std::fs::read(fixture.paths[0].join("before.png"))?;
    for index in 0..5001 {
        std::fs::write(path.join(format!("source-{index:04}.png")), &bytes)?;
    }
    let root = fixture
        .store
        .apply_scan_report(&scan_root(&path, ScanOptions::default())?)?
        .root_id;
    fixture.store.choose_sources(&[(root, "Large".into())], 70)?;
    let query = fixture.store.create_source_query(&[root], 70)?;
    let mut ids = Vec::new();
    for offset in [0, 5000] {
        let page = fixture.store.source_query_page(
            query.query_id,
            query.revision,
            &BrowseClassificationFilter::default(),
            BrowseSort::default(),
            offset,
            5000,
        )?;
        ids.extend(page.items.into_iter().map(|item| item.item_id.to_string()));
    }
    let mut input = request(&fixture);
    input.query_id = query.query_id.to_string();
    input.expected_revision = query.revision.to_string();
    input.item_ids = ids;
    let prepared = prepare_preview(&mut fixture.store, input).map_err(|_| "complete selection rejected")?;
    assert_eq!(prepared.entries().len(), 5001);
    assert_eq!(prepared.entries()[5000].source_name, "source-5000.png");
    assert_eq!(prepared.entries()[5000].target_name, "after-5001.png");
    assert!(path.join("source-5000.png").is_file());
    Ok(())
}
