#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

mod corpus;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use atlas_media_protocol::{JobPriority, MediaJob, MediaJobKind, MediaSource};
use atlas_media_worker::MediaScheduler;
use cpu_time::ThreadTime;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use viewport_engine::{
    COMPARE_MAX_ITEMS, GridDirection, GridLayout, GridOptions, SceneNode, SpatialHash, ViewportController,
    ViewportInputEvent, WorldRect, compare_layout_bounds, compare_layout_rect,
};

const BENCHMARK_SCHEMA_VERSION: u32 = 1;
const DEFAULT_PROFILE: &str = "smoke";
const TARGET_REFRESH_HZ: u32 = 120;
const HISTOGRAM_MAX_US: usize = 100_000;
const HISTOGRAM_RESOLUTION_US: f64 = 1.0;
#[cfg(windows)]
const SCHEDULER_FIXTURE_ROOT: &str = r"C:\infinite-viewer-fixture";
#[cfg(not(windows))]
const SCHEDULER_FIXTURE_ROOT: &str = "/fixture";

#[derive(Debug)]
struct Cli {
    profile: String,
    scenario: Option<String>,
    gate: bool,
    output: Option<PathBuf>,
    corpus_root: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BudgetFile {
    schema_version: u32,
    profiles: BTreeMap<String, BTreeMap<String, Budget>>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Budget {
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    minimum_samples: usize,
    minimum_duration_ms: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkSuiteReport {
    schema_version: u32,
    profile: String,
    machine: String,
    git_sha: String,
    generated_at_unix_ms: u128,
    release_build: bool,
    evidence_valid: bool,
    target_refresh_hz: u32,
    frame_budget_ms: f64,
    passed: bool,
    scenarios: Vec<ScenarioReport>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScenarioReport {
    name: String,
    sample_count: usize,
    quantile_sample_count: usize,
    warmup_count: usize,
    measured_duration_ms: f64,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
    max_us: f64,
    budget: Budget,
    passed: bool,
    details: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug)]
struct LatencyHistogram {
    buckets: Vec<u64>,
    observed: usize,
    overflow_count: usize,
    maximum_us: f64,
}

impl LatencyHistogram {
    fn new() -> Self {
        Self {
            buckets: vec![0; HISTOGRAM_MAX_US + 1],
            observed: 0,
            overflow_count: 0,
            maximum_us: 0.0,
        }
    }

    fn observe(&mut self, latency_us: f64) {
        let finite = if latency_us.is_finite() {
            latency_us.max(0.0)
        } else {
            f64::INFINITY
        };
        self.maximum_us = self.maximum_us.max(finite);
        self.observed = self.observed.saturating_add(1);
        let bucket = finite.floor();
        if bucket >= HISTOGRAM_MAX_US as f64 {
            self.overflow_count = self.overflow_count.saturating_add(1);
            self.buckets[HISTOGRAM_MAX_US] = self.buckets[HISTOGRAM_MAX_US].saturating_add(1);
        } else {
            let index = bucket as usize;
            self.buckets[index] = self.buckets[index].saturating_add(1);
        }
    }

    fn percentile(&self, quantile: f64) -> f64 {
        if self.observed == 0 {
            return 0.0;
        }
        let rank = (quantile.clamp(0.0, 1.0) * self.observed as f64).ceil().max(1.0) as u64;
        let mut cumulative = 0_u64;
        for (index, count) in self.buckets.iter().enumerate() {
            cumulative = cumulative.saturating_add(*count);
            if cumulative >= rank {
                return index as f64 * HISTOGRAM_RESOLUTION_US;
            }
        }
        HISTOGRAM_MAX_US as f64 * HISTOGRAM_RESOLUTION_US
    }
}

fn main() -> Result<()> {
    let cli = parse_cli()?;
    let budget_file = read_budget_file()?;
    if budget_file.schema_version != BENCHMARK_SCHEMA_VERSION {
        bail!(
            "unsupported benchmark budget schema {}, expected {BENCHMARK_SCHEMA_VERSION}",
            budget_file.schema_version
        );
    }
    let profile = budget_file
        .profiles
        .get(&cli.profile)
        .with_context(|| format!("unknown benchmark profile: {}", cli.profile))?;

    let selected = cli.scenario.as_deref().unwrap_or("all");
    let mut scenarios = Vec::new();
    if matches!(selected, "all" | "input-replay") {
        scenarios.push(run_input_replay(required_budget(profile, "input-replay")?)?);
    }
    if matches!(selected, "all" | "spatial-query-50k") {
        scenarios.push(run_spatial_query(
            required_budget(profile, "spatial-query-50k")?,
            false,
        )?);
    }
    if matches!(selected, "all" | "spatial-query-50k-oversized") {
        scenarios.push(run_spatial_query(
            required_budget(profile, "spatial-query-50k")?,
            true,
        )?);
    }
    if matches!(selected, "all" | "compare-layout-6") {
        scenarios.push(run_compare_layout(required_budget(profile, "compare-layout-6")?)?);
    }
    // Discrete Photo camera commands use the existing input budget, without relaxing it.
    if selected == "focus-inspect-fill" {
        scenarios.push(run_focus_fill(required_budget(profile, "input-replay")?)?);
    }
    if selected == "spatial-fit-motion" {
        scenarios.push(run_spatial_fit_motion(required_budget(profile, "input-replay")?)?);
    }
    if matches!(selected, "all" | "gallery-motion-512") {
        scenarios.push(run_gallery_motion(required_budget(profile, "input-replay")?)?);
    }
    for name in ["grid-reflow-50k", "grid-navigation-50k"] {
        if selected == "all" || selected == name {
            scenarios.push(run_justified_grid(name, required_budget(profile, name)?)?);
        }
    }
    if matches!(selected, "all" | "media-scheduler-100k") {
        scenarios.push(run_media_scheduler(required_budget(
            profile,
            "media-scheduler-100k",
        )?)?);
    }
    if matches!(selected, "corpus") {
        let corpus_root = cli
            .corpus_root
            .as_deref()
            .context("--scenario corpus requires --corpus-root PATH")?;
        scenarios.extend(corpus::run(corpus_root, profile)?);
    }
    if scenarios.is_empty() {
        bail!("unknown benchmark scenario: {selected}");
    }

    let release_build = !cfg!(debug_assertions);
    let machine = configured_benchmark_machine(|name| env::var(name).ok())
        .unwrap_or_else(|| format!("{}-{}", env::consts::OS, env::consts::ARCH));
    let git_sha = git_sha();
    let evidence_valid = !machine.trim().is_empty() && git_sha != "unknown";
    let passed =
        scenarios.iter().all(|scenario| scenario.passed) && (!cli.gate || (release_build && evidence_valid));
    let report = BenchmarkSuiteReport {
        schema_version: BENCHMARK_SCHEMA_VERSION,
        profile: cli.profile,
        machine,
        git_sha,
        generated_at_unix_ms: unix_ms(),
        release_build,
        evidence_valid,
        target_refresh_hz: TARGET_REFRESH_HZ,
        frame_budget_ms: 1_000.0 / f64::from(TARGET_REFRESH_HZ),
        passed,
        scenarios,
    };

    let json = serde_json::to_string_pretty(&report)?;
    println!("{json}");
    if let Some(output) = cli.output {
        write_report(&output, &json)?;
    }
    if cli.gate && !report.passed {
        bail!("benchmark gate failed; inspect optimized-build, identity and p95/p99/max evidence");
    }
    Ok(())
}

fn parse_cli() -> Result<Cli> {
    let mut profile = DEFAULT_PROFILE.to_owned();
    let mut scenario = None;
    let mut gate = false;
    let mut output = None;
    let mut corpus_root = None;
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--profile" => {
                profile = arguments.next().context("--profile requires a value")?;
            }
            "--scenario" => {
                scenario = Some(arguments.next().context("--scenario requires a value")?);
            }
            "--output" => {
                output = Some(PathBuf::from(
                    arguments.next().context("--output requires a path")?,
                ));
            }
            "--corpus-root" => {
                corpus_root = Some(PathBuf::from(
                    arguments.next().context("--corpus-root requires a path")?,
                ));
            }
            "--gate" => gate = true,
            "--help" | "-h" => {
                println!(
                    "atlas-bench [--profile smoke|ci|workstation] [--scenario all|input-replay|focus-inspect-fill|spatial-fit-motion|gallery-motion-512|spatial-query-50k|compare-layout-6|media-scheduler-100k|corpus] [--corpus-root PATH] [--gate] [--output PATH]"
                );
                std::process::exit(0);
            }
            value => bail!("unknown benchmark argument: {value}"),
        }
    }
    Ok(Cli {
        profile,
        scenario,
        gate,
        output,
        corpus_root,
    })
}

