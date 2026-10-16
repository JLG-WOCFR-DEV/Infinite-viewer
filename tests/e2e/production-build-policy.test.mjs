import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

import { productionBuildPlan, runProductionBuildSteps } from '../../scripts/production-build-policy.mjs';

const root = resolve(import.meta.dirname, '../..');

describe('production build policy', () => {
  it.each([
    'VITE_INFINITE_VIEWER_E2E',
    'VITE_ATLAS_E2E',
    'INFINITE_VIEWER_E2E_BINARY',
    'ATLAS_E2E_BINARY',
    'INFINITE_VIEWER_TEST_PROFILE_ROOT',
    'ATLAS_TEST_PROFILE_ROOT',
    'INFINITE_VIEWER_SOURCE_E2E_FIXTURE',
    'WDIO_EMBEDDED_SERVER',
    'TAURI_WEBDRIVER_PORT',
    'CARGO_FEATURE_E2E',
    'TAURI_CONFIG',
    'RUSTFLAGS',
    'CARGO_ENCODED_RUSTFLAGS',
    'CARGO_BUILD_RUSTFLAGS',
    'CARGO_BUILD_TARGET',
    'CARGO_TARGET_DIR',
    'CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS',
    'CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS',
    'CARGO_PROFILE_RELEASE_OPT_LEVEL',
  ])('rejects ambient %s, including an empty value, without exposing its contents', (key) => {
    for (const value of ['', '0', 'private-value-not-for-logs']) {
      const attempt = () => productionBuildPlan(root, [], { [key]: value });
      expect(attempt).toThrow('Production build rejected:');
      expect(attempt).not.toThrow('private-value-not-for-logs');
    }
  });

  it.each([
    ['--features', 'e2e'],
    ['--config', 'tests/e2e/tauri.e2e.conf.json'],
    ['--debug'],
    ['--target'],
    ['--target', '--features=e2e'],
    ['--target', 'aarch64-apple-darwin', '--features', 'e2e'],
  ])('refuses injected build options: %j', (...args) => {
    expect(() => productionBuildPlan(root, args, {})).toThrow('accepts only');
  });

  it('requires production mode and a canonical distribution request', () => {
    expect(() => productionBuildPlan(root, [], { NODE_ENV: 'development' })).toThrow('NODE_ENV');
    expect(() => productionBuildPlan(root, [], { INFINITE_VIEWER_DISTRIBUTION_BUILD: '0' })).toThrow(
      'marker',
    );
  });

  it('propagates the target and distribution request to both real build steps', () => {
    const environment = { PATH: 'toolchain', NODE_ENV: 'production' };
    const plan = productionBuildPlan(root, ['--target', 'aarch64-apple-darwin'], environment);
    const calls = [];
    runProductionBuildSteps(plan, (step, childEnvironment) => {
      calls.push(step.name);
      expect(step.args.slice(-2)).toEqual(['--target', 'aarch64-apple-darwin']);
      expect(childEnvironment.INFINITE_VIEWER_DISTRIBUTION_BUILD).toBe('1');
      expect(childEnvironment.NODE_ENV).toBe('production');
      return { status: 0, signal: null };
    });
    expect(calls).toEqual(['media-worker', 'desktop']);
    expect(environment).toEqual({ PATH: 'toolchain', NODE_ENV: 'production' });
    expect(plan.steps[0].args).toContain('--release');
    expect(plan.steps[1].args).not.toContain('--debug');
    expect(plan.steps.every((step) => !step.args.includes('--features'))).toBe(true);
    expect(plan.steps[1].args).toContain('--no-bundle');
  });

  it.each([
    { status: 1, signal: null },
    { status: null, signal: 'SIGTERM' },
    { status: 0, signal: null, error: new Error('spawn failure') },
  ])('never starts the desktop after a worker build failure: %j', (failure) => {
    const calls = [];
    expect(() =>
      runProductionBuildSteps(productionBuildPlan(root, [], {}), (step) => {
        calls.push(step.name);
        return failure;
      }),
    ).toThrow('media-worker');
    expect(calls).toEqual(['media-worker']);
  });

  it('rejects contamination through the actual npm command entry point before any build', () => {
    const result = spawnSync(process.execPath, [resolve(root, 'scripts/build-production-desktop.mjs')], {
      cwd: root,
      encoding: 'utf8',
      timeout: 5_000,
      env: { ...process.env, NODE_ENV: 'production', VITE_ATLAS_E2E: 'private-value-not-for-logs' },
    });
    expect(result.status).toBe(1);
    expect(result.stderr).toContain('test-specific environment');
    expect(result.stderr).not.toContain('private-value-not-for-logs');
    expect(result.stdout).toBe('');
  });
});
