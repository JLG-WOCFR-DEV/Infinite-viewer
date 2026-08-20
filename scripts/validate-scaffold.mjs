import { access, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const requiredPaths = [
  'Cargo.toml',
  'package.json',
  'apps/desktop/package.json',
  'apps/delivery-lab/Cargo.toml',
  'apps/delivery-lab/src/main.rs',
  'apps/desktop/src-tauri/Cargo.toml',
  'apps/desktop/src-tauri/src/bin/infinite-viewer.rs',
  'apps/desktop/src-tauri/src/catalog_migration.rs',
  'apps/desktop/src-tauri/src/viewport_host.rs',
  'apps/desktop/src-tauri/src/media_worker_host.rs',
  'apps/desktop/src-tauri/src/preview_cache.rs',
  'apps/desktop/src/hooks/use-media-preview-pipeline.ts',
  'apps/desktop/src/hooks/use-viewport-input.ts',
  'apps/desktop/src/hooks/viewport-input-coalescing.ts',
  'apps/desktop/src/hooks/browse-window-scheduling.ts',
  'apps/desktop/src/hooks/use-browse-page-window.ts',
  'apps/desktop/src/stores/library-window.ts',
  'crates/cache-store/Cargo.toml',
  'crates/catalog-store/Cargo.toml',
  'crates/catalog-store/migrations/0001_core.sql',
  'crates/catalog-store/migrations/0002_fts5.sql',
  'crates/catalog-store/migrations/0003_browse.sql',
  'crates/catalog-store/migrations/0004_search_join.sql',
  'crates/catalog-store/migrations/0005_search_layout.sql',
  'crates/catalog-store/migrations/0006_scan_leases.sql',
  'crates/catalog-store/migrations/0007_native_paths.sql',
  'crates/catalog-store/migrations/0008_snapshot_staging.sql',
  'crates/geometry-core/Cargo.toml',
  'crates/library-scanner/Cargo.toml',
  'crates/media-worker/Cargo.toml',
  'crates/media-worker/src/bin/infinite-viewer-media-worker.rs',
  'crates/media-worker/src/cli.rs',
  'crates/media-worker/src/codec.rs',
  'crates/media-worker/src/runtime.rs',
  'crates/media-protocol/src/lib.rs',
  'crates/native-file-id/Cargo.toml',
  'crates/native-file-id/src/lib.rs',
  'crates/native-path-key/Cargo.toml',
  'crates/native-path-key/src/lib.rs',
  'crates/viewport-engine/Cargo.toml',
  'crates/renderer-wgpu/Cargo.toml',
  'crates/renderer-wgpu/src/shaders/synthetic.wgsl',
  'packages/contracts/package.json',
  'packages/contracts/src/media.ts',
  'packages/contracts/src/browse.ts',
  'packages/ui/package.json',
  'apps/hdr-lab/Cargo.toml',
  'crates/color-core/Cargo.toml',
  'crates/capture-core/Cargo.toml',
  'crates/delivery-core/Cargo.toml',
  'crates/delivery-queue/Cargo.toml',
  'crates/delivery-runtime/Cargo.toml',
  'crates/delivery-runtime/src/lib.rs',
  'crates/provider-local-folder/Cargo.toml',
  'crates/provider-filen-cli/Cargo.toml',
  'docs/capture-hdr-foundation.md',
  'docs/adr/0013-rust-first-capture-sibling.md',
  'docs/adr/0020-persistent-delivery-execution.md',
  'docs/adr/0021-bounded-external-processes.md',
  'docs/adr/0024-reversible-native-path-identity.md',
  'docs/adr/0025-snapshot-staging-and-file-identity-reconciliation.md',
  'docs/catalog-v7-migration-test-plan.md',
  'docs/v21f-location-key-boundary-test-plan.md',
  'docs/delivery-runtime-0.6.md',
  'docs/codex-handoff-0.6.md',
  'docs/browse-0.3.md',
];

const jsonPaths = [
  'package.json',
  'apps/desktop/package.json',
  'apps/desktop/src-tauri/tauri.conf.json',
  'packages/contracts/package.json',
  'packages/ui/package.json',
];

const root = process.cwd();
const failures = [];

await Promise.all(
  requiredPaths.map(async (relativePath) => {
    try {
      await access(resolve(root, relativePath));
    } catch {
      failures.push(`Missing: ${relativePath}`);
    }
  }),
);

await Promise.all(
  jsonPaths.map(async (jsonPath) => {
    try {
      JSON.parse(await readFile(resolve(root, jsonPath), 'utf8'));
    } catch (error) {
      failures.push(`Invalid JSON in ${jsonPath}: ${String(error)}`);
    }
  }),
);

if (failures.length > 0) {
  console.error(failures.toSorted((left, right) => left.localeCompare(right)).join('\n'));
  process.exitCode = 1;
} else {
  console.log(`Infinite Viewer scaffold validated: ${requiredPaths.length} required artifacts found.`);
}
