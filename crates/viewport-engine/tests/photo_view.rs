//! The view of one photo (v2, lot A4): what the person sees after each command.
#![allow(
    clippy::float_cmp,
    reason = "the photo lands on whole pixels and moves by whole pixels: exact equality is the claim"
)]

use atlas_viewport_engine::{PHOTO_MAX_ZOOM_LOG2, PhotoView, PhotoViewCommand};

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= 1e-6 * expected.abs().max(1.0)
}

/// A 6000 × 4000 photo in a 1200 × 800 viewport at scale 1.
fn large() -> PhotoView {
    let mut view = PhotoView::new();
    view.set_viewport([1200.0, 800.0], 1.0);
    view.set_photo(Some([6000, 4000]), false);
    view
}

fn rect(view: &PhotoView) -> [f32; 4] {
    view.photo_rect_px().unwrap_or([f32::NAN; 4])
}

fn percent(view: &PhotoView) -> f64 {
    view.zoom_percent().unwrap_or(f64::NAN)
}

/// The source pixel under a viewport position.
fn under(view: &PhotoView, position: [f32; 2]) -> [f64; 2] {
    let world = view
        .camera()
        .screen_to_world(glam::Vec2::new(position[0], position[1]));
    [world.x, world.y]
}

#[test]
fn a_new_photo_is_fitted_whole_and_centred() {
    let view = large();
    assert!(view.is_fitted());
    assert!(close(percent(&view), 20.0));
    assert_eq!(rect(&view), [0.0, 0.0, 1200.0, 800.0]);

    // A panorama leaves room above and below.
    let mut wide = PhotoView::new();
    wide.set_viewport([1200.0, 800.0], 1.0);
    wide.set_photo(Some([4800, 1200]), false);
    assert_eq!(rect(&wide), [0.0, 250.0, 1200.0, 300.0]);
}

#[test]
fn a_small_photo_is_never_enlarged_by_the_fit() {
    let mut view = PhotoView::new();
    view.set_viewport([1200.0, 800.0], 1.0);
    view.set_photo(Some([256, 48]), false);
    assert!(close(percent(&view), 100.0));
    assert_eq!(rect(&view), [472.0, 376.0, 256.0, 48.0]);
    // Fit and 100 % are the same view: the toggle has nowhere to go.
    assert!(!view.apply(PhotoViewCommand::ToggleFit { anchor: None }));
    assert!(view.is_fitted());
}

#[test]
fn actual_size_shows_one_source_pixel_on_one_physical_pixel() {
    for scale in [1.0_f32, 2.0] {
        let mut view = PhotoView::new();
        view.set_viewport([1200.0, 800.0], scale);
        view.set_photo(Some([6000, 4000]), false);
        assert!(view.apply(PhotoViewCommand::ActualSize { anchor: None }));
        assert!(!view.is_fitted());
        assert!(close(percent(&view), 100.0), "scale {scale}: {}", percent(&view));
        let [x, y, width, height] = rect(&view);
        assert_eq!((width, height), (6000.0, 4000.0), "scale {scale}");
        // Whole pixels, so that no source pixel is spread over two.
        assert_eq!((x.fract(), y.fract()), (0.0, 0.0), "scale {scale}");
    }
}

#[test]
fn the_point_under_the_cursor_stays_put_during_a_zoom() {
    let mut view = large();
    view.apply(PhotoViewCommand::ActualSize { anchor: None });
    let cursor = [333.0, 517.0];
    let before = under(&view, cursor);
    for delta_log2 in [0.37, 0.5, -0.8, 1.25, -0.2] {
        assert!(view.apply(PhotoViewCommand::ZoomBy {
            anchor: Some(cursor),
            delta_log2,
        }));
        let after = under(&view, cursor);
        assert!(
            close(after[0], before[0]) && close(after[1], before[1]),
            "{delta_log2}: {before:?} then {after:?}"
        );
    }
    // The same holds for the jump to 100 % of a double-click.
    let mut view = large();
    let before = under(&view, cursor);
    view.apply(PhotoViewCommand::ToggleFit { anchor: Some(cursor) });
    assert!(close(percent(&view), 100.0));
    let after = under(&view, cursor);
    assert!(
        close(after[0], before[0]) && close(after[1], before[1]),
        "{before:?} then {after:?}"
    );
}

#[test]
fn the_toggle_goes_to_actual_size_and_back_to_the_fit() {
    let mut view = large();
    assert!(view.apply(PhotoViewCommand::ToggleFit { anchor: None }));
    assert!(close(percent(&view), 100.0) && !view.is_fitted());
    assert!(view.apply(PhotoViewCommand::ToggleFit { anchor: None }));
    assert!(close(percent(&view), 20.0) && view.is_fitted());
    // From any other zoom, the toggle goes back to the fit.
    view.apply(PhotoViewCommand::ZoomBy {
        anchor: None,
        delta_log2: 1.0,
    });
    assert!(close(percent(&view), 40.0));
    view.apply(PhotoViewCommand::ToggleFit { anchor: None });
    assert!(view.is_fitted());
}

#[test]
fn the_zoom_stays_between_the_fit_and_eight_times_actual_size() {
    let mut view = large();
    view.apply(PhotoViewCommand::ZoomBy {
        anchor: None,
        delta_log2: -5.0,
    });
    assert!(
        close(percent(&view), 20.0),
        "never smaller than the fit: {}",
        percent(&view)
    );
    view.apply(PhotoViewCommand::ZoomBy {
        anchor: None,
        delta_log2: 40.0,
    });
    assert!(
        close(percent(&view), 100.0 * PHOTO_MAX_ZOOM_LOG2.exp2()),
        "{}",
        percent(&view)
    );
    assert!(!view.apply(PhotoViewCommand::ZoomBy {
        anchor: None,
        delta_log2: f64::NAN,
    }));
}

