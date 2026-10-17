use super::*;
pub fn context() -> BoardContext {
    BoardContext {
        id: uuid::Uuid::from_u128(1),
        revision: 1,
        scope_generation: 1,
    }
}
pub fn note(key: u128, rect: [f64; 4]) -> SceneAsset {
    SceneAsset {
        grid_rect: None,
        asset_key: key,
        media_key: key,
        layout_index: 0,
        resident: false,
        aspect_ratio: 1.0,
        color_seed: 0,
        quarter_turns: 0,
        straighten_degrees: 0.0,
        crop_rect: [0.0, 0.0, 1.0, 1.0],
        crop_editing: false,
        canvas_rect: Some(rect),
        canvas_rotation_degrees: 0.0,
        selected: false,
        active: false,
    }
}
pub fn camera() -> Camera {
    Camera {
        viewport_px: glam::Vec2::splat(512.0),
        ..Camera::default()
    }
}
fn keys(plan: &Plan) -> Vec<u128> {
    plan.tiles.iter().map(|tile| tile.gpu.key).collect()
}

#[test]
fn layout_scales_with_objects_and_translations_keep_raster_identity() -> Result<(), String> {
    let content = HashMap::from([(7, Content::new("Été — note"))]);
    let a = plan(
        context(),
        camera(),
        false,
        &[note(7, [-160.0, -90.0, 320.0, 180.0])],
        &content,
    )?;
    assert!(!a.tiles.is_empty());
    assert!(a.tiles.iter().all(|tile| {
        tile.request
            .note_size
            .iter()
            .zip([320.0, 180.0])
            .all(|(a, b)| (a - b).abs() < f32::EPSILON)
    }));
    let mut moved_camera = camera();
    moved_camera.world_center = glam::DVec2::new(1000.0, -2000.0);
    let b = plan(
        context(),
        moved_camera,
        false,
        &[note(7, [840.0, -2090.0, 320.0, 180.0])],
        &content,
    )?;
    assert_eq!(keys(&a), keys(&b));
    let scaled_camera = Camera {
        log2_zoom: -1.0,
        ..camera()
    };
    let c = plan(
        context(),
        scaled_camera,
        false,
        &[note(7, [-320.0, -180.0, 640.0, 360.0])],
        &content,
    )?;
    assert_eq!(keys(&a), keys(&c));
    Ok(())
}
#[test]
fn document_revision_scope_theme_and_content_have_distinct_keys() -> Result<(), String> {
    let assets = [note(7, [-160.0, -90.0, 320.0, 180.0])];
    let contents = HashMap::from([(7, Content::new("ancienne"))]);
    let original = plan(context(), camera(), false, &assets, &contents)?;
    for ctx in [
        BoardContext {
            id: uuid::Uuid::from_u128(2),
            ..context()
        },
        BoardContext {
            revision: 2,
            ..context()
        },
        BoardContext {
            scope_generation: 2,
            ..context()
        },
    ] {
        let changed = plan(ctx, camera(), false, &assets, &contents)?;
        assert_ne!(changed.scope, original.scope);
        assert!(keys(&original).iter().all(|key| !keys(&changed).contains(key)));
    }
    assert_ne!(
        keys(&original),
        keys(&plan(context(), camera(), true, &assets, &contents)?)
    );
    assert_ne!(
        keys(&original),
        keys(&plan(
            context(),
            camera(),
            false,
            &assets,
            &HashMap::from([(7, Content::new("nouvelle"))])
        )?)
    );
    Ok(())
}
#[test]
fn rotated_distant_regions_cover_visible_note_points_with_integral_gutters() -> Result<(), String> {
    let contents = HashMap::from([(7, Content::new("régions"))]);
    let center = [900_000_000.125, -900_000_000.25];
    let rect = [center[0] - 160.0, center[1] - 90.0, 320.0, 180.0];
    let assets = [SceneAsset {
        canvas_rotation_degrees: 45.0,
        ..note(7, rect)
    }];
    let camera = Camera {
        world_center: glam::DVec2::from_array(center),
        viewport_px: glam::Vec2::splat(128.0),
        dpi_scale: 2.0,
        ..camera()
    };
    let plan = plan(context(), camera, false, &assets, &contents)?;
    for tile in &plan.tiles {
        tile.request.validate().map_err(|e| e.to_string())?;
        assert!(tile.request.origin_px.iter().all(|v| v.fract() == 0.0));
        assert!(tile.gpu.size_px.iter().all(|edge| *edge <= 128));
    }
    for x in (0_u16..128).step_by(8) {
        for y in (0_u16..128).step_by(8) {
            let world = camera
                .screen_to_world(glam::Vec2::new(f32::from(x), f32::from(y)))
                .to_array();
            let point = Geometry::new(rect, 45.0).local_point(world);
            if point[0] < 0.0 || point[0] >= 320.0 || point[1] < 0.0 || point[1] >= 180.0 {
                continue;
            }
            let normalized = [point[0] / 320.0, point[1] / 180.0];
            assert!(plan.tiles.iter().any(|tile| {
                let [x, y, width, height] = tile.gpu.local_rect;
                normalized[0] >= x
                    && normalized[0] <= x + width
                    && normalized[1] >= y
                    && normalized[1] <= y + height
            }));
        }
    }
    Ok(())
}
#[test]
fn dense_notes_reduce_resolution_without_omitting_nodes_and_occlusion_is_exact() -> Result<(), String> {
    let assets = (0..1024_u32)
        .map(|index| {
            note(
                u128::from(index + 1),
                [
                    f64::from(index % 32) * 128.0 - 2048.0,
                    f64::from(index / 32) * 128.0 - 2048.0,
                    80.0,
                    40.0,
                ],
            )
        })
        .collect::<Vec<_>>();
    let contents = assets
        .iter()
        .map(|asset| (asset.asset_key, Content::new("note")))
        .collect();
    let plan = plan(
        context(),
        Camera {
            viewport_px: glam::Vec2::splat(4096.0),
            ..camera()
        },
        false,
        &assets,
        &contents,
    )?;
    assert!(plan.reduced);
    assert_eq!(
        plan.tiles
            .iter()
            .map(|tile| tile.gpu.node_key)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        1024
    );
    let overlap = assets
        .iter()
        .map(|asset| note(asset.asset_key, [-160.0, -90.0, 320.0, 180.0]))
        .collect::<Vec<_>>();
    let visible = super::plan(context(), camera(), false, &overlap, &contents)?;
    assert!(visible.tiles.iter().all(|tile| tile.gpu.node_key == 1024));
    assert!(!visible.tiles.is_empty());
    Ok(())
}
#[test]
fn empty_tiny_offscreen_notes_and_unrepresentable_pressure_are_explicit() -> Result<(), String> {
    let contents = HashMap::from([
        (1, Content::new("")),
        (2, Content::new("minuscule")),
        (3, Content::new("loin")),
    ]);
    let assets = [
        note(1, [-160.0, -90.0, 320.0, 180.0]),
        note(2, [200.0, 200.0, 1.0, 1.0]),
        note(3, [1.0e8, 1.0e8, 320.0, 180.0]),
    ];
    assert!(
        plan(context(), camera(), false, &assets, &contents)?
            .tiles
            .is_empty()
    );
    let massive = Camera {
        viewport_px: glam::Vec2::splat(1.0e9),
        ..camera()
    };
    assert!(
        plan(
            context(),
            massive,
            false,
            &[note(3, [-40.0, -5.0e8, 80.0, 1.0e9])],
            &contents
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn bounding_box_containment_cannot_hide_exposed_rotated_corners() {
    for center in [[0.0, 0.0], [900_000_000.125, -900_000_000.25]] {
        let lower = Geometry::new([center[0] - 90.0, center[1] - 90.0, 180.0, 180.0], 0.0);
        let diamond = Geometry::new([center[0] - 100.0, center[1] - 100.0, 200.0, 200.0], 45.0);
        assert!(!fully_covered(&lower, [0.0, 0.0, 1.0, 1.0], &[Some(diamond)]));
        assert!(fully_covered(&lower, [0.3, 0.3, 0.4, 0.4], &[Some(diamond)]));
        let remote = Geometry::new([center[0] + 1000.0, center[1], 180.0, 180.0], 45.0);
        assert!(!fully_covered(&lower, [0.0, 0.0, 1.0, 1.0], &[Some(remote)]));
    }
}

fn fully_covered(note: &Geometry, local: [f64; 4], later: &[Option<Geometry>]) -> bool {
    let mut all = vec![Some(*note)];
    all.extend_from_slice(later);
    Candidates::prepare(0, note, &all).is_none_or(|candidates| candidates.covers(note, local, &all))
}
#[test]
fn planner_refuses_an_unbounded_resident_set_before_building_candidate_masks() {
    let assets = vec![note(7, [-160.0, -90.0, 320.0, 180.0]); MAX_BOARD_RESIDENT_NODES + 1];
    assert!(plan(context(), camera(), false, &assets, &HashMap::new()).is_err());
}