fn budget_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/budgets.json")
}

fn read_budget_file() -> Result<BudgetFile> {
    let path = budget_path();
    let bytes =
        fs::read(&path).with_context(|| format!("failed to read benchmark budgets at {}", path.display()))?;
    serde_json::from_slice(&bytes).context("benchmark budget JSON is invalid")
}

fn required_budget(profile: &BTreeMap<String, Budget>, name: &str) -> Result<Budget> {
    profile
        .get(name)
        .copied()
        .with_context(|| format!("profile does not define scenario {name}"))
}

fn sample_clock_now() -> Result<ThreadTime> {
    ThreadTime::try_now().context("failed to read current-thread CPU time")
}

fn sample_clock_elapsed_us(started: ThreadTime) -> Result<f64> {
    Ok(started
        .try_elapsed()
        .context("failed to measure current-thread CPU time")?
        .as_secs_f64()
        * 1_000_000.0)
}

fn run_input_replay(budget: Budget) -> Result<ScenarioReport> {
    let trace = deterministic_input_trace();
    let warmup_count = trace.len();
    let mut warmup = configured_controller();
    for event in trace.iter().copied() {
        warmup.apply(event);
        black_box(());
    }

    let mut samples = LatencyHistogram::new();
    let measured = Instant::now();
    let mut passes = 0_usize;
    let final_controller = loop {
        let mut controller = configured_controller();
        for event in trace.iter().copied() {
            let started = sample_clock_now()?;
            controller.apply(event);
            black_box(());
            samples.observe(sample_clock_elapsed_us(started)?);
        }
        passes = passes.saturating_add(1);
        let enough_samples = samples.observed >= budget.minimum_samples;
        let enough_duration = measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms);
        if enough_samples && enough_duration {
            break controller;
        }
    };
    let measured_duration_ms = measured.elapsed().as_secs_f64() * 1_000.0;

    let mut details = BTreeMap::new();
    details.insert("eventCountPerPass".to_owned(), trace.len().into());
    details.insert("passes".to_owned(), passes.into());
    details.insert("sampleClock".to_owned(), "threadCpuTime".into());
    details.insert("sceneIndependent".to_owned(), true.into());
    details.insert(
        "finalWorldCenter".to_owned(),
        serde_json::json!(final_controller.camera.world_center.to_array()),
    );
    details.insert(
        "finalLog2Zoom".to_owned(),
        serde_json::json!(final_controller.camera.log2_zoom),
    );
    details.insert("inertiaActive".to_owned(), final_controller.is_animating().into());
    Ok(scenario_report(
        "input-replay",
        &samples,
        warmup_count,
        measured_duration_ms,
        budget,
        details,
    ))
}

