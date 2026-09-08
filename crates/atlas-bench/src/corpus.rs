use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use atlas_cache_store::{
    CacheFormat, CacheKey, CacheRepresentation, CacheStore, ColorTarget, ContentHash, encode_rgba_preview,
};
use atlas_catalog_store::{CatalogStore, CatalogStoreConfig};
use atlas_library_scanner::{ScanBatch, ScanCompletion, ScanOptions, ScanProgress, ScanReport, scan_root};
use atlas_media_protocol::MediaSource;
use atlas_media_worker::decode_preview;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Budget, ScenarioReport, required_budget};

const MANIFEST_NAME: &str = "corpus-manifest.json";
const BROWSE_PAGE_SIZE: usize = 256;
const SEARCH_PAGE_SIZE: usize = 40;
const SEARCH_SAMPLE_COUNT: usize = 30;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CorpusManifest {
    schema_version: u32,
    generator_version: String,
    profile: String,
    file_count: usize,
    total_bytes: u64,
    files: Vec<CorpusFile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CorpusFile {
    relative_path: PathBuf,
    byte_length: u64,
    fixture_kind: String,
    expected_scanner_outcome: String,
    expected_decode_outcome: String,
}

#[derive(Debug)]
struct CachedPreview {
    key: CacheKey,
    expected_payload_hash: ContentHash,
}

#[derive(Debug, Default)]
struct ExactSamples {
    values_us: Vec<f64>,
}

impl ExactSamples {
    fn observe(&mut self, latency_us: f64) {
        self.values_us.push(latency_us.max(0.0));
    }

    fn percentile(&self, quantile: f64) -> f64 {
        if self.values_us.is_empty() {
            return 0.0;
        }
        let mut sorted = self.values_us.clone();
        sorted.sort_by(f64::total_cmp);
        let rank = (quantile.clamp(0.0, 1.0) * sorted.len() as f64).ceil().max(1.0) as usize;
        sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
    }

    fn maximum(&self) -> f64 {
        self.values_us.iter().copied().fold(0.0, f64::max)
    }
}

pub fn run(root: &Path, budgets: &BTreeMap<String, Budget>) -> Result<Vec<ScenarioReport>> {
    let manifest = read_manifest(root)?;
    validate_manifest(root, &manifest)?;
    let expected_indexed = manifest
        .files
        .iter()
        .filter(|file| file.expected_scanner_outcome == "indexed")
        .count();
    let expected_issues = manifest
        .files
        .iter()
        .filter(|file| file.expected_scanner_outcome == "scan-error")
        .count();

    let (cold_scan, cold_scan_report) = measure_scan(
        root,
        required_budget(budgets, "corpus-scan-cold")?,
        1,
        "corpus-scan-cold",
        &manifest,
        expected_indexed,
        expected_issues,
    )?;
    let (warm_scan, warm_scan_report) = measure_scan(
        root,
        required_budget(budgets, "corpus-scan-warm")?,
        required_budget(budgets, "corpus-scan-warm")?.minimum_samples,
        "corpus-scan-warm",
        &manifest,
        expected_indexed,
        expected_issues,
    )?;
    ensure!(
        cold_scan.assets == warm_scan.assets,
        "cold and warm scans produced different assets"
    );

    let temporary = tempfile::tempdir().context("failed to create corpus benchmark workspace")?;
    let database_path = temporary.path().join("catalog.sqlite3");
    let catalog_config = CatalogStoreConfig::local_default(database_path.clone());
    let mut catalog = reopen_location_owner_index_upgrade_fixture(&catalog_config)?;
    let catalog_cold = measure_catalog_apply(
        &mut catalog,
        &cold_scan,
        required_budget(budgets, "corpus-catalog-apply-cold")?,
        1,
        "corpus-catalog-apply-cold",
        &database_path,
    )?;
    let warm_apply_budget = required_budget(budgets, "corpus-catalog-apply-warm")?;
    let catalog_warm = measure_catalog_apply(
        &mut catalog,
        &warm_scan,
        warm_apply_budget,
        warm_apply_budget.minimum_samples,
        "corpus-catalog-apply-warm",
        &database_path,
    )?;
    catalog.quick_check()?;
    ensure!(catalog.asset_count()? as usize == expected_indexed);
    let browse = measure_browse(
        &catalog,
        warm_scan.root_id,
        expected_indexed,
        required_budget(budgets, "corpus-browse-page")?,
    )?;

    let mut scenarios = vec![
        cold_scan_report,
        warm_scan_report,
        catalog_cold,
        catalog_warm,
        browse,
    ];
    if manifest.profile == "load-10k" {
        scenarios.push(measure_search(
            &catalog,
            warm_scan.root_id,
            expected_indexed,
            required_budget(budgets, "corpus-search-page")?,
        )?);
    }
    if manifest.profile == "decode-range" {
        scenarios.extend(measure_decode_and_cache(
            root,
            &manifest,
            budgets,
            temporary.path(),
        )?);
    }
    Ok(scenarios)
}

fn reopen_location_owner_index_upgrade_fixture(catalog_config: &CatalogStoreConfig) -> Result<CatalogStore> {
    let bootstrap = CatalogStore::open(catalog_config)?;
    let expected_schema_version = bootstrap.schema_version()?;
    drop(bootstrap);
    let upgrade_fixture = rusqlite::Connection::open(&catalog_config.database_path)?;
    upgrade_fixture.execute_batch(
        "DROP INDEX asset_locations_asset_id_idx;
         DELETE FROM schema_migrations WHERE version = 9;",
    )?;
    drop(upgrade_fixture);
    let catalog = CatalogStore::open(catalog_config)?;
    let actual_schema_version = catalog.schema_version()?;
    ensure!(
        actual_schema_version == expected_schema_version,
        "catalogue fixture changed schema version from {expected_schema_version} to {actual_schema_version}"
    );
    let verification = rusqlite::Connection::open(&catalog_config.database_path)?;
    let owner_index_exists = verification.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM sqlite_master
           WHERE type = 'index' AND name = 'asset_locations_asset_id_idx'
         )",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    ensure!(
        owner_index_exists,
        "catalogue did not restore its location-owner index"
    );
    Ok(catalog)
}

