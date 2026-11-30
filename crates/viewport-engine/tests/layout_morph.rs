//! The v2 mode switch starts from what was on screen, even when interrupted.
use atlas_viewport_engine::{GalleryMotion, GalleryPose, WorldRect};

fn pose(key: u16, y: f64) -> GalleryPose {
    GalleryPose {
        key: u128::from(key),
        rect: WorldRect::from_xywh(f64::from(key) * 100.0, y, 100.0, 100.0),
        active: key == 0,
        opacity: 1.0,
    }
}

#[test]
fn active_moves_first_and_far_items_share_the_last_ring() {
    let from: Vec<_> = [0, 1, 7, 100].map(|k| pose(k, 0.0)).into();
    let to: Vec<_> = [0, 1, 7, 100].map(|k| pose(k, 200.0)).into();
    let mut morph = GalleryMotion::morph(from, to, 0, false);
    assert!(!morph.advance(0.04));
    let sample = morph.sample();
    assert!(sample.last().is_some_and(|p| p.active && p.rect.min_y > 0.0));
    assert!(
        sample
            .iter()
            .filter(|p| !p.active)
            .all(|p| p.rect.min_y.abs() < 1e-8)
    );
    morph.advance(0.32);
    let sample = morph.sample();
    assert!(sample[1].rect.min_y > 0.0 && (sample[1].rect.min_y - sample[2].rect.min_y).abs() < 1e-8);
    assert!(morph.advance(1.0));
    assert!(morph.sample().iter().all(|p| (p.rect.min_y - 200.0).abs() < 1e-8));
}

#[test]
fn reversing_starts_at_displayed_rect_and_reduced_motion_lands_at_once() {
    let start = pose(0, 0.0);
    let end = pose(0, 400.0);
    let mut morph = GalleryMotion::morph(vec![start], vec![end], 0, false);
    morph.advance(0.26);
    let shown = morph.sample();
    assert!((shown[0].rect.min_y / 400.0 - 0.95).abs() < 0.005);
    let back = GalleryMotion::morph(shown.clone(), vec![start], 0, false);
    assert_eq!(back.sample(), shown);
    let mut reduced = GalleryMotion::morph(shown, vec![start], 0, true);
    assert!(reduced.advance(0.0));
    assert_eq!(reduced.sample(), vec![start]);
}

#[test]
fn each_mode_keeps_its_camera_and_all_twelve_switches_land() {
    use atlas_viewport_engine::{LayoutMode::*, LayoutPhoto, PhotoLayouts};
    let mut layouts = PhotoLayouts::default();
    let focus = WorldRect::from_xywh(50.0, 90.0, 400.0, 220.0);
    layouts.geometry([800.0, 600.0], Some(focus));
    layouts.items(
        vec![
            LayoutPhoto {
                index: 0,
                aspect: 1.5,
            },
            LayoutPhoto {
                index: 1,
                aspect: 0.8,
            },
            LayoutPhoto {
                index: 24,
                aspect: 2.0,
            },
        ],
        0,
        Some(24),
    );
    for source in [Grid, Canvas, Compare, Focus] {
        for target in [Grid, Canvas, Compare, Focus]
            .into_iter()
            .filter(|t| *t != source)
        {
            layouts.switch(source, true);
            let start = layouts.poses();
            layouts.switch(target, false);
            for original in start {
                assert_eq!(
                    layouts
                        .poses()
                        .iter()
                        .find(|p| p.key == original.key)
                        .map(|p| p.rect),
                    Some(original.rect)
                );
            }
            assert!(layouts.tick(2.0));
            assert!(!layouts.moving());
            let shown = layouts.poses();
            if target == Focus {
                assert_eq!(shown[0].rect, focus);
            } else if target == Compare {
                assert!(shown.iter().any(|p| p.key == 24));
            } else {
                assert_eq!(shown.len(), 2);
                assert!(shown.iter().all(|p| p.key < 24));
            }
        }
    }
    layouts.switch(Canvas, true);
    layouts.pan([32.0, -10.0]);
    layouts.zoom([300.0, 200.0], 1.0);
    let bookmark = layouts.poses();
    layouts.switch(Grid, true);
    assert_ne!(layouts.poses(), bookmark);
    layouts.switch(Canvas, true);
    assert_eq!(layouts.poses(), bookmark);
}

#[test]
fn new_tiles_cascade_out_from_the_active_destination_cell() {
    let mut focus = pose(0, 0.0);
    focus.rect = WorldRect::from_xywh(0.0, 0.0, 2000.0, 1000.0);
    let to = vec![pose(0, 0.0), pose(1, 0.0), pose(7, 0.0)];
    let mut motion = GalleryMotion::morph(vec![focus], to, 0, false);
    motion.advance(0.12);
    let sample = motion.sample();
    assert!(sample.iter().any(|p| p.key == 1 && p.opacity > 0.0));
    assert!(
        sample
            .iter()
            .any(|p| p.key == 7 && p.opacity.abs() < f32::EPSILON)
    );
}