fn configured_controller() -> ViewportController {
    let mut controller = ViewportController::with_initial_zoom(-3.0);
    controller.camera.resize(glam::Vec2::new(1_280.0, 760.0), 1.0);
    controller
}

fn run_spatial_query(budget: Budget, oversized: bool) -> Result<ScenarioReport> {
    let mut nodes = synthetic_scene(50_000);
    if oversized {
        nodes.push(SceneNode {
            id: 50_000,
            bounds: WorldRect::from_center_size([0.0, 0.0], [2_000_000_000.0, 2_000_000_000.0]),
            z_index: 0.0,
        });
    }
    let mut spatial = SpatialHash::new(256.0);
    let rebuild_started = Instant::now();
    spatial.rebuild(&nodes);
    let rebuild_duration_ms = rebuild_started.elapsed().as_secs_f64() * 1_000.0;
    let mut output = Vec::with_capacity(2_048);
    let warmup_count = 128;
    for index in 0..warmup_count {
        let viewport = query_viewport(index);
        spatial.query_into(&nodes, viewport, &mut output);
        black_box(output.len());
    }

    let mut samples = LatencyHistogram::new();
    let mut maximum_visible = 0_usize;
    let measured = Instant::now();
    let mut index = 0_usize;
    loop {
        let viewport = query_viewport(index + warmup_count);
        let started = sample_clock_now()?;
        spatial.query_into(&nodes, viewport, &mut output);
        samples.observe(sample_clock_elapsed_us(started)?);
        maximum_visible = maximum_visible.max(output.len());
        black_box(output.len());
        index = index.saturating_add(1);
        let enough_samples = samples.observed >= budget.minimum_samples;
        let enough_duration = measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms);
        if enough_samples && enough_duration {
            break;
        }
    }
    let measured_duration_ms = measured.elapsed().as_secs_f64() * 1_000.0;

    let mut details = BTreeMap::new();
    details.insert("nodeCount".to_owned(), nodes.len().into());
    details.insert("bucketCount".to_owned(), spatial.bucket_count().into());
    details.insert("bucketEntryCount".to_owned(), spatial.bucket_entry_count().into());
    details.insert(
        "oversizedNodeCount".to_owned(),
        spatial.oversized_node_count().into(),
    );
    details.insert("rebuildDurationMs".to_owned(), rebuild_duration_ms.into());
    details.insert("maximumVisible".to_owned(), maximum_visible.into());
    details.insert("sampleClock".to_owned(), "threadCpuTime".into());
    Ok(scenario_report(
        if oversized {
            "spatial-query-50k-oversized"
        } else {
            "spatial-query-50k"
        },
        &samples,
        warmup_count,
        measured_duration_ms,
        budget,
        details,
    ))
}