#[test]
fn a_drag_moves_the_photo_with_the_pointer_and_stops_at_its_edges() {
    let mut view = large();
    view.apply(PhotoViewCommand::ActualSize { anchor: None });
    let start = rect(&view);
    assert!(view.apply(PhotoViewCommand::DragStart {
        position: [600.0, 400.0]
    }));
    assert!(view.is_dragging());
    assert!(view.apply(PhotoViewCommand::DragTo {
        position: [650.0, 370.0]
    }));
    let moved = rect(&view);
    assert_eq!((moved[0] - start[0], moved[1] - start[1]), (50.0, -30.0));
    // Far past the photo's corner: its edges stop at the viewport's.
    view.apply(PhotoViewCommand::DragTo {
        position: [90_000.0, 90_000.0],
    });
    assert_eq!(&rect(&view)[..2], &[0.0, 0.0]);
    view.apply(PhotoViewCommand::DragTo {
        position: [-90_000.0, -90_000.0],
    });
    assert_eq!(&rect(&view)[..2], &[1200.0 - 6000.0, 800.0 - 4000.0]);
    assert!(view.apply(PhotoViewCommand::DragEnd));
    assert!(!view.is_dragging());
    // Without a drag in progress, a pointer move does nothing.
    assert!(!view.apply(PhotoViewCommand::DragTo {
        position: [10.0, 10.0]
    }));
}

#[test]
fn a_fitted_photo_cannot_be_moved_and_stays_fitted() {
    let mut view = large();
    assert!(!view.apply(PhotoViewCommand::PanBy { delta: [40.0, 25.0] }));
    assert!(view.is_fitted());
    assert_eq!(rect(&view), [0.0, 0.0, 1200.0, 800.0]);
}

#[test]
fn a_scroll_pans_a_zoomed_photo() {
    let mut view = large();
    view.apply(PhotoViewCommand::ActualSize { anchor: None });
    let start = rect(&view);
    assert!(view.apply(PhotoViewCommand::PanBy {
        delta: [-120.0, 60.0]
    }));
    let moved = rect(&view);
    assert_eq!((moved[0] - start[0], moved[1] - start[1]), (-120.0, 60.0));
}

#[test]
fn a_fitted_view_follows_the_viewport_and_another_keeps_its_zoom() {
    let mut view = large();
    assert!(view.set_viewport([600.0, 800.0], 1.0));
    assert!(view.is_fitted());
    assert!(close(percent(&view), 10.0));
    assert_eq!(rect(&view), [0.0, 200.0, 600.0, 400.0]);

    view.apply(PhotoViewCommand::ActualSize { anchor: None });
    let centre = under(&view, [300.0, 400.0]);
    view.set_viewport([900.0, 500.0], 1.0);
    assert!(close(percent(&view), 100.0));
    let after = under(&view, [450.0, 250.0]);
    assert!(
        close(after[0], centre[0]) && close(after[1], centre[1]),
        "the centre stays the centre"
    );
}

/// The cached preview, then the full image: the same picture at another resolution. What is on screen does not
/// move, and the zoom is counted in the new source pixels.
#[test]
fn the_full_image_takes_the_place_of_its_preview_without_a_jump() {
    let mut view = PhotoView::new();
    view.set_viewport([1200.0, 800.0], 1.0);
    view.set_photo(Some([2048, 1365]), false);
    view.apply(PhotoViewCommand::ActualSize { anchor: None });
    view.apply(PhotoViewCommand::PanBy {
        delta: [-200.0, 90.0],
    });
    let before = rect(&view);
    assert!(view.set_photo(Some([6144, 4095]), true));
    let after = rect(&view);
    for (shown, expected) in after.iter().zip(before) {
        assert!((shown - expected).abs() <= 1.0, "{before:?} then {after:?}");
    }
    assert!(close(percent(&view), 100.0 / 3.0), "{}", percent(&view));
    assert!(!view.is_fitted());

    // A fitted preview stays fitted, and another photo is fitted even when the view was not.
    let mut fitted = PhotoView::new();
    fitted.set_viewport([1200.0, 800.0], 1.0);
    fitted.set_photo(Some([2048, 1365]), false);
    fitted.set_photo(Some([6144, 4095]), true);
    assert!(fitted.is_fitted());
    view.set_photo(Some([3000, 2000]), false);
    assert!(view.is_fitted());
}

#[test]
fn without_a_photo_there_is_nothing_to_command() {
    let mut view = PhotoView::new();
    view.set_viewport([1200.0, 800.0], 1.0);
    assert_eq!(view.photo_rect_px(), None);
    assert_eq!(view.zoom_percent(), None);
    assert!(!view.apply(PhotoViewCommand::ActualSize { anchor: None }));
    view.set_photo(Some([6000, 4000]), false);
    assert!(view.set_photo(None, false));
    assert_eq!(view.photo_rect_px(), None);
    assert!(!view.set_photo(Some([0, 10]), false), "an empty size is no photo");
}

#[test]
fn hover_uses_logical_pointer_coordinates_and_half_open_photo_edges() {
    let mut view = PhotoView::new();
    view.set_viewport([100.0, 80.0], 2.0);
    assert!(!view.contains_point([50.0, 40.0]));
    view.set_photo(Some([120, 80]), false);
    assert!(view.contains_point([20.0, 20.0]));
    assert!(view.contains_point([79.9, 59.9]));
    assert!(!view.contains_point([19.9, 40.0]));
    assert!(!view.contains_point([80.0, 40.0]));
    assert!(!view.contains_point([50.0, 60.0]));
}
