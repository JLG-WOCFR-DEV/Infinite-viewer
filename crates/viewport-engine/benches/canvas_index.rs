//! Release benchmark of the same rectangle and overview queries used by the native Canvas.
use atlas_viewport_engine::{CanvasIndex, WorldRect};
use std::hint::black_box;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let index = CanvasIndex::build(50_000)?;
    let build = start.elapsed().as_secs_f64() * 1000.0;
    for overview in [false, true] {
        let start = Instant::now();
        let mut times = Vec::new();
        for n in 0..110_u16 {
            let view = if overview {
                index.extent().expanded(f64::from(n))
            } else {
                WorldRect::from_xywh(f64::from(n) * 224.0, 17000.0, 1600.0, 900.0)
            };
            let begin = Instant::now();
            let window = black_box(index.query(view)?);
            let ms = begin.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(window.overview, overview);
            assert!(window.boxes.len() <= 96);
            if overview {
                assert_eq!(window.count, 50_000);
            }
            if n >= 10 {
                times.push(ms);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{}",
            serde_json::json!({"overview":overview,"photos":50000,"buildMs":build,"samples":times.len(),
            "durationS":start.elapsed().as_secs_f64(),"p50Ms":times[49],"p95Ms":times[94],"p99Ms":times[98],"maxMs":times[99]})
        );
    }
    Ok(())
}