fn run_compare_layout(budget: Budget) -> Result<ScenarioReport> {
    const ASPECT_RATIOS: [f32; COMPARE_MAX_ITEMS] = [16.0 / 9.0, 3.0 / 4.0, 1.0, 4.0 / 3.0, 2.0, 4.0 / 5.0];
    const WARMUP_COUNT: usize = 1_024;
    for _ in 0..WARMUP_COUNT {
        for (index, aspect_ratio) in ASPECT_RATIOS.into_iter().enumerate() {
            black_box(compare_layout_rect(index, COMPARE_MAX_ITEMS, aspect_ratio));
        }
        black_box(compare_layout_bounds(COMPARE_MAX_ITEMS));
    }

    let mut samples = LatencyHistogram::new();
    let measured = Instant::now();
    let mut passes = 0_usize;
    loop {
        let started = sample_clock_now()?;
        for (index, aspect_ratio) in ASPECT_RATIOS.into_iter().enumerate() {
            black_box(compare_layout_rect(index, COMPARE_MAX_ITEMS, aspect_ratio));
        }
        black_box(compare_layout_bounds(COMPARE_MAX_ITEMS));
        samples.observe(sample_clock_elapsed_us(started)?);
        passes = passes.saturating_add(1);
        let enough_samples = samples.observed >= budget.minimum_samples;
        let enough_duration = measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms);
        if enough_samples && enough_duration {
            break;
        }
    }
    let measured_duration_ms = measured.elapsed().as_secs_f64() * 1_000.0;
    let mut details = BTreeMap::new();
    details.insert("itemCount".to_owned(), COMPARE_MAX_ITEMS.into());
    details.insert("passes".to_owned(), passes.into());
    details.insert("rectanglesPerPass".to_owned(), COMPARE_MAX_ITEMS.into());
    details.insert("sampleClock".to_owned(), "threadCpuTime".into());
    Ok(scenario_report(
        "compare-layout-6",
        &samples,
        WARMUP_COUNT,
        measured_duration_ms,
        budget,
        details,
    ))
}

fn run_focus_fill(budget: Budget) -> Result<ScenarioReport> {
    const WARMUP_COUNT: usize = 1_024;
    let mut controller = ViewportController::default();
    controller.camera.resize([1_200.0, 800.0].into(), 2.0);
    let rect = WorldRect::from_xywh(100.0, 50.0, 400.0, 200.0);
    for _ in 0..WARMUP_COUNT {
        controller.animate_fill_world_rect(black_box(rect), 0.28);
        controller.tick(0.28);
        black_box(controller.camera);
    }
    let mut samples = LatencyHistogram::new();
    let measured = Instant::now();
    loop {
        let started = sample_clock_now()?;
        controller.animate_fill_world_rect(black_box(rect), 0.28);
        controller.tick(0.28);
        black_box(controller.camera);
        samples.observe(sample_clock_elapsed_us(started)?);
        if samples.observed >= budget.minimum_samples
            && measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms)
        {
            break;
        }
    }
    let mut details = BTreeMap::new();
    details.insert("budgetSource".to_owned(), "input-replay".into());
    details.insert("sampleClock".to_owned(), "threadCpuTime".into());
    Ok(scenario_report(
        "focus-inspect-fill",
        &samples,
        WARMUP_COUNT,
        measured.elapsed().as_secs_f64() * 1_000.0,
        budget,
        details,
    ))
}

