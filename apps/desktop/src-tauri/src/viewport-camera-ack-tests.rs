use super::*;
use catalog_store::{
    BoardCamera, BoardCommand, BoardNodeId, BoardNodeMutation, BoardTransform, CanvasRect, CatalogStore,
};
type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(super) fn camera() -> Camera {
    Camera {
        viewport_px: glam::Vec2::splat(800.0),
        ..Camera::default()
    }
}

pub(super) fn fixture(count: usize) -> Result<(CatalogStore, BoardWindow), Box<dyn std::error::Error>> {
    let mut store = CatalogStore::open_in_memory(false)?;
    let id = Uuid::new_v4();
    store.apply_board_operation(
        id,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument {
            name: "Fixture".into(),
        },
        1,
    )?;
    let mut remaining = count;
    while remaining > 0 {
        let size = remaining.min(256);
        let mutations = (0..size)
            .map(|_| {
                Ok(BoardNodeMutation::AddNote {
                    id: BoardNodeId::new(Uuid::new_v4())?,
                    text: "Synthetic".into(),
                    parent: None,
                    transform: BoardTransform {
                        rect: CanvasRect::new(0.0, 0.0, 20.0, 10.0)?,
                        rotation_degrees: 0.0,
                        crop: None,
                    },
                })
            })
            .collect::<Result<Vec<_>, catalog_store::CatalogError>>()?;
        let revision = store.board_document(id)?.revision;
        store.apply_board_operation(
            id,
            revision,
            Uuid::new_v4(),
            &BoardCommand::EditNodes { mutations },
            1,
        )?;
        remaining -= size;
    }
    let window = BoardWindow::new(BoardContext {
        id,
        revision: store.board_document(id)?.revision,
        scope_generation: 1,
    });
    Ok((store, window))
}

pub(super) fn page(store: &mut CatalogStore, window: &mut BoardWindow) -> TestResult {
    let request = window.request(camera()).ok_or("missing page request")?;
    let page = store.board_viewport_page(
        request.context.id,
        request.context.revision,
        request.bounds,
        request.cursor.as_ref(),
        request.limit,
    )?;
    if request.cursor.is_none() {
        window.overview =
            Some(store.board_overview(request.context.id, request.context.revision, request.bounds, 8, 8)?);
    }
    assert!(window.accept(&request, page));
    Ok(())
}

pub(super) fn save(
    store: &mut CatalogStore,
    context: BoardContext,
) -> Result<catalog_store::BoardOperationReceipt, catalog_store::CatalogError> {
    store.apply_board_operation(
        context.id,
        context.revision,
        Uuid::new_v4(),
        &BoardCommand::SaveCamera {
            camera: BoardCamera::new(40.0, 25.0, 1.0)?,
        },
        2,
    )
}

#[test]
fn camera_ack_keeps_completed_geometry_overview_and_preview_deduplication() -> TestResult {
    let (mut store, mut window) = fixture(1)?;
    page(&mut store, &mut window)?;
    let saved = window.context;
    let nodes = window.nodes.clone();
    let overview = window.overview.clone().ok_or("missing overview")?;
    let coverage = window.bounds;
    let preview = (Uuid::new_v4(), Uuid::new_v4(), 0, 160);
    window.requested_previews.insert(preview);
    let receipt = save(&mut store, saved)?;
    assert!(window.acknowledge_camera_revision(saved, receipt.current_revision, receipt.camera_revision));
    assert_eq!(window.nodes, nodes);
    assert_eq!(window.bounds, coverage);
    let mut expected = overview;
    expected.revision = receipt.current_revision;
    assert_eq!(window.overview, Some(expected));
    assert!(window.requested_previews.contains(&preview));
    assert!(!window.loading());
    assert!(window.request(camera()).is_none());
    Ok(())
}

#[test]
fn unchanged_camera_ack_keeps_an_in_flight_page_valid() -> TestResult {
    let (_, mut window) = fixture(1)?;
    let pending = window.request(camera()).ok_or("missing request")?;
    assert!(window.acknowledge_camera_revision(window.context, window.context.revision, None));
    assert!(window.accepts(&pending));
    assert!(window.request(camera()).is_none());
    Ok(())
}

