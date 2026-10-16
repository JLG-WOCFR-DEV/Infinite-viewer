use super::*;
#[test]
fn overview_hit_uses_screen_radius_filters_invisible_singletons_and_preserves_miss_intent() {
    let context = BoardContext {
        id: Uuid::new_v4(),
        revision: 0,
        scope_generation: 1,
    };
    let mut window = BoardWindow::new(context);
    let bounds = BoardSpatialBounds {
        min_x: -50.0,
        max_x: 50.0,
        min_y: -50.0,
        max_y: 50.0,
    };
    window.overview = Some(BoardOverview {
        revision: 0,
        bounds,
        columns: 1,
        rows: 1,
        visible_nodes: 2,
        scanned_candidates: 2,
        cells: vec![catalog_store::BoardOverviewCell {
            column: 0,
            row: 0,
            count: 2,
            non_image_count: 0,
            center: [0.0, 0.0],
            bounds,
            maximum_edge: 100.0,
        }],
    });
    let camera = Camera {
        viewport_px: glam::Vec2::splat(100.0),
        ..Camera::default()
    };
    assert_eq!(
        window
            .overview_region_at(camera, glam::Vec2::splat(50.0))
            .map(|c| c.count),
        Some(2)
    );
    let pending = window.begin_fit();
    assert!(
        window
            .overview_region_at(camera, glam::Vec2::splat(70.0))
            .is_none()
    );
    assert!(window.accepts_fit(pending));
    assert!(
        window
            .overview_region_at(camera, glam::Vec2::splat(f32::NAN))
            .is_none()
    );
    if let Some(overview) = &mut window.overview {
        overview.cells[0].count = 1;
    }
    assert!(
        window
            .overview_region_at(camera, glam::Vec2::splat(50.0))
            .is_none()
    );
    if let Some(overview) = &mut window.overview {
        overview.cells[0].non_image_count = 1;
    }
    assert!(
        window
            .overview_region_at(camera, glam::Vec2::splat(50.0))
            .is_some()
    );
}

#[test]
fn overlapping_bin_markers_reveal_the_whole_visible_cluster() -> Result<(), String> {
    let mut window = BoardWindow::new(BoardContext {
        id: Uuid::new_v4(),
        revision: 0,
        scope_generation: 1,
    });
    let region = BoardSpatialBounds {
        min_x: -50.0,
        max_x: 50.0,
        min_y: -50.0,
        max_y: 50.0,
    };
    window.overview = Some(BoardOverview {
        revision: 0,
        bounds: region,
        columns: 2,
        rows: 1,
        visible_nodes: 5,
        scanned_candidates: 5,
        cells: vec![
            catalog_store::BoardOverviewCell {
                column: 0,
                row: 0,
                count: 2,
                non_image_count: 0,
                center: [-0.02, 0.0],
                bounds: BoardSpatialBounds {
                    max_x: -0.001,
                    ..region
                },
                maximum_edge: 10.0,
            },
            catalog_store::BoardOverviewCell {
                column: 1,
                row: 0,
                count: 3,
                non_image_count: 0,
                center: [0.02, 0.0],
                bounds: BoardSpatialBounds {
                    min_x: 0.001,
                    ..region
                },
                maximum_edge: 10.0,
            },
        ],
    });
    let camera = Camera {
        viewport_px: glam::Vec2::splat(100.0),
        ..Camera::default()
    };
    let hit = window
        .overview_region_at(camera, glam::Vec2::splat(50.0))
        .ok_or("cluster hit missing")?;
    assert_eq!(hit.count, 5);
    assert_eq!(hit.bounds, region);
    Ok(())
}
