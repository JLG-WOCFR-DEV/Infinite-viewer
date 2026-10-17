import { spawnSync } from 'node:child_process';
import { chmod, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';

const root = resolve(import.meta.dirname, '../..');
let directory;

// Exercise the installed macOS bundler with the real target and feature declarations.
// Stub executables are copied only; they are never launched or signed.
describe.skipIf(process.platform !== 'darwin')('production app executable selection', () => {
  beforeAll(async () => {
    const artifacts = join(root, 'artifacts/production-bundle-tests');
    await mkdir(artifacts, { recursive: true });
    directory = await mkdtemp(join(artifacts, 'binaries-'));
    const manifest = await readFile(join(root, 'apps/desktop/src-tauri/Cargo.toml'), 'utf8');
    const binaryDeclarations = manifest.match(/\[\[bin\]\][\s\S]*?(?=\n\[features\])/u)?.[0];
    const featureDeclarations = manifest.match(/\[features\][\s\S]*?(?=\n\[lints\.rust\])/u)?.[0];
    if (!binaryDeclarations || !featureDeclarations) throw new Error('Desktop target declarations missing');
    // Test-only dependencies are irrelevant to bundling. Keep feature names and defaults unchanged.
    const features = featureDeclarations.replaceAll(/"dep:[^"]+",?/gu, '');
    await mkdir(join(directory, 'src/bin'), { recursive: true });
    await mkdir(join(directory, 'target/release'), { recursive: true });
    await writeFile(
      join(directory, 'Cargo.toml'),
      `[workspace]\n[package]\nname = "infinite-viewer-desktop"\nversion = "0.0.1"\nedition = "2024"\nautobins = false\ndefault-run = "infinite-viewer"\n\n${binaryDeclarations}${features}`,
    );
    await writeFile(join(directory, 'src/main.rs'), 'fn main() {}\n');
    await writeFile(join(directory, 'src/bin/infinite-viewer.rs'), 'fn main() {}\n');
    await writeFile(
      join(directory, 'tauri.conf.json'),
      JSON.stringify({
        productName: 'Bundle selection fixture',
        identifier: 'fr.jlgwocfr.infinite-viewer.bundle-test',
        version: '0.0.1',
        bundle: { active: true, targets: ['app'] },
      }),
    );
    // Keep a stale compatibility binary present for every case, including default production.
    await Promise.all(
      ['infinite-viewer', 'atlas-desktop'].map(async (name) => {
        const path = join(directory, 'target/release', name);
        await writeFile(path, '#!/bin/sh\nexit 77\n');
        await chmod(path, 0o755);
      }),
    );
  });

  afterAll(async () => {
    if (directory) await rm(directory, { recursive: true, force: true });
  });

  async function bundledExecutables(features = []) {
    const environment = { ...process.env };
    for (const key of Object.keys(environment)) {
      if (key.startsWith('TAURI_') || key.startsWith('CARGO_') || key.startsWith('APPLE_')) {
        delete environment[key];
      }
    }
    const result = spawnSync(
      process.execPath,
      [
        join(root, 'node_modules/@tauri-apps/cli/tauri.js'),
        'bundle',
        '--bundles',
        'app',
        '--no-sign',
        ...(features.length ? ['--features', features.join(',')] : []),
      ],
      { cwd: directory, env: environment, encoding: 'utf8', timeout: 30_000 },
    );
    expect(result.error).toBeUndefined();
    if (result.status !== 0) throw new Error(`Fixture bundling failed: ${result.stderr}`);
    return (
      await readdir(
        join(directory, 'target/release/bundle/macos/Bundle selection fixture.app/Contents/MacOS'),
      )
    ).toSorted();
  }

  it('excludes the compatibility executable even when a stale copy is available', async () => {
    expect(await bundledExecutables()).toEqual(['infinite-viewer']);
  });

  it('preserves explicitly requested compatibility builds', async () => {
    expect(await bundledExecutables(['legacy-desktop-binary'])).toEqual(['atlas-desktop', 'infinite-viewer']);
  });
});
