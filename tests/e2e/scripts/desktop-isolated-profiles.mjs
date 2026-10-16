import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export async function runWithIsolatedDesktopProfiles(specs, run) {
  if (specs.length === 0) throw new Error('No desktop scenarios were selected.');
  const results = [];
  for (const spec of specs) {
    // oxlint-disable-next-line no-await-in-loop -- Each scenario owns its catalogue and native process until cleanup completes.
    const profileRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-profile-'));
    try {
      // oxlint-disable-next-line no-await-in-loop -- Native scenarios must never overlap on the same application bundle.
      results.push({ spec, ...(await run(spec, profileRoot)) });
    } finally {
      // oxlint-disable-next-line no-await-in-loop -- Do not start another application while the previous profile still exists.
      await rm(profileRoot, { recursive: true, force: true });
    }
  }
  return { passed: results.every((result) => result.code === 0 && !result.launchFailed), results };
}