fn read_manifest(root: &Path) -> Result<CorpusManifest> {
    let canonical_root = root
        .canonicalize()
        .with_context(|| format!("failed to resolve corpus root {}", root.display()))?;
    ensure!(canonical_root.is_dir(), "corpus root is not a directory");
    let manifest_path = canonical_root.join(MANIFEST_NAME);
    let bytes =
        fs::read(&manifest_path).with_context(|| format!("failed to read {}", manifest_path.display()))?;
    serde_json::from_slice(&bytes).context("corpus manifest JSON is invalid")
}

fn validate_manifest(root: &Path, manifest: &CorpusManifest) -> Result<()> {
    ensure!(manifest.schema_version == 1, "unsupported corpus schema");
    ensure!(
        !manifest.generator_version.trim().is_empty(),
        "missing generator version"
    );
    ensure!(
        manifest.file_count == manifest.files.len(),
        "manifest file count mismatch"
    );
    ensure!(manifest.file_count >= 12, "corpus is too small");
    let mut paths = HashSet::with_capacity(manifest.files.len());
    let mut observed_bytes = 0_u64;
    for file in &manifest.files {
        ensure!(
            safe_relative_path(&file.relative_path),
            "unsafe corpus relative path"
        );
        ensure!(paths.insert(file.relative_path.clone()), "duplicate corpus path");
        let path = root.join(&file.relative_path);
        let metadata = fs::metadata(&path)
            .with_context(|| format!("missing corpus fixture {}", file.relative_path.display()))?;
        ensure!(metadata.is_file(), "corpus fixture is not a file");
        ensure!(
            metadata.len() == file.byte_length,
            "corpus fixture byte size changed"
        );
        observed_bytes = observed_bytes.saturating_add(metadata.len());
    }
    ensure!(
        observed_bytes == manifest.total_bytes,
        "corpus total byte size changed"
    );
    Ok(())
}

fn safe_relative_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn measure_scan(
    root: &Path,
    budget: Budget,
    passes: usize,
    name: &str,
    manifest: &CorpusManifest,
    expected_indexed: usize,
    expected_issues: usize,
) -> Result<(ScanReport, ScenarioReport)> {
    let mut samples = ExactSamples::default();
    let measured = Instant::now();
    let mut latest = None;
    for _ in 0..passes.max(1) {
        let started = Instant::now();
        let report = scan_root(root, ScanOptions::default())?;
        samples.observe(started.elapsed().as_secs_f64() * 1_000_000.0);
        ensure!(
            report.discovered_count == expected_indexed,
            "unexpected indexed count"
        );
        ensure!(
            report.issues.len() == expected_issues,
            "unexpected scan issue count"
        );
        latest = Some(report);
    }
    let report = latest.context("scan benchmark did not execute")?;
    let mut details = corpus_details(manifest);
    details.insert("indexedCount".to_owned(), expected_indexed.into());
    details.insert("issueCount".to_owned(), expected_issues.into());
    details.insert("passCount".to_owned(), passes.into());
    let scenario = corpus_scenario_report(
        name,
        &samples,
        0,
        measured.elapsed().as_secs_f64() * 1_000.0,
        budget,
        details,
    );
    Ok((report, scenario))
}

