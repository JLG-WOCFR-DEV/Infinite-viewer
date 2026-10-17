use super::*;
use catalog_store::{BoardCommand, BoardNodeId, BoardNodeMutation, BoardTransform, CanvasRect, CatalogStore};
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn context() -> BoardContext {
    BoardContext {
        id: Uuid::new_v4(),
        revision: 0,
        scope_generation: 1,
    }
}
fn camera(x: f64) -> Camera {
    Camera {
        world_center: glam::DVec2::new(x, 0.0),
        viewport_px: glam::Vec2::splat(100.0),
        ..Camera::default()
    }
}
#[test]
fn obsolete_camera_document_scope_and_revision_pages_are_rejected() -> TestResult {
    let ctx = context();
    let mut window = BoardWindow::new(ctx);
    let first = window.request(camera(0.0)).ok_or("missing request")?;
    assert!(window.request(camera(1.0)).is_none());
    let next = window.request(camera(1000.0)).ok_or("missing replacement")?;
    assert!(!window.accept(
        &first,
        BoardViewportPage {
            revision: 0,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    assert!(!window.accept(
        &next,
        BoardViewportPage {
            revision: 1,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    assert!(window.accept(
        &next,
        BoardViewportPage {
            revision: 0,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    assert!(!window.loading());
    assert!(window.request(camera(1001.0)).is_none());
    let mut other = BoardWindow::new(BoardContext {
        scope_generation: 2,
        ..ctx
    });
    other.request(camera(1000.0));
    assert!(!other.accept(
        &next,
        BoardViewportPage {
            revision: 0,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    Ok(())
}
#[test]
fn later_fit_gesture_revision_and_scope_invalidate_pending_fit_results() {
    let mut window = BoardWindow::new(context());
    let first = window.begin_fit();
    assert!(window.accepts_fit(first));
    window.note_fit_input(
        ViewportInputEvent::PointerMove {
            x: 10.0,
            y: 10.0,
            dt_ms: 16.0,
        },
        false,
    );
    assert!(window.accepts_fit(first));
    window.note_fit_input(ViewportInputEvent::Tick { dt_ms: 16.0 }, false);
    assert!(window.accepts_fit(first));
    let second = window.begin_fit();
    assert!(!window.accepts_fit(first));
    assert!(window.accepts_fit(second));
    window.note_fit_input(
        ViewportInputEvent::PointerMove {
            x: 10.0,
            y: 10.0,
            dt_ms: 16.0,
        },
        true,
    );
    assert!(!window.accepts_fit(second));
    let third = window.begin_fit();
    window.set_revision(1, false);
    assert!(!window.accepts_fit(third));
    let fourth = window.begin_fit();
    window.resume_scope_after_failed_open(2);
    assert!(!window.accepts_fit(fourth));
    let fifth = window.begin_fit();
    window.set_revision(2, true);
    assert!(!window.accepts_fit(fifth));
}
#[test]
fn failed_open_resumes_active_scope_and_rejects_its_old_pending_page() -> TestResult {
    let mut window = BoardWindow::new(context());
    let old = window.request(camera(0.0)).ok_or("missing request")?;
    window.resume_scope_after_failed_open(2);
    assert!(!window.accepts(&old));
    let next = window.request(camera(1000.0)).ok_or("active scope stranded")?;
    assert_eq!(next.context.id, old.context.id);
    assert_eq!(next.context.revision, old.context.revision);
    assert_eq!(next.context.scope_generation, 2);
    assert!(window.accept(
        &next,
        BoardViewportPage {
            revision: 0,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    assert!(!window.loading());
    assert!(!window.error);
    Ok(())
}
#[test]
fn resident_geometry_is_bounded_and_truncated_cursors_do_not_start_unbounded_reads() -> TestResult {
    let mut store = CatalogStore::open_in_memory(false)?;
    let board = Uuid::new_v4();
    store.apply_board_operation(
        board,
        0,
        Uuid::new_v4(),
        &BoardCommand::CreateDocument { name: "Dense".into() },
        1,
    )?;
    for _ in 0..5 {
        let revision = store.board_document(board)?.revision;
        store.apply_board_operation(
            board,
            revision,
            Uuid::new_v4(),
            &BoardCommand::EditNodes {
                mutations: (0..256)
                    .map(|_| {
                        Ok(BoardNodeMutation::AddNote {
                            id: BoardNodeId::new(Uuid::new_v4())?,
                            text: "Dense".into(),
                            parent: None,
                            transform: BoardTransform {
                                rect: CanvasRect {
                                    x: 0.0,
                                    y: 0.0,
                                    width: 10.0,
                                    height: 10.0,
                                },
                                rotation_degrees: 0.0,
                                crop: None,
                            },
                        })
                    })
                    .collect::<Result<Vec<_>, catalog_store::CatalogError>>()?,
            },
            1,
        )?;
    }
    let revision = store.board_document(board)?.revision;
    let mut window = BoardWindow::new(BoardContext {
        id: board,
        revision,
        scope_generation: 1,
    });
    let mut pages = 0;
    while let Some(request) = window.request(camera(0.0)) {
        let page = store.board_viewport_page(
            board,
            revision,
            request.bounds,
            request.cursor.as_ref(),
            request.limit,
        )?;
        assert!(window.accept(&request, page));
        pages += 1;
    }
    assert_eq!(pages, 4);
    assert_eq!(window.nodes.len(), MAX_BOARD_RESIDENT_NODES);
    assert!(window.truncated);
    assert!(window.request(camera(1.0)).is_none());
    let zoomed = Camera {
        log2_zoom: 4.0,
        ..camera(0.0)
    };
    let refined = window
        .request(zoomed)
        .ok_or("wide truncated coverage did not refine on zoom")?;
    assert!(refined.cursor.is_none());
    assert!(window.nodes.is_empty());
    assert!(!window.truncated);
    window.refresh();
    assert!(
        window.loading(),
        "Invalidated coverage must stop reporting ready immediately"
    );
    assert!(window.request(camera(0.0)).is_some());
    Ok(())
}

#[test]
fn settled_fit_refreshes_geometry_and_preview_lod_even_inside_cached_coverage() -> TestResult {
    let mut window = BoardWindow::new(context());
    let old = window.request(camera(0.0)).ok_or("missing initial window")?;
    assert!(window.accept(
        &old,
        BoardViewportPage {
            revision: 0,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    let fit = window.begin_fit();
    window.mark_fit_applied(fit);
    assert!(
        window.loading(),
        "A settled fit cannot appear ready until the final coverage refresh runs"
    );
    window.prepare_fit_window(true);
    assert!(window.request(camera(1.0)).is_none());
    window.prepare_fit_window(false);
    let fresh = window
        .request(camera(1.0))
        .ok_or("fit completion did not refine native window")?;
    assert!(!window.accepts(&old));
    assert!(window.accept(
        &fresh,
        BoardViewportPage {
            revision: 0,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    window.prepare_fit_window(false);
    assert!(window.request(camera(1.0)).is_none());
    Ok(())
}

#[test]
fn detailed_media_is_unique_bounded_and_can_refine_without_changing_instance_geometry() -> TestResult {
    let mut window = BoardWindow::new(context());
    let shared = Uuid::new_v4();
    let location = Uuid::new_v4();
    for index in 0..200_u32 {
        let asset = if index < 100 { shared } else { Uuid::new_v4() };
        window.nodes.push(BoardViewportNode {
            node: catalog_store::BoardNode {
                id: BoardNodeId::new(Uuid::new_v4())?,
                parent: None,
                kind: catalog_store::BoardNodeKind::Asset,
                transform: BoardTransform {
                    rect: CanvasRect {
                        x: f64::from(index) * 10.0,
                        y: 0.0,
                        width: 10.0,
                        height: 10.0,
                    },
                    rotation_degrees: 0.0,
                    crop: None,
                },
                z_order: i64::from(index),
                locked: false,
                collapsed: false,
                text: None,
                asset_id: Some(asset),
                location_key: Some(location),
            },
            resource: Some(catalog_store::BoardViewportResource {
                asset_id: asset,
                location_key: location,
                root_id: Uuid::new_v4(),
                width: Some(100),
                height: Some(100),
                geometry_revision: 0,
                quarter_turns: 0,
                straighten_degrees: 0.0,
                crop: [0.0, 0.0, 1.0, 1.0],
            }),
        });
    }
    let before = window.nodes.clone();
    let requests = window.take_preview_requests(camera(0.0));
    assert_eq!(requests.len(), 64);
    let unique = requests
        .iter()
        .map(|(r, _)| (r.asset_id, r.location_key))
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(unique.len(), 64);
    assert!(window.take_preview_requests(camera(0.0)).is_empty());
    let zoomed = Camera {
        log2_zoom: 8.0,
        ..camera(0.0)
    };
    assert_eq!(window.take_preview_requests(zoomed).len(), 64);
    assert_eq!(window.nodes, before);
    Ok(())
}

#[test]
fn unchanged_document_scene_preserves_coverage_and_rejects_stale_contexts() -> TestResult {
    let ctx = context();
    let mut window = BoardWindow::new(ctx);
    let request = window.request(camera(0.0)).ok_or("missing initial request")?;
    assert!(window.accept(
        &request,
        BoardViewportPage {
            revision: ctx.revision,
            nodes: vec![],
            scanned_candidates: 0,
            next: None,
        }
    ));
    assert!(window.scene_is_current(ctx.id, ctx.revision, ctx.scope_generation));
    assert!(!window.loading());
    assert!(window.request(camera(0.0)).is_none());
    assert!(!window.scene_is_current(Uuid::new_v4(), ctx.revision, ctx.scope_generation));
    assert!(!window.scene_is_current(ctx.id, ctx.revision + 1, ctx.scope_generation));
    assert!(!window.scene_is_current(ctx.id, ctx.revision, ctx.scope_generation + 1));
    window.set_revision(ctx.revision + 1, true);
    assert!(!window.scene_is_current(ctx.id, ctx.revision + 1, ctx.scope_generation));
    Ok(())
}

#[test]
fn unchanged_revision_rescope_keeps_loaded_geometry_and_refuses_old_pending_work() -> TestResult {
    let ctx = context();
    let mut window = BoardWindow::new(ctx);
    let old = window.request(camera(0.0)).ok_or("missing initial request")?;
    let id = BoardNodeId::new(Uuid::new_v4())?;
    let node = BoardViewportNode {
        node: catalog_store::BoardNode {
            id,
            kind: catalog_store::BoardNodeKind::Note,
            parent: None,
            transform: BoardTransform {
                rect: CanvasRect::new(0.0, 0.0, 10.0, 10.0)?,
                rotation_degrees: 0.0,
                crop: None,
            },
            z_order: 0,
            locked: false,
            collapsed: false,
            text: Some("Synthetic".into()),
            asset_id: None,
            location_key: None,
        },
        resource: None,
    };
    assert!(window.accept(
        &old,
        BoardViewportPage {
            revision: 0,
            nodes: vec![node],
            scanned_candidates: 1,
            next: None
        }
    ));
    let coverage = window.bounds;
    let fit = window.begin_fit();
    let new_context = BoardContext {
        scope_generation: ctx.scope_generation + 1,
        ..ctx
    };
    window.rescope(new_context);
    assert_eq!(window.nodes[0].node.id, id);
    assert_eq!(window.bounds, coverage);
    assert!(!window.loading());
    assert!(!window.accepts_fit(fit));
    assert!(window.request(camera(0.0)).is_none());

    let mut pending = BoardWindow::new(ctx);
    let obsolete = pending.request(camera(0.0)).ok_or("missing old pending page")?;
    pending.rescope(new_context);
    assert!(!pending.accepts(&obsolete));
    let replacement = pending
        .request(camera(0.0))
        .ok_or("old pending page stranded current loading")?;
    assert_eq!(replacement.context, new_context);
    assert!(pending.accept(
        &replacement,
        BoardViewportPage {
            revision: 0,
            nodes: vec![],
            scanned_candidates: 0,
            next: None
        }
    ));
    assert!(!pending.loading());
    Ok(())
}
#[test]
fn rescoping_a_failed_window_requests_new_coverage() -> TestResult {
    let ctx = context();
    let mut window = BoardWindow::new(ctx);
    let failed = window.request(camera(0.0)).ok_or("missing initial request")?;
    assert!(window.fail(&failed));
    assert!(window.error);
    window.rescope(ctx);
    assert!(!window.error);
    assert!(window.loading());
    assert!(window.request(camera(0.0)).is_some());
    Ok(())
}

#[test]
fn activation_acknowledgement_is_idempotent_and_bound_to_one_native_installation() -> TestResult {
    let context = context();
    let activation = Uuid::new_v4();
    let mut window = BoardWindow::new(context);
    window.set_session_activation(activation);
    assert!(window.needs_session_activation(context.id).is_err());
    window.rescope(BoardContext {
        scope_generation: 2,
        ..context
    });
    window.set_revision(1, false);
    assert!(window.acknowledge_session_activation(Uuid::new_v4()).is_err());
    assert!(window.needs_session_activation(context.id).is_err());
    window.acknowledge_session_activation(activation)?;
    window.acknowledge_session_activation(activation)?;
    assert!(!window.needs_session_activation(context.id)?);
    assert!(window.needs_session_activation(Uuid::new_v4())?);
    window.set_revision(2, true);
    assert!(window.needs_session_activation(context.id)?);
    let mut replacement = BoardWindow::new(context);
    replacement.set_session_activation(Uuid::new_v4());
    assert!(replacement.acknowledge_session_activation(activation).is_err());
    Ok(())
}