#[test]
fn camera_ack_continues_partial_paging_with_a_verified_cursor_and_rejects_late_pages() -> TestResult {
    let (mut store, mut window) = fixture(300)?;
    page(&mut store, &mut window)?;
    assert_eq!(window.nodes.len(), 256);
    let saved = window.context;
    let pending = window.request(camera()).ok_or("missing second request")?;
    let obsolete = store.board_viewport_page(
        saved.id,
        saved.revision,
        pending.bounds,
        pending.cursor.as_ref(),
        pending.limit,
    )?;
    let receipt = save(&mut store, saved)?;
    assert!(window.acknowledge_camera_revision(saved, receipt.current_revision, receipt.camera_revision));
    assert_eq!(window.nodes.len(), 256);
    assert!(!window.accept(&pending, obsolete));
    assert!(
        !window.fail(&pending),
        "a late failure must not poison the new revision"
    );
    let next = window
        .request(camera())
        .ok_or("paging stranded after camera save")?;
    assert!(next.cursor.is_some(), "accepted first page must not be reread");
    let page = store.board_viewport_page(
        saved.id,
        receipt.current_revision,
        next.bounds,
        next.cursor.as_ref(),
        next.limit,
    )?;
    assert_eq!(page.nodes.len(), 44);
    assert!(window.accept(&next, page));
    assert_eq!(window.nodes.len(), 300);
    assert!(!window.loading());
    Ok(())
}

#[test]
fn camera_ack_rejects_deleted_windows_and_old_fit_results_without_discarding_applied_fit() -> TestResult {
    let (mut store, mut window) = fixture(1)?;
    page(&mut store, &mut window)?;
    let saved = window.context;
    let fit = window.begin_fit();
    window.mark_fit_applied(fit);
    let refresh = window.fit_refresh;
    let receipt = save(&mut store, saved)?;
    assert!(window.acknowledge_camera_revision(saved, receipt.current_revision, receipt.camera_revision));
    assert!(!window.accepts_fit(fit));
    assert_eq!(window.fit_refresh, refresh);
    assert_eq!(window.nodes.len(), 1);
    window.prepare_fit_window(true);
    assert_eq!(window.fit_refresh, refresh);
    window.prepare_fit_window(false);
    assert!(window.fit_refresh.is_none());
    assert!(window.request(camera()).is_some());
    window.set_revision(receipt.current_revision, true);
    assert!(!window.acknowledge_camera_revision(window.context, receipt.current_revision, None));
    assert!(window.deleted);
    Ok(())
}

#[test]
fn camera_ack_rejects_unproven_jumps_other_scopes_and_stale_revisions() -> TestResult {
    let (mut store, mut window) = fixture(1)?;
    page(&mut store, &mut window)?;
    let saved = window.context;
    let nodes = window.nodes.clone();
    assert!(!window.acknowledge_camera_revision(saved, saved.revision + 2, None));
    assert!(!window.acknowledge_camera_revision(saved, saved.revision - 1, None));
    let receipt = save(&mut store, saved)?;
    assert!(!window.acknowledge_camera_revision(
        BoardContext {
            scope_generation: 2,
            ..saved
        },
        receipt.current_revision,
        receipt.camera_revision
    ));
    assert!(!window.acknowledge_camera_revision(
        BoardContext {
            id: Uuid::new_v4(),
            ..saved
        },
        receipt.current_revision,
        receipt.camera_revision
    ));
    assert_eq!(window.context, saved);
    assert_eq!(window.nodes, nodes);
    assert!(window.acknowledge_camera_revision(saved, receipt.current_revision, receipt.camera_revision));
    let current = window.context;
    assert!(!window.acknowledge_camera_revision(saved, saved.revision, None));
    assert_eq!(window.context, current);
    assert_eq!(window.nodes, nodes);
    Ok(())
}

#[test]
fn camera_receipt_cannot_rebase_a_foreign_cursor_or_later_content_revision() -> TestResult {
    let (mut store, mut window) = fixture(300)?;
    page(&mut store, &mut window)?;
    let saved = window.context;
    let cursor = window.cursor.clone().ok_or("missing partial cursor")?;
    let receipt = save(&mut store, saved)?;
    let proof = receipt.camera_revision.ok_or("missing camera proof")?;
    let rebased = cursor
        .after_camera_save(proof)
        .ok_or("valid cursor not advanced")?;
    let (mut other_store, other) = fixture(1)?;
    let other_proof = save(&mut other_store, other.context)?
        .camera_revision
        .ok_or("missing other proof")?;
    assert!(cursor.after_camera_save(other_proof).is_none());
    let mutation = store.apply_board_operation(
        saved.id,
        receipt.current_revision,
        Uuid::new_v4(),
        &BoardCommand::Rename {
            name: "Changed".into(),
        },
        3,
    )?;
    assert!(mutation.camera_revision.is_none());
    let bounds = window.bounds.ok_or("missing bounds")?;
    assert!(
        store
            .board_viewport_page(saved.id, mutation.current_revision, bounds, Some(&rebased), 256)
            .is_err()
    );
    let replay = store.apply_board_operation(
        saved.id,
        saved.revision,
        receipt.operation_id,
        &BoardCommand::SaveCamera {
            camera: BoardCamera::new(40.0, 25.0, 1.0)?,
        },
        4,
    )?;
    assert!(replay.replayed && replay.camera_revision.is_none());
    Ok(())
}