fn measure_catalog_apply(
    catalog: &mut CatalogStore,
    scan: &ScanReport,
    budget: Budget,
    passes: usize,
    name: &str,
    database_path: &Path,
) -> Result<ScenarioReport> {
    let mut samples = ExactSamples::default();
    let measured = Instant::now();
    for _ in 0..passes.max(1) {
        let (initial_progress, batch, completion) = staged_snapshot(scan);
        let started = Instant::now();
        catalog.begin_scan(&initial_progress, 300_000)?;
        catalog.apply_scan_batch(&batch, 300_000)?;
        let summary = catalog.complete_scan(&completion)?;
        samples.observe(started.elapsed().as_secs_f64() * 1_000_000.0);
        ensure!(summary.discovered_count == scan.discovered_count);
        ensure!(summary.issue_count == scan.issues.len());
    }
    let mut details = BTreeMap::new();
    details.insert("assetCount".to_owned(), scan.discovered_count.into());
    details.insert("catalogUpgradedFromSchema".to_owned(), 8.into());
    details.insert("passCount".to_owned(), passes.into());
    details.insert(
        "databaseBytes".to_owned(),
        fs::metadata(database_path)
            .map_or(0, |metadata| metadata.len())
            .into(),
    );
    Ok(corpus_scenario_report(
        name,
        &samples,
        0,
        measured.elapsed().as_secs_f64() * 1_000.0,
        budget,
        details,
    ))
}

fn staged_snapshot(scan: &ScanReport) -> (ScanProgress, ScanBatch, ScanCompletion) {
    let scan_id = uuid::Uuid::new_v4();
    let total_count = scan.observed_path_keys.len();
    let initial_progress = ScanProgress {
        scan_id,
        root_id: scan.root_id,
        root_path_key: scan.root_path_key.clone(),
        root_file_id_key: scan.root_file_id_key.clone(),
        root_path_display: scan.root_path_display.clone(),
        root_path: scan.root_path.clone(),
        started_at_ms: scan.started_at_ms,
        processed_count: 0,
        total_count,
        discovered_count: 0,
        skipped_count: 0,
        issue_count: 0,
    };
    let final_progress = ScanProgress {
        processed_count: total_count,
        discovered_count: scan.discovered_count,
        skipped_count: scan.skipped_count,
        issue_count: scan.issues.len(),
        ..initial_progress.clone()
    };
    let batch = ScanBatch {
        progress: final_progress.clone(),
        start_processed_count: 0,
        assets: scan.assets.clone(),
        observed_path_keys: scan.observed_path_keys.clone(),
        observed_paths: scan.observed_paths.clone(),
        issues: scan.issues.clone(),
    };
    let completion = ScanCompletion {
        progress: final_progress,
        completed_at_ms: scan.completed_at_ms,
        reconciliation_safe: scan.reconciliation_safe,
        scan_depth: atlas_library_scanner::ScanDepth::Recursive,
    };
    (initial_progress, batch, completion)
}

fn measure_browse(
    catalog: &CatalogStore,
    root_id: uuid::Uuid,
    expected_total: usize,
    budget: Budget,
) -> Result<ScenarioReport> {
    let mut samples = ExactSamples::default();
    let measured = Instant::now();
    let mut offset = 0_usize;
    let mut observed = 0_usize;
    while offset < expected_total {
        let started = Instant::now();
        let page = catalog.list_browse_assets(root_id, offset, BROWSE_PAGE_SIZE)?;
        samples.observe(started.elapsed().as_secs_f64() * 1_000_000.0);
        ensure!(page.total == expected_total);
        ensure!(!page.assets.is_empty());
        observed = observed.saturating_add(page.assets.len());
        offset = offset.saturating_add(page.assets.len());
    }
    ensure!(observed == expected_total);
    let mut details = BTreeMap::new();
    details.insert("assetCount".to_owned(), expected_total.into());
    details.insert("pageSize".to_owned(), BROWSE_PAGE_SIZE.into());
    details.insert("pageCount".to_owned(), samples.values_us.len().into());
    Ok(corpus_scenario_report(
        "corpus-browse-page",
        &samples,
        0,
        measured.elapsed().as_secs_f64() * 1_000.0,
        budget,
        details,
    ))
}

