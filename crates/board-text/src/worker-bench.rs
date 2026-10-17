use super::*;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

#[test]
#[ignore = "optimized text worker; explicit clean build provenance and output required"]
fn optimized_note_worker_report() -> Result<(), Box<dyn std::error::Error>> {
    let (output, sha, binary_sha, machine) = bench::inputs()?;
    let start = Instant::now();
    let (tx, rx) = mpsc::channel();
    let worker = TextWorker::new(move || {
        let _ = tx.send(());
    })?;
    let complete = |requests: Vec<TextTileRequest>| -> Result<usize, Box<dyn std::error::Error>> {
        let count = requests.len();
        let generation = worker.replace(requests)?;
        let mut bytes = 0;
        for _ in 0..count {
            rx.recv_timeout(Duration::from_secs(10))?;
            let result = worker.try_next()?.ok_or("missing worker completion")?;
            assert_eq!(result.generation, generation);
            bytes += result.result?.rgba.len();
        }
        assert!(worker.try_next()?.is_none());
        Ok(bytes)
    };
    complete(vec![tests::request(0, "Premier texte")])?;
    let cold_start_ms = start.elapsed().as_secs_f64() * 1000.0;
    let mut scenarios = Vec::new();
    for (name, count, text) in [
        (
            "one-visible-tile",
            1,
            "Une note en français, accents — été.".to_owned(),
        ),
        (
            "full-visible-batch",
            MAX_BATCH_TILES,
            "Bonjour שלום العربية 日本語 e\u{301} 👩🏽‍💻".to_owned(),
        ),
        (
            "full-maximum-text-batch",
            MAX_BATCH_TILES,
            "a".repeat(MAX_TEXT_BYTES),
        ),
    ] {
        let requests = (0..count)
            .map(|i| {
                let mut request = tests::request(i as u128, &text);
                request.size_px = [512, 512];
                request.note_size = [320.0, 1_000_000.0];
                request.scale = 2.0;
                request
            })
            .collect::<Vec<_>>();
        for _ in 0..4 {
            complete(requests.clone())?;
        }
        let began = Instant::now();
        let mut samples = Vec::new();
        let mut bytes = 0;
        for _ in 0..32 {
            let tick = Instant::now();
            bytes = complete(requests.clone())?;
            samples.push(tick.elapsed().as_secs_f64() * 1000.0);
        }
        let duration = began.elapsed().as_secs_f64() * 1000.0;
        let mut ordered = samples.clone();
        ordered.sort_by(f64::total_cmp);
        let p = |q: usize| ordered[(ordered.len() * q).div_ceil(100) - 1];
        assert_eq!(bytes, count * 512 * 512 * 4);
        scenarios.push(serde_json::json!({"name":name,"batchTiles":count,"textBytesPerTile":text.len(),
            "resultBytesPerBatch":bytes,"sampleCount":samples.len(),"warmupCount":4,"p50Ms":p(50),"p95Ms":p(95),
            "p99Ms":p(99),"maxMs":ordered.last(),"durationMs":duration,"samplesMs":samples}));
    }
    let report = serde_json::json!({"schemaVersion":1,"benchmark":"note-text-worker-batches","gitSha":sha,"gitDirty":false,
        "binarySha256":binary_sha,"releaseBuild":true,"machine":machine,"hostWorkloadsControlled":false,
        "coldStartMs":cold_start_ms,"durationMs":start.elapsed().as_secs_f64()*1000.0,"scenarios":scenarios,
        "scope":"Public TextWorker replacement, serial background shaping/raster, completion publication, notification and consumer drain for a whole batch. Cold worker/font startup measured once separately. Excludes GPU, native host scheduling, IPC and UI latency.",
        "qualification":"No historical baseline; throughput diagnostic under uncontrolled host load.","existingBudgetChanged":false});
    std::fs::write(output, serde_json::to_string_pretty(&report)? + "\n")?;
    Ok(())
}
