//! The view of one photo travelling on the camera spring (M1): what a flight shows and where it lands.
#![allow(
    clippy::float_cmp,
    reason = "a flight lands on the exact view the same command gives at once: equality is the claim"
)]

use atlas_viewport_engine::{PhotoMotion, PhotoView, PhotoViewCommand};

const FRAME: f32 = 1.0 / 120.0;

/// A 6000 × 4000 photo in a 1200 × 800 viewport at scale 1.
fn large() -> PhotoView {
    let mut view = PhotoView::new();
    view.set_viewport([1200.0, 800.0], 1.0);
    view.set_photo(Some([6000, 4000]), false);
    view
}

fn percent(view: &PhotoView) -> f64 {
    view.zoom_percent().unwrap_or(f64::NAN)
}

/// Ticks until the flight lands; answers the seconds it took.
fn land(view: &mut PhotoView) -> f32 {
    let mut elapsed = 0.0;
    while view.is_flying() {
        view.tick(FRAME);
        elapsed += FRAME;
        assert!(elapsed < 2.0, "the flight never landed");
    }
    elapsed
}

/// The same command given at once, as the reference for where a flight must land.
fn instant(command: PhotoViewCommand, before: &[PhotoViewCommand]) -> PhotoView {
    let mut view = large();
    for &step in before {
        view.apply(step);
    }
    view.apply(command);
    view
}

#[test]
fn a_double_click_travels_to_100_percent_and_lands_on_the_instant_view() {
    let command = PhotoViewCommand::ToggleFit {
        anchor: Some([900.0, 200.0]),
    };
    let mut view = large();
    assert!(view.apply_with(command, PhotoMotion::Travel));
    assert!(view.is_flying());
    assert!(!view.is_fitted(), "the view already describes where it goes");
    assert!(
        (percent(&view) - 20.0).abs() < 1e-9,
        "nothing moves before the first frame"
    );

    assert!(view.tick(FRAME));
    let partway = percent(&view);
    assert!(partway > 20.0 && partway < 100.0, "partway at {partway} %");

    let seconds = land(&mut view);
    assert!(seconds > 0.15 && seconds < 0.8, "landed in {seconds} s");
    let reference = instant(command, &[]);
    assert_eq!(view.camera(), reference.camera());
    assert_eq!(view.photo_rect_px(), reference.photo_rect_px());
}

#[test]
fn the_point_under_the_pointer_stays_still_during_the_flight() {
    let anchor = [900.0_f32, 200.0];
    let mut view = large();
    let before = view.camera().screen_to_world(glam::Vec2::from(anchor));
    view.apply_with(
        PhotoViewCommand::ToggleFit { anchor: Some(anchor) },
        PhotoMotion::Travel,
    );
    while view.is_flying() {
        view.tick(FRAME);
        let under = view.camera().screen_to_world(glam::Vec2::from(anchor));
        assert!((under - before).length() < 0.5, "the detail slid to {under:?}");
    }
}

#[test]
fn back_to_the_fit_travels_too_and_follows_the_fit_again() {
    let mut view = large();
    view.apply(PhotoViewCommand::ActualSize { anchor: None });
    view.apply(PhotoViewCommand::PanBy {
        delta: [-300.0, 120.0],
    });
    assert!(view.apply_with(PhotoViewCommand::Fit, PhotoMotion::Travel));
    assert!(view.is_fitted());
    land(&mut view);
    assert_eq!(view.photo_rect_px(), Some([0.0, 0.0, 1200.0, 800.0]));
    // The landed fit still follows the viewport.
    view.set_viewport([600.0, 800.0], 1.0);
    assert_eq!(view.photo_rect_px(), Some([0.0, 200.0, 600.0, 400.0]));
}

#[test]
fn zoom_steps_given_during_a_flight_add_up() {
    let step = PhotoViewCommand::ZoomBy {
        anchor: None,
        delta_log2: 0.5,
    };
    let mut view = large();
    view.apply_with(step, PhotoMotion::Travel);
    view.tick(FRAME);
    view.apply_with(step, PhotoMotion::Travel);
    land(&mut view);
    assert_eq!(view.camera(), instant(step, &[step]).camera());
}

#[test]
fn a_drag_stops_the_flight_where_it_is() {
    let mut view = large();
    view.apply_with(PhotoViewCommand::ActualSize { anchor: None }, PhotoMotion::Travel);
    view.tick(FRAME);
    view.tick(FRAME);
    let caught = percent(&view);
    assert!(caught > 20.0 && caught < 100.0);
    view.apply(PhotoViewCommand::DragStart {
        position: [600.0, 400.0],
    });
    assert!(!view.is_flying());
    assert!(!view.tick(FRAME));
    assert!(
        (percent(&view) - caught).abs() < 1e-9,
        "the zoom stays where the drag caught it"
    );
}

#[test]
fn reduced_motion_arrives_at_once_and_lands_a_flight_in_progress() {
    let mut view = large();
    view.apply_with(PhotoViewCommand::ActualSize { anchor: None }, PhotoMotion::Travel);
    view.tick(FRAME);
    assert!(view.set_reduced_motion(true));
    assert!(!view.is_flying());
    assert!((percent(&view) - 100.0).abs() < 1e-9);

    assert!(view.apply_with(PhotoViewCommand::Fit, PhotoMotion::Travel));
    assert!(!view.is_flying());
    assert_eq!(view.photo_rect_px(), Some([0.0, 0.0, 1200.0, 800.0]));
}

#[test]
fn a_resize_or_a_new_photo_lands_the_flight() {
    let mut view = large();
    view.apply_with(PhotoViewCommand::ActualSize { anchor: None }, PhotoMotion::Travel);
    view.tick(FRAME);
    // Same size: the paint that follows every frame does not disturb the flight.
    assert!(!view.set_viewport([1200.0, 800.0], 1.0));
    assert!(view.is_flying());
    view.set_viewport([1000.0, 800.0], 1.0);
    assert!(!view.is_flying());
    assert!((percent(&view) - 100.0).abs() < 1e-9);

    view.apply_with(PhotoViewCommand::Fit, PhotoMotion::Travel);
    view.set_photo(Some([3000, 2000]), false);
    assert!(!view.is_flying());
    assert!(view.is_fitted());
}

#[test]
fn commands_that_change_nothing_do_not_fly() {
    let mut view = large();
    assert!(!view.apply_with(PhotoViewCommand::Fit, PhotoMotion::Travel));
    assert!(!view.is_flying());
    assert!(!view.tick(FRAME));
}
