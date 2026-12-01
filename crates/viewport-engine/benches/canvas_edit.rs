//! Drag a selection of 24 resident photos, sampling the poses and grips for each input.
use atlas_viewport_engine::{LayoutMode, LayoutPhoto, PhotoLayouts, PhotoViewCommand};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    sample(true);
    sample(false);
}

fn sample(group: bool) {
    let mut scene = PhotoLayouts::default();
    scene.geometry([1920.0, 1080.0], None);
    scene.items(
        (0..24).map(|index| LayoutPhoto { index, aspect: 1.5 }).collect(),
        0,
        None,
    );
    scene.switch(LayoutMode::Canvas, true);
    if group {
        assert!(scene.canvas_press([0.0, 0.0], true));
        scene.command(PhotoViewCommand::DragTo {
            position: [1920.0, 1080.0],
        });
        scene.finish_canvas_gesture();
    }
    assert!(scene.canvas_press([48.0, 48.0], false));
    let mut samples = Vec::new();
    let start = Instant::now();
    for frame in 0..10_100_u16 {
        let before = Instant::now();
        scene.command(PhotoViewCommand::DragTo {
            position: [55.0 + f32::from(frame % 320), 60.0],
        });
        black_box(scene.poses());
        black_box(scene.canvas_selection_bounds());
        black_box(scene.canvas_guides());
        if frame >= 100 {
            samples.push(before.elapsed().as_secs_f64() * 1000.0);
        }
    }
    assert_eq!(scene.finish_canvas_gesture().len(), if group { 24 } else { 1 });
    let elapsed = start.elapsed().as_secs_f64();
    samples.sort_unstable_by(f64::total_cmp);
    let at = |percent: usize| samples[(samples.len() - 1) * percent / 100];
    println!(
        "{}",
        serde_json::json!({"case": if group {"24 selected photos, drag, sample poses and grips"} else {"1 selected photo, alignment against 23 photos, sample poses and guides"},
        "samples":samples.len(),"durationS":elapsed,"p50Ms":at(50),"p95Ms":at(95),"p99Ms":at(99),"maxMs":samples.last()})
    );
}
