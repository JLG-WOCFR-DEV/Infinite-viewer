import { access, mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';

import { prepareDesktopArtifactDirectories, resolveDesktopBinaryPath } from './desktop-e2e-support';

const temporaryDirectories: Array<string> = [];

afterEach(async () => {
  await Promise.all(
    temporaryDirectories.splice(0).map((directory) => rm(directory, { recursive: true, force: true })),
  );
});

describe('desktop E2E support', () => {
  it('resolves workflow binary paths from the repository root', () => {
    expect(resolveDesktopBinaryPath('target/debug/atlas-desktop')).toBe(
      resolve(import.meta.dirname, '../..', 'target/debug/atlas-desktop'),
    );
  });

  it('creates log and screenshot directories before WebDriver starts', async () => {
    const artifactRoot = await mkdtemp(resolve(tmpdir(), 'infinite-viewer-e2e-'));
    temporaryDirectories.push(artifactRoot);

    await prepareDesktopArtifactDirectories(artifactRoot);

    await Promise.all(
      ['logs', 'screenshots'].map((directory) =>
        expect(access(resolve(artifactRoot, directory))).resolves.toBeUndefined(),
      ),
    );
  });

  it('builds the real media worker before the native test shell', async () => {
    const packageJson: unknown = JSON.parse(
      await readFile(resolve(import.meta.dirname, '../..', 'package.json'), 'utf8'),
    );
    const scripts =
      typeof packageJson === 'object' && packageJson !== null ? Reflect.get(packageJson, 'scripts') : null;
    const buildCommand =
      typeof scripts === 'object' && scripts !== null ? Reflect.get(scripts, 'build:e2e:desktop') : null;

    expect(typeof buildCommand).toBe('string');
    expect(buildCommand).toContain('cargo build --locked -p atlas-media-worker');
    expect(buildCommand).toContain('tauri build');
  });
});