fn measure_search(
    catalog: &CatalogStore,
    root_id: uuid::Uuid,
    expected_library_total: usize,
    budget: Budget,
) -> Result<ScenarioReport> {
    const QUERY: &str = "image-001";

    let mut samples = ExactSamples::default();
    let measured = Instant::now();
    let mut expected_match_total = None;
    for sample_index in 0..SEARCH_SAMPLE_COUNT {
        let offset = if sample_index.is_multiple_of(2) {
            0
        } else {
            SEARCH_PAGE_SIZE
        };
        let started = Instant::now();
        let page = catalog.search_browse_assets(root_id, QUERY, offset, SEARCH_PAGE_SIZE)?;
        samples.observe(started.elapsed().as_secs_f64() * 1_000_000.0);
        ensure!(page.root_id == root_id);
        ensure!(page.query == QUERY);
        ensure!(page.total > SEARCH_PAGE_SIZE);
        ensure!(!page.assets.is_empty());
        ensure!(
            page.assets
                .iter()
                .all(|result| result.layout_index < expected_library_total)
        );
        match expected_match_total {
            Some(total) => ensure!(page.total == total, "search total changed between samples"),
            None => expected_match_total = Some(page.total),
        }
    }

    let mut details = BTreeMap::new();
    details.insert("assetCount".to_owned(), expected_library_total.into());
    details.insert("query".to_owned(), QUERY.into());
    details.insert("matchCount".to_owned(), expected_match_total.unwrap_or(0).into());
    details.insert("pageSize".to_owned(), SEARCH_PAGE_SIZE.into());
    Ok(corpus_scenario_report(
        "corpus-search-page",
        &samples,
        0,
        measured.elapsed().as_secs_f64() * 1_000.0,
        budget,
        details,
    ))
}

fn measure_decode_and_cache(
    root: &Path,
    manifest: &CorpusManifest,
    budgets: &BTreeMap<String, Budget>,
    temporary_root: &Path,
) -> Result<Vec<ScenarioReport>> {
    let cache = CacheStore::open(temporary_root.join("preview-cache"))?;
    let mut decode_samples = ExactSamples::default();
    let mut write_samples = ExactSamples::default();
    let mut read_samples = ExactSamples::default();
    let decode_started = Instant::now();
    let mut cached = Vec::new();
    let mut decoded_bytes = 0_u64;

    for file in manifest
        .files
        .iter()
        .filter(|file| file.expected_decode_outcome == "decoded")
    {
        let path = root.join(&file.relative_path);
        let source = MediaSource::from_absolute_path(&path, None, Some(file.byte_length), None)?;
        let started = Instant::now();
        let preview = decode_preview(&source, 640)?;
        decode_samples.observe(started.elapsed().as_secs_f64() * 1_000_000.0);
        decoded_bytes = decoded_bytes.saturating_add(preview.rgba.len() as u64);

        let payload = encode_rgba_preview(
            preview.descriptor.width,
            preview.descriptor.height,
            preview.descriptor.stride_bytes,
            &preview.rgba,
        )?;
        let key = CacheKey::new(
            ContentHash::from_bytes(&preview.rgba),
            0,
            1,
            ColorTarget::Srgb,
            CacheRepresentation::FocusPreview,
            640,
            CacheFormat::Rgba,
        )?;
        let started = Instant::now();
        let outcome = cache.write_atomic(&key, &payload)?;
        write_samples.observe(started.elapsed().as_secs_f64() * 1_000_000.0);
        cached.push(CachedPreview {
            key,
            expected_payload_hash: outcome.entry.payload_hash,
        });
    }
    let decode_duration_ms = decode_started.elapsed().as_secs_f64() * 1_000.0;
    let read_started = Instant::now();
    for cached_preview in &cached {
        let started = Instant::now();
        let payload = cache.read_verified(&cached_preview.key, &cached_preview.expected_payload_hash)?;
        read_samples.observe(started.elapsed().as_secs_f64() * 1_000_000.0);
        ensure!(!payload.is_empty());
    }
    let cache_files = cache.list_files()?;
    ensure!(cache_files.len() == cached.len());
    let cache_bytes = cache_files.iter().map(|file| file.byte_size).sum::<u64>();
    let common_details = BTreeMap::from([
        ("fixtureCount".to_owned(), json!(cached.len())),
        ("decodedRgbaBytes".to_owned(), json!(decoded_bytes)),
        ("cacheBytes".to_owned(), json!(cache_bytes)),
    ]);
    Ok(vec![
        corpus_scenario_report(
            "corpus-preview-decode",
            &decode_samples,
            0,
            decode_duration_ms,
            required_budget(budgets, "corpus-preview-decode")?,
            common_details.clone(),
        ),
        corpus_scenario_report(
            "corpus-cache-write",
            &write_samples,
            0,
            decode_duration_ms,
            required_budget(budgets, "corpus-cache-write")?,
            common_details.clone(),
        ),
        corpus_scenario_report(
            "corpus-cache-read",
            &read_samples,
            0,
            read_started.elapsed().as_secs_f64() * 1_000.0,
            required_budget(budgets, "corpus-cache-read")?,
            common_details,
        ),
    ])
}