fn run_spatial_fit_motion(budget: Budget) -> Result<ScenarioReport> {
    const WARMUP_COUNT: usize = 128;
    let mut controller = ViewportController::default();
    if !controller.set_zoom_limits([-32.0, 32.0]) {
        bail!("document zoom limits rejected");
    }
    let mut frame = 0_usize;
    let mut work = || {
        if frame.is_multiple_of(30) {
            let rect = if frame.is_multiple_of(60) {
                WorldRect::from_xywh(0.0, 0.0, 900_000_000.0, 120.0)
            } else {
                WorldRect::from_xywh(900_000_000.0, 0.0, 120.0, 120.0)
            };
            controller.animate_spatial_fit(rect, 24.0, 0.28);
        }
        controller.apply(ViewportInputEvent::Tick {
            dt_ms: 1000.0 / 120.0,
        });
        black_box(controller.camera);
        frame += 1;
    };
    for _ in 0..WARMUP_COUNT {
        work();
    }
    let mut samples = LatencyHistogram::new();
    let measured = Instant::now();
    loop {
        let started = sample_clock_now()?;
        work();
        samples.observe(sample_clock_elapsed_us(started)?);
        if samples.observed >= budget.minimum_samples
            && measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms)
        {
            break;
        }
    }
    Ok(scenario_report("spatial-fit-motion",&samples,WARMUP_COUNT,measured.elapsed().as_secs_f64()*1000.0,budget,
        BTreeMap::from([("budgetSource".to_owned(),"input-replay".into()),("sampleClock".to_owned(),"threadCpuTime".into()),("retargetEveryFrames".to_owned(),30.into()),("scope".to_owned(),"CPU camera interpolation and retargeting over 900 million world units; excludes SQLite, IPC, GPU, decoding and full frames".into())])))
}

fn run_gallery_motion(budget: Budget) -> Result<ScenarioReport> {
    use viewport_engine::{GalleryMotion, GalleryPose, gallery_focus_destination};
    const WARMUP_COUNT: usize = 128;
    let grid: Vec<_> = (0..512_u128)
        .map(|key| GalleryPose {
            key,
            rect: WorldRect::from_xywh((key % 8) as f64 * 176.0, (key / 8) as f64 * 128.0, 160.0, 112.0),
            opacity: 1.0,
            active: key == 12,
        })
        .collect();
    let photo = GalleryPose {
        rect: WorldRect::from_xywh(200.0, 64.0, 960.0, 672.0),
        ..grid[12]
    };
    let target = gallery_focus_destination(&grid, photo);
    let mut motion = GalleryMotion::between(grid.clone(), target.clone(), 0.24);
    let mut frame = 0_usize;
    let mut work = || {
        if frame.is_multiple_of(30) {
            motion = GalleryMotion::between(
                motion.sample(),
                if frame.is_multiple_of(60) {
                    target.clone()
                } else {
                    grid.clone()
                },
                0.24,
            );
        }
        motion.advance(1.0 / 120.0);
        black_box(motion.sample());
        frame += 1;
    };
    for _ in 0..WARMUP_COUNT {
        work();
    }
    let mut samples = LatencyHistogram::new();
    let measured = Instant::now();
    loop {
        let started = sample_clock_now()?;
        work();
        samples.observe(sample_clock_elapsed_us(started)?);
        if samples.observed >= budget.minimum_samples
            && measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms)
        {
            break;
        }
    }
    Ok(scenario_report(
        "gallery-motion-512",
        &samples,
        WARMUP_COUNT,
        measured.elapsed().as_secs_f64() * 1_000.0,
        budget,
        BTreeMap::from([
            ("itemCount".to_owned(), 512.into()),
            ("budgetSource".to_owned(), "input-replay".into()),
            ("sampleClock".to_owned(), "threadCpuTime".into()),
            ("retargetEveryFrames".to_owned(), 30.into()),
        ]),
    ))
}

