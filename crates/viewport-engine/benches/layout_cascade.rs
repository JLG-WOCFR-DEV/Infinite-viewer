//! Cost of advancing and sampling a 1,024-photo transition at 120 Hz; no I/O or drawing in the timed section.

use std::hint::black_box;
use std::time::Instant;

use atlas_viewport_engine::{GalleryMotion, GalleryPose, WorldRect};

fn grid(pitch: f64) -> Vec<GalleryPose> {
    (0..1024_u16)
        .map(|key| GalleryPose {
            key: u128::from(key),
            rect: WorldRect::from_xywh(
                f64::from(key % 32) * pitch,
                f64::from(key / 32) * pitch,
                pitch - 4.0,
                pitch - 4.0,
            ),
            opacity: 1.0,
            active: key == 528,
        })
        .collect()
}

fn main() {
    let (from, to) = (grid(96.0), grid(120.0));
    let mut samples = Vec::new();
    let started = Instant::now();
    for run in 0..21 {
        let mut motion = GalleryMotion::morph(from.clone(), to.clone(), 528, false);
        loop {
            let before = Instant::now();
            let finished = motion.advance(1.0 / 120.0);
            black_box(motion.sample());
            if run > 0 {
                samples.push(before.elapsed().as_secs_f64() * 1000.0);
            }
            if finished {
                break;
            }
        }
    }
    samples.sort_unstable_by(f64::total_cmp);
    let at = |percent| samples[(samples.len() - 1) * percent / 100];
    println!(
        "{}",
        serde_json::json!({
            "case":"1024 rectangles, advance and sample", "samples":samples.len(), "durationS":started.elapsed().as_secs_f64(),
            "p50Ms":at(50_usize), "p95Ms":at(95_usize), "p99Ms":at(99_usize), "maxMs":samples.last()
        })
    );
}