fn corpus_details(manifest: &CorpusManifest) -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("corpusProfile".to_owned(), json!(manifest.profile)),
        ("generatorVersion".to_owned(), json!(manifest.generator_version)),
        ("manifestFileCount".to_owned(), json!(manifest.file_count)),
        ("corpusBytes".to_owned(), json!(manifest.total_bytes)),
        (
            "fixtureKinds".to_owned(),
            json!(
                manifest
                    .files
                    .iter()
                    .map(|file| file.fixture_kind.as_str())
                    .collect::<HashSet<_>>()
                    .len()
            ),
        ),
    ])
}

fn corpus_scenario_report(
    name: &str,
    samples: &ExactSamples,
    warmup_count: usize,
    measured_duration_ms: f64,
    budget: Budget,
    mut details: BTreeMap<String, Value>,
) -> ScenarioReport {
    let p50_us = samples.percentile(0.50);
    let p95_us = samples.percentile(0.95);
    let p99_us = samples.percentile(0.99);
    let max_us = samples.maximum();
    details.insert("quantileMethod".to_owned(), json!("exact-nearest-rank"));
    details.insert("quantileOverflowCount".to_owned(), json!(0));
    details.insert("residentBytesObserved".to_owned(), json!(resident_bytes()));
    details.insert(
        "residentMetric".to_owned(),
        json!(if cfg!(target_os = "linux") {
            "peak"
        } else {
            "current"
        }),
    );
    let passed = samples.values_us.len() >= budget.minimum_samples
        && measured_duration_ms >= budget.minimum_duration_ms as f64
        && p95_us <= budget.p95_us
        && p99_us <= budget.p99_us
        && max_us <= budget.max_us;
    ScenarioReport {
        name: name.to_owned(),
        sample_count: samples.values_us.len(),
        quantile_sample_count: samples.values_us.len(),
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

#[cfg(target_os = "linux")]
fn resident_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let kibibytes = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?;
    kibibytes.checked_mul(1024)
}

#[cfg(target_os = "macos")]
fn resident_bytes() -> Option<u64> {
    let output = Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let kibibytes = String::from_utf8(output.stdout)
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    kibibytes.checked_mul(1024)
}

#[cfg(target_os = "windows")]
fn resident_bytes() -> Option<u64> {
    let expression = format!("(Get-Process -Id {}).WorkingSet64", std::process::id());
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &expression])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()?.trim().parse().ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
const fn resident_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::{
        CatalogStore, CatalogStoreConfig, ExactSamples, Result, reopen_location_owner_index_upgrade_fixture,
    };

    #[test]
    fn owner_index_upgrade_fixture_preserves_the_current_schema_version() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let config = CatalogStoreConfig::local_default(temporary.path().join("catalog.sqlite3"));
        let current = CatalogStore::open(&config)?.schema_version()?;

        let reopened = reopen_location_owner_index_upgrade_fixture(&config)?;

        assert_eq!(reopened.schema_version()?, current);
        Ok(())
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "exact corpus quantiles select an existing measured sample"
    )]
    fn exact_samples_do_not_clip_long_phases() {
        let mut samples = ExactSamples::default();
        for value in [90_000.0, 580_000.0, 8_600_000.0] {
            samples.observe(value);
        }
        assert_eq!(samples.percentile(0.50), 580_000.0);
        assert_eq!(samples.percentile(0.95), 8_600_000.0);
        assert_eq!(samples.maximum(), 8_600_000.0);
    }
}