fn run_justified_grid(name: &str, budget: Budget) -> Result<ScenarioReport> {
    const ITEM_COUNT: usize = 50_000;
    const WARMUP_COUNT: usize = 64;
    let aspects = [0.5, 1.5, 4.0, 1.0, 0.75, 2.0, 1.333_333]
        .into_iter()
        .cycle()
        .take(ITEM_COUNT)
        .collect::<Vec<_>>();
    let layout = GridLayout::new(&aspects, GridOptions::default());
    let operation = |pass: usize| {
        if name == "grid-reflow-50k" {
            let options = GridOptions {
                width: ((pass % 5) as f64).mul_add(100.0, 900.0),
                target_height: ((pass % 4) as f64).mul_add(40.0, 100.0),
                ..GridOptions::default()
            };
            black_box(GridLayout::new(black_box(&aspects), options));
        } else {
            let mut index = (pass * 17) % ITEM_COUNT;
            let mut intended_x = None;
            for _ in 0..64 {
                if let Some(next) = layout.navigate(Some(index), GridDirection::Down, intended_x, 800.0) {
                    index = next.index;
                    intended_x = next.intended_x;
                    let scroll = black_box(layout.reveal(index, 0.0, 800.0));
                    black_box(layout.visible_range(scroll, scroll + 800.0));
                }
            }
            black_box((index, intended_x));
        }
    };
    for pass in 0..WARMUP_COUNT {
        operation(pass);
    }
    let mut samples = LatencyHistogram::new();
    let measured = Instant::now();
    loop {
        let started = sample_clock_now()?;
        operation(samples.observed);
        samples.observe(sample_clock_elapsed_us(started)?);
        if samples.observed >= budget.minimum_samples
            && measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms)
        {
            break;
        }
    }
    let details = BTreeMap::from([
        ("itemCount".to_owned(), ITEM_COUNT.into()),
        (
            "navigationStepsPerSample".to_owned(),
            if name == "grid-navigation-50k" { 64 } else { 0 }.into(),
        ),
        ("sampleClock".to_owned(), "threadCpuTime".into()),
    ]);
    Ok(scenario_report(
        name,
        &samples,
        WARMUP_COUNT,
        measured.elapsed().as_secs_f64() * 1_000.0,
        budget,
        details,
    ))
}

fn run_media_scheduler(budget: Budget) -> Result<ScenarioReport> {
    const JOBS_PER_PASS: usize = 100_000;
    const ASSET_COUNT: usize = 10_000;
    const WARMUP_COUNT: usize = 1_000;

    let jobs = scheduler_fixture(JOBS_PER_PASS, ASSET_COUNT)?;
    let mut warmup = MediaScheduler::default();
    for job in jobs.iter().take(WARMUP_COUNT).cloned() {
        warmup.submit(job)?;
    }
    while warmup.pop_next().is_some() {}

    let mut samples = LatencyHistogram::new();
    let measured = Instant::now();
    let mut passes = 0_usize;
    let (final_survivors, final_superseded) = loop {
        let mut scheduler = MediaScheduler::default();
        for job in jobs.iter().cloned() {
            let started = sample_clock_now()?;
            scheduler.submit(job)?;
            samples.observe(sample_clock_elapsed_us(started)?);
        }
        let snapshot = scheduler.snapshot();
        let mut survivors = 0_usize;
        while scheduler.pop_next().is_some() {
            survivors = survivors.saturating_add(1);
        }
        black_box(survivors);
        passes = passes.saturating_add(1);
        let enough_samples = samples.observed >= budget.minimum_samples;
        let enough_duration = measured.elapsed().as_millis() >= u128::from(budget.minimum_duration_ms);
        if enough_samples && enough_duration {
            break (survivors, snapshot.superseded_jobs);
        }
    };
    let measured_duration_ms = measured.elapsed().as_secs_f64() * 1_000.0;
    let mut details = BTreeMap::new();
    details.insert("jobsPerPass".to_owned(), JOBS_PER_PASS.into());
    details.insert("assetCount".to_owned(), ASSET_COUNT.into());
    details.insert("passes".to_owned(), passes.into());
    details.insert("sampleClock".to_owned(), "threadCpuTime".into());
    details.insert("survivingJobs".to_owned(), final_survivors.into());
    details.insert("supersededJobs".to_owned(), final_superseded.into());
    Ok(scenario_report(
        "media-scheduler-100k",
        &samples,
        WARMUP_COUNT,
        measured_duration_ms,
        budget,
        details,
    ))
}

