import { resolve } from 'node:path';

const harnessVariable =
  /^(?:VITE_(?:INFINITE_VIEWER|ATLAS)_E2E|(?:INFINITE_VIEWER|ATLAS)_(?:.*E2E.*|TEST_PROFILE_ROOT)|WDIO_.*|TAURI_WEBDRIVER_.*|CARGO_FEATURE_E2E)$/u;
const compilerOverride =
  /^(?:RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|CARGO_BUILD_RUSTFLAGS|CARGO_BUILD_TARGET|CARGO_TARGET_DIR|CARGO_TARGET_.*_RUSTFLAGS|CARGO_PROFILE_.*)$/u;

export function productionBuildPlan(root, args, environment, node = process.execPath) {
  let target;
  if (args.length > 0) {
    if (args.length !== 2 || args[0] !== '--target' || !/^[a-z0-9_]+(?:-[a-z0-9_]+){2,3}$/u.test(args[1])) {
      throw new Error('Production build accepts only an optional --target <Rust target triple>.');
    }
    target = args[1];
  }
  const keys = Object.keys(environment).filter((key) => environment[key] !== undefined);
  if (keys.some((key) => harnessVariable.test(key))) {
    throw new Error('Production build rejected: test-specific environment is present.');
  }
  if (keys.some((key) => compilerOverride.test(key))) {
    throw new Error('Production build rejected: an ambient Cargo or compiler override is present.');
  }
  if (environment.TAURI_CONFIG !== undefined) {
    throw new Error('Production build rejected: an ambient Tauri configuration override is present.');
  }
  if (environment.NODE_ENV !== undefined && environment.NODE_ENV !== 'production') {
    throw new Error('Production build requires NODE_ENV to be absent or production.');
  }
  if (
    environment.INFINITE_VIEWER_DISTRIBUTION_BUILD !== undefined &&
    environment.INFINITE_VIEWER_DISTRIBUTION_BUILD !== '1'
  ) {
    throw new Error('Production build marker must be absent or exactly 1.');
  }
  const targetArguments = target ? ['--target', target] : [];
  return {
    target: target ?? null,
    environment: { ...environment, NODE_ENV: 'production', INFINITE_VIEWER_DISTRIBUTION_BUILD: '1' },
    steps: [
      {
        name: 'media-worker',
        command: 'cargo',
        args: [
          'build',
          '--release',
          '--locked',
          '-p',
          'infinite-viewer-media-worker',
          '--bin',
          'infinite-viewer-media-worker',
          '--bin',
          'atlas-media-worker',
          ...targetArguments,
        ],
      },
      {
        name: 'desktop',
        command: node,
        args: [
          resolve(root, 'node_modules/@tauri-apps/cli/tauri.js'),
          'build',
          '--no-bundle',
          ...targetArguments,
        ],
      },
    ],
  };
}

export function runProductionBuildSteps(plan, run) {
  for (const step of plan.steps) {
    const result = run(step, plan.environment);
    if (result.error || result.signal || result.status !== 0) {
      throw new Error(`Production build failed at ${step.name}.`);
    }
  }
}
