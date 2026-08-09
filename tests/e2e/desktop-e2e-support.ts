import { mkdir } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const e2eRoot = dirname(fileURLToPath(import.meta.url));
const repositoryRoot = resolve(e2eRoot, '../..');

export const desktopArtifactRoot = resolve(e2eRoot, 'artifacts/desktop');

export function resolveDesktopBinaryPath(configuredBinary: string): string {
  return resolve(repositoryRoot, configuredBinary);
}

export async function prepareDesktopArtifactDirectories(artifactRoot = desktopArtifactRoot): Promise<void> {
  await Promise.all(
    ['logs', 'screenshots'].map((directory) => mkdir(resolve(artifactRoot, directory), { recursive: true })),
  );
}