fn scheduler_fixture(job_count: usize, asset_count: usize) -> Result<Vec<MediaJob>> {
    (0..job_count)
        .map(|index| {
            let asset_index = index % asset_count.max(1);
            Ok(MediaJob {
                id: Uuid::from_u128(index.saturating_add(1) as u128),
                asset_id: Uuid::from_u128(asset_index.saturating_add(1) as u128),
                priority: match index % 6 {
                    0 => JobPriority::Focus,
                    1 => JobPriority::Visible,
                    2 => JobPriority::Overscan,
                    3 => JobPriority::Predicted,
                    4 => JobPriority::Cache,
                    _ => JobPriority::Metadata,
                },
                geometry_revision: 0,
                source: MediaSource::from_absolute_path(
                    &Path::new(SCHEDULER_FIXTURE_ROOT).join(format!("{asset_index}.jpg")),
                    None,
                    None,
                    None,
                )?,
                kind: MediaJobKind::DecodePreview { max_edge: 640 },
            })
        })
        .collect()
}

fn synthetic_scene(count: usize) -> Vec<SceneNode> {
    const COLUMNS: usize = 250;
    const CELL_WIDTH: f64 = 196.0;
    const CELL_HEIGHT: f64 = 172.0;
    (0..count)
        .map(|index| {
            let column = index % COLUMNS;
            let row = index / COLUMNS;
            SceneNode {
                id: u64::try_from(index).unwrap_or(u64::MAX),
                bounds: WorldRect::from_center_size(
                    [column as f64 * CELL_WIDTH, row as f64 * CELL_HEIGHT],
                    [160.0, 140.0],
                ),
                z_index: 0.0,
            }
        })
        .collect()
}

fn query_viewport(index: usize) -> WorldRect {
    let phase = index as f64 * 0.037;
    WorldRect::from_center_size(
        [
            phase.sin().mul_add(14_000.0, 18_000.0),
            (phase * 0.71).cos().mul_add(9_000.0, 12_000.0),
        ],
        [1_920.0, 1_080.0],
    )
}

fn scenario_report(
    name: &str,
    samples: &LatencyHistogram,
    warmup_count: usize,
    measured_duration_ms: f64,
    budget: Budget,
    mut details: BTreeMap<String, serde_json::Value>,
) -> ScenarioReport {
    let p50_us = samples.percentile(0.50);
    let p95_us = samples.percentile(0.95);
    let p99_us = samples.percentile(0.99);
    let max_us = samples.maximum_us;
    details.insert(
        "quantileResolutionUs".to_owned(),
        serde_json::json!(HISTOGRAM_RESOLUTION_US),
    );
    details.insert(
        "quantileRangeUs".to_owned(),
        serde_json::json!(HISTOGRAM_MAX_US as f64 * HISTOGRAM_RESOLUTION_US),
    );
    details.insert("quantileOverflowCount".to_owned(), samples.overflow_count.into());
    let passed = samples.observed >= budget.minimum_samples
        && measured_duration_ms >= budget.minimum_duration_ms as f64
        && p95_us <= budget.p95_us
        && p99_us <= budget.p99_us
        && max_us <= budget.max_us;
    ScenarioReport {
        name: name.to_owned(),
        sample_count: samples.observed,
        quantile_sample_count: samples.observed,
        warmup_count,
        measured_duration_ms,
        p50_us,
        p95_us,
        p99_us,
        max_us,
        budget,
        passed,
        details,
    }
}

fn deterministic_input_trace() -> Vec<ViewportInputEvent> {
    let mut events = Vec::with_capacity(1_500);
    events.push(ViewportInputEvent::PointerDown { x: 480.0, y: 360.0 });
    for frame in 0..300 {
        let t = frame as f32 / 299.0;
        events.push(ViewportInputEvent::PointerMove {
            x: 480.0 + t * 420.0,
            y: (t * std::f32::consts::TAU * 1.5).sin().mul_add(90.0, 360.0),
            dt_ms: 1_000.0 / 120.0,
        });
    }
    events.push(ViewportInputEvent::PointerUp);
    for _ in 0..360 {
        events.push(ViewportInputEvent::Tick {
            dt_ms: 1_000.0 / 120.0,
        });
    }
    for frame in 0..240 {
        let direction = if frame < 120 { 1.0 } else { -1.0 };
        events.push(ViewportInputEvent::Zoom {
            x: 640.0,
            y: 380.0,
            delta_log2: direction * 0.008,
        });
    }
    for frame in 0..480 {
        let direction = if frame % 160 < 80 { 1.0 } else { -1.0 };
        events.push(ViewportInputEvent::ScrollPan {
            delta_x: 2.5 * direction,
            delta_y: 1.25,
        });
    }
    events
}

fn write_report(path: &Path, json: &str) -> Result<()> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::write(path, format!("{json}\n"))
        .with_context(|| format!("failed to write benchmark report to {}", path.display()))
}

fn git_sha() -> String {
    if let Ok(value) = env::var("GITHUB_SHA")
        && !value.is_empty()
    {
        return value;
    }
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

fn configured_benchmark_machine(mut read_variable: impl FnMut(&str) -> Option<String>) -> Option<String> {
    ["INFINITE_VIEWER_BENCH_MACHINE", "ATLAS_BENCH_MACHINE"]
        .into_iter()
        .find_map(&mut read_variable)
}

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        HISTOGRAM_MAX_US, LatencyHistogram, configured_benchmark_machine, deterministic_input_trace,
        sample_clock_now, scheduler_fixture, synthetic_scene,
    };

    #[test]
    fn canonical_benchmark_machine_precedes_the_compatibility_alias() {
        let both = |name: &str| match name {
            "INFINITE_VIEWER_BENCH_MACHINE" => Some("canonical".to_owned()),
            "ATLAS_BENCH_MACHINE" => Some("compatibility".to_owned()),
            _ => None,
        };
        assert_eq!(configured_benchmark_machine(both).as_deref(), Some("canonical"));

        let compatibility = |name: &str| match name {
            "ATLAS_BENCH_MACHINE" => Some("compatibility".to_owned()),
            _ => None,
        };
        assert_eq!(
            configured_benchmark_machine(compatibility).as_deref(),
            Some("compatibility")
        );
    }

    #[test]
    fn trace_is_large_and_repeatable() {
        let first = deterministic_input_trace();
        let second = deterministic_input_trace();
        assert_eq!(first, second);
        assert!(first.len() > 1_000);
    }

    #[test]
    fn thread_cpu_sample_clock_excludes_wall_clock_sleep() -> anyhow::Result<()> {
        let wall_started = Instant::now();
        let cpu_started = sample_clock_now()?;
        std::thread::sleep(Duration::from_millis(50));

        let wall_elapsed = wall_started.elapsed();
        let cpu_elapsed = cpu_started.try_elapsed()?;
        assert!(wall_elapsed >= Duration::from_millis(40));
        assert!(cpu_elapsed < wall_elapsed / 2);
        Ok(())
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "histogram quantiles are exact bucket values rather than floating-point calculations"
    )]
    fn histogram_percentiles_cover_all_observations() {
        let mut samples = LatencyHistogram::new();
        for value in [1.0, 2.0, 3.0, 4.0, 5.0] {
            samples.observe(value);
        }
        assert_eq!(samples.percentile(0.50), 3.0);
        assert_eq!(samples.percentile(0.95), 5.0);
        assert_eq!(samples.percentile(1.0), 5.0);
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "the maximum is the exact integer microsecond fixture converted to f64"
    )]
    fn histogram_is_bounded_and_preserves_global_maximum() {
        let mut samples = LatencyHistogram::new();
        for value in 0..(HISTOGRAM_MAX_US + 25) {
            samples.observe(value as f64);
        }
        assert_eq!(samples.observed, HISTOGRAM_MAX_US + 25);
        assert_eq!(samples.buckets.len(), HISTOGRAM_MAX_US + 1);
        assert_eq!(samples.overflow_count, 25);
        assert_eq!(samples.maximum_us, (HISTOGRAM_MAX_US + 24) as f64);
    }

    #[test]
    fn scheduler_fixture_creates_latest_wins_pressure() -> anyhow::Result<()> {
        let jobs = scheduler_fixture(100_000, 10_000)?;
        assert_eq!(jobs.len(), 100_000);
        assert_eq!(jobs[0].asset_id, jobs[10_000].asset_id);
        assert_ne!(jobs[0].id, jobs[10_000].id);
        Ok(())
    }

    #[test]
    fn spatial_fixture_has_requested_size() {
        assert_eq!(synthetic_scene(50_000).len(), 50_000);
    }
}
