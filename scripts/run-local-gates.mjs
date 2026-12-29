import { spawn, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { arch, cpus, homedir, hostname, platform as hostPlatform, release, totalmem } from 'node:os';
import { isAbsolute, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { checkPythonEnvironment, resolvePythonExecutable } from './python-environment.mjs';

export const LOCAL_GATE_PROFILES = Object.freeze(['fast', 'quality', 'native', 'performance', 'full', 'v2']);

const workspaceRoot = resolve(fileURLToPath(new URL('../', import.meta.url)));
const nativePlatforms = new Set(['darwin', 'linux', 'win32']);

const npmStep = (id, label, script, options = {}) => ({
  id,
  label,
  command: 'npm',
  args: ['run', script],
  externalNetwork: false,
  ...options,
});
const cargoStep = (id, label, args, options = {}) => ({
  id,
  label,
  command: 'cargo',
  args,
  externalNetwork: false,
  ...options,
});
const nodeStep = (id, label, args, options = {}) => ({
  id,
  label,
  command: 'node',
  args,
  externalNetwork: false,
  ...options,
});
const pythonStep = (id, label, args, options = {}) => ({
  id,
  label,
  command: 'python',
  args,
  externalNetwork: false,
  requiresPython: true,
  ...options,
});
const always = { alwaysAfterFailure: true };

const fastSteps = Object.freeze([
  npmStep('preflight-sanitize', 'Sanitize existing local evidence', 'sanitize:artifacts'),
  npmStep('contracts', 'Repository contracts', 'validate:local', { requiresPython: true }),
  npmStep('toml', 'TOML formatting and schema', 'toml:check'),
  npmStep('format', 'Frontend formatting', 'format:check'),
  npmStep('lint', 'Frontend lint', 'lint'),
  npmStep('typecheck', 'TypeScript typecheck', 'typecheck'),
  npmStep('unit', 'Workspace unit tests', 'test'),
  // Lot C3: the frozen V1 shares its codecs with the v2. This decodes every fixture of the repository through
  // the V1 and compares what comes out with the recorded hashes; the test is ignored on a platform without any.
  cargoStep(
    'v1-bytes',
    'V1 decoded bytes on the repository fixtures',
    ['test', '--locked', '-p', 'infinite-viewer-media-worker', '--test', 'v1_bytes'],
    { testSummary: 'cargo-test' },
  ),
]);

const qualitySteps = Object.freeze([
  npmStep('quality-tools', 'Required local quality tools', 'quality:tools', {
    args: ['run', 'quality:tools', '--', '--strict-quality'],
  }),
  npmStep('frontend-coverage', 'Frontend coverage', 'coverage:frontend'),
  npmStep('frontend-artifact-safety', 'Frontend artifact safety', 'validate:artifact-safety', always),
  npmStep('react-doctor', 'React Doctor', 'react:doctor'),
  npmStep('browser-e2e', 'Browser E2E', 'test:e2e:browser'),
  npmStep('browser-sanitize', 'Sanitize browser evidence', 'sanitize:artifacts', always),
  npmStep('browser-artifact-safety', 'Browser artifact safety', 'validate:artifact-safety', always),
  npmStep('rust-format', 'Rust formatting', 'cargo:fmt'),
  cargoStep('rust-core-check', 'Rust core check', [
    'check',
    '--locked',
    '--workspace',
    '--exclude',
    'infinite-viewer-desktop',
    '--all-targets',
    '--all-features',
  ]),
  cargoStep('rust-core-clippy', 'Rust core Clippy', [
    'clippy',
    '--locked',
    '--workspace',
    '--exclude',
    'infinite-viewer-desktop',
    '--all-targets',
    '--all-features',
    '--',
    '-D',
    'warnings',
  ]),
  cargoStep('rust-core-nextest', 'Rust core Nextest', [
    'nextest',
    'run',
    '--locked',
    '--workspace',
    '--exclude',
    'infinite-viewer-desktop',
    '--all-features',
    '--profile',
    'ci',
    '--show-progress',
    'none',
    '--status-level',
    'all',
    '--final-status-level',
    'all',
    '--color',
    'never',
  ]),
  cargoStep('delivery-smoke', 'Local delivery smoke', [
    'run',
    '--locked',
    '-p',
    'atlas-delivery-lab',
    '--',
    'smoke-local',
  ]),
  cargoStep('hdr-smoke', 'HDR synthetic inspection', [
    'run',
    '--locked',
    '-p',
    'atlas-hdr-lab',
    '--',
    'inspect-synthetic',
  ]),
  cargoStep('rust-core-doc-tests', 'Rust core documentation tests', [
    'test',
    '--locked',
    '--workspace',
    '--exclude',
    'infinite-viewer-desktop',
    '--all-features',
    '--doc',
  ]),
  nodeStep('cargo-machete', 'Unused Rust dependencies', ['scripts/cargo-machete.mjs']),
  cargoStep('cargo-deny-policy', 'Rust dependency policy', ['deny', 'check', 'bans', 'licenses', 'sources']),
  nodeStep('rust-core-doc', 'Rust core documentation', [
    'scripts/cargo-doc.mjs',
    '--exclude',
    'infinite-viewer-desktop',
  ]),
  cargoStep('rust-coverage', 'Rust core coverage', [
    'llvm-cov',
    'nextest',
    '--locked',
    '--workspace',
    '--exclude',
    'infinite-viewer-desktop',
    '--all-features',
    '--profile',
    'ci',
    '--lcov',
    '--output-path',
    'artifacts/coverage/rust.lcov',
  ]),
  npmStep('rust-evidence-sanitize', 'Sanitize Rust evidence', 'sanitize:artifacts', always),
  npmStep('rust-artifact-safety', 'Rust artifact safety', 'validate:artifact-safety', always),
  npmStep('desktop-web-build', 'Desktop WebView build', 'build', {
    args: ['run', 'build', '--workspace', '@infinite-viewer/desktop'],
  }),
  npmStep(
    'production-frontend-boundary',
    'Production frontend excludes E2E controls',
    'validate:production-frontend',
  ),
  cargoStep('desktop-check', 'Native desktop check', [
    'check',
    '--locked',
    '-p',
    'infinite-viewer-desktop',
    '--all-targets',
    '--all-features',
  ]),
  cargoStep('desktop-clippy', 'Native desktop Clippy', [
    'clippy',
    '--locked',
    '-p',
    'infinite-viewer-desktop',
    '--all-targets',
    '--all-features',
    '--',
    '-D',
    'warnings',
  ]),
  cargoStep('desktop-tests', 'Native desktop unit tests', [
    'test',
    '--locked',
    '-p',
    'infinite-viewer-desktop',
    '--lib',
    '--all-features',
  ]),
  nodeStep('desktop-doc', 'Native desktop documentation', [
    'scripts/cargo-doc.mjs',
    '--package',
    'infinite-viewer-desktop',
  ]),
]);

const performanceSteps = Object.freeze([
  npmStep('benchmark-smoke', 'Optimized percentile benchmark', 'bench:smoke', {
    cleanPaths: ['artifacts/benchmarks/smoke.json'],
  }),
  nodeStep(
    'benchmark-smoke-summary',
    'Benchmark summary',
    ['scripts/write-benchmark-summary.mjs', 'artifacts/benchmarks/smoke.json'],
    {
      ...always,
      summarizes: { producerId: 'benchmark-smoke', path: 'artifacts/benchmarks/smoke.json' },
    },
  ),
  npmStep('benchmark-corpus', 'Optimized 10k and decode-range corpus gates', 'bench:corpus', {
    cleanPaths: ['artifacts/benchmarks/corpus-load.json', 'artifacts/benchmarks/corpus-decode.json'],
  }),
  pythonStep('benchmark-json-schemas', 'Benchmark JSON schemas', ['scripts/validate-json-schemas.py'], {
    dependsOn: ['benchmark-corpus'],
  }),
  nodeStep(
    'benchmark-load-summary',
    '10k load benchmark summary',
    ['scripts/write-benchmark-summary.mjs', 'artifacts/benchmarks/corpus-load.json'],
    {
      ...always,
      summarizes: { producerId: 'benchmark-corpus', path: 'artifacts/benchmarks/corpus-load.json' },
    },
  ),
  nodeStep(
    'benchmark-decode-summary',
    'Decode benchmark summary',
    ['scripts/write-benchmark-summary.mjs', 'artifacts/benchmarks/corpus-decode.json'],
    {
      ...always,
      summarizes: { producerId: 'benchmark-corpus', path: 'artifacts/benchmarks/corpus-decode.json' },
    },
  ),
  npmStep('benchmark-sanitize', 'Sanitize benchmark evidence', 'sanitize:artifacts', always),
  npmStep('benchmark-artifact-safety', 'Benchmark artifact safety', 'validate:artifact-safety', always),
]);

const soakSteps = Object.freeze([
  nodeStep('soak-core', 'Strict core soak', ['scripts/smoke-core.mjs', '--strict'], {
    cleanPaths: ['artifacts/smoke/core.json'],
  }),
  npmStep('soak-benchmark', 'Optimized extended benchmark', 'bench:ci', {
    cleanPaths: ['artifacts/benchmarks/ci.json'],
  }),
  nodeStep(
    'soak-benchmark-summary',
    'Extended benchmark summary',
    ['scripts/write-benchmark-summary.mjs', 'artifacts/benchmarks/ci.json'],
    {
      ...always,
      summarizes: { producerId: 'soak-benchmark', path: 'artifacts/benchmarks/ci.json' },
    },
  ),
  npmStep('soak-sanitize', 'Sanitize soak evidence', 'sanitize:artifacts', always),
  npmStep('soak-artifact-safety', 'Soak artifact safety', 'validate:artifact-safety', always),
]);

const dependencyAuditSteps = Object.freeze([
  {
    ...npmStep('audit-frontend', 'Frontend dependency audit', 'audit:frontend'),
    externalNetwork: true,
  },
  {
    ...cargoStep('audit-rust-advisories', 'Rust advisory policy', ['deny', 'check', 'advisories']),
    externalNetwork: true,
  },
  {
    ...cargoStep('audit-rustsec', 'RustSec audit', ['audit']),
    externalNetwork: true,
  },
]);

// v2 members (ADR 0035), outside default-members: the same packages as the `cargo v2-*` aliases, which
// `validate-local-automation.mjs` checks. The list had lost the transport, the worker and the preview cache (lot C2).
const v2Packages = Object.freeze([
  '-p',
  'infinite-viewer-gpui',
  '-p',
  'infinite-viewer-controller',
  '-p',
  'infinite-viewer-viewport-engine',
  '-p',
  'infinite-viewer-ui-kit',
  '-p',
  'infinite-viewer-viewport-surface',
  '-p',
  'infinite-viewer-viewport-renderer',
  '-p',
  'infinite-viewer-decoded-image',
  '-p',
  'infinite-viewer-color-management',
  '-p',
  'infinite-viewer-media-decode',
  '-p',
  'infinite-viewer-media-transport',
  '-p',
  'infinite-viewer-decode-worker',
  '-p',
  'infinite-viewer-preview-cache',
  '-p',
  'infinite-viewer-v2-conformance',
]);

/**
 * The v2 profile. Every OS: rustfmt, strict Clippy and Nextest on the v2 members, which run the headless GPUI tests
 * and the headless accessibility snapshot, then the decoders on the photo corpus when `INFINITE_VIEWER_V2_CORPUS`
 * names its folder. The report says what the run covered (lot C2): how many tests ran and how many the runner
 * skipped, and whether the corpus was there. Then it drives the real app, so it opens windows for a few minutes and
 * needs an unlocked session: the viewport-layer autotest (its checks depend on macOS, Windows, Wayland or X11), the
 * NSAccessibility snapshot and keyboard-focus walk on macOS, then the startup, memory and size benchmark on a
 * product build. The budgets
 * gate macOS; Windows and Linux publish them.
 */
/**
 * The Cargo profile of the v2 product build that the benchmark measures (point 4 of the macOS refocus): thin LTO
 * and one codegen unit cut the stripped binary by 12 % for about four minutes per build. `release-v2-fat` saves
 * 9 % more and is kept for packaging; `release` stays as the frozen V1 builds it.
 */
export const V2_PRODUCT_PROFILE = 'release-v2-thin';

/** `SKIPPED` of `scripts/v2-gates.py`: what its corpus gate exits with when the corpus is not on the machine. */
export const CORPUS_SKIPPED_EXIT_CODE = 77;

/** Where the corpus gate says what it covered; `sys.platform` in Python is `process.platform` here. */
export function corpusCoveragePath(platform) {
  return `artifacts/v2/local-gates/corpus-gate-${platform}.json`;
}

/**
 * What a Nextest run covered, from the summary line it prints last:
 * `Summary [ 3.284s] 70 tests run: 70 passed (1 flaky), 2 failed, 1 skipped`. A cancelled run prints `65/70 tests
 * run`. Returns null when the output holds no summary.
 */
export function parseNextestSummary(output) {
  // oxlint-disable-next-line no-control-regex
  const plain = output.replaceAll(/\u001B\[[0-9;]*m/g, '');
  const summary = [...plain.matchAll(/^\s*Summary \[[^\]]*\]\s+(\d+)(?:\/(\d+))? tests? run: (.*)$/gm)].at(
    -1,
  );
  if (!summary) return null;
  const [, run, planned, outcomes] = summary;
  const count = (outcome) => Number(outcomes.match(new RegExp(`(\\d+) ${outcome}`))?.[1] ?? 0);
  return {
    run: Number(run),
    planned: Number(planned ?? run),
    passed: count('passed'),
    failed: count('failed') + count('timed out') + count('exec failed'),
    skipped: count('skipped'),
    flaky: count('flaky'),
  };
}

/**
 * What a `cargo test` run covered, from the `test result:` line of each test binary:
 * `test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out`. An ignored test is a skipped one.
 * Returns null when the output holds no such line.
 */
export function parseCargoTestSummary(output) {
  // oxlint-disable-next-line no-control-regex
  const plain = output.replaceAll(/\u001B\[[0-9;]*m/g, '');
  const results = [...plain.matchAll(/^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;/gm)];
  if (results.length === 0) return null;
  const total = (index) => results.reduce((sum, result) => sum + Number(result[index]), 0);
  const [passed, failed, skipped] = [total(1), total(2), total(3)];
  return { run: passed + failed, planned: passed + failed, passed, failed, skipped, flaky: 0 };
}

const TEST_SUMMARY_PARSERS = Object.freeze({
  nextest: parseNextestSummary,
  'cargo-test': parseCargoTestSummary,
});

/**
 * What a step's exit says. A step that may skip itself (`selfSkip`) is skipped, not passed, when it exits with its
 * agreed code. A test step (`testSummary`) that passes without saying what it ran fails: a green run whose coverage is
 * unknown is what lot C2 removes.
 */
export function stepOutcome(step, exitCode, signal, output = '') {
  if (step.selfSkip && exitCode === step.selfSkip.exitCode) {
    return { status: 'skip', reason: step.selfSkip.reason, selfSkipped: true, exitCode, signal };
  }
  const tests = step.testSummary ? (TEST_SUMMARY_PARSERS[step.testSummary]?.(output) ?? null) : null;
  const counted = tests ? { tests } : {};
  if (exitCode !== 0) return { status: 'fail', exitCode, signal, ...counted };
  if (step.testSummary && !tests) {
    return {
      status: 'fail',
      exitCode,
      signal,
      error: 'the test run printed no summary: what it covered is unknown',
    };
  }
  return { status: 'pass', exitCode, signal, ...counted };
}

/**
 * What the whole run covered, for the report: the tests every counting step ran and skipped, and whether the photo
 * corpus was there. `corpus` is `present`, `partial` (some of its files are missing), `absent`, or `not-run` when the
 * corpus gate did not get its turn; null for a profile without that gate. Null for a profile that counts nothing.
 */
export function summarizeCoverage(results) {
  const counted = results.filter(({ tests }) => tests);
  const corpusStep = results.find(({ id }) => id === 'v2-corpus');
  if (counted.length === 0 && !corpusStep) return null;
  const total = (key) =>
    counted.length === 0 ? null : counted.reduce((sum, { tests }) => sum + tests[key], 0);
  const corpus = corpusStep?.coverage ?? {};
  return {
    testsRun: total('run'),
    testsPassed: total('passed'),
    testsFailed: total('failed'),
    testsSkipped: total('skipped'),
    // Null for a profile without the corpus gate: it has no photos to check.
    corpus: corpusStep ? (corpus.corpus ?? (corpusStep.selfSkipped ? 'absent' : 'not-run')) : null,
    corpusImages: corpus.images ?? null,
    corpusImagesMissing: corpus.missing ?? null,
    criterion3: corpus.criterion3 ?? null,
    workerPath: corpus.workerPath ?? null,
  };
}

/** One line per fact, for the end of the run: a reader of the console learns what a reader of the report does. */
export function coverageLines(coverage) {
  if (!coverage) return [];
  const tests =
    coverage.testsRun === null
      ? 'Coverage: the test step did not report: how many tests ran is unknown.'
      : `Coverage: ${coverage.testsRun} tests run, ${coverage.testsSkipped} skipped by the test runner.`;
  const corpus = {
    present: `Coverage: photo corpus present, ${coverage.corpusImages} images: ${coverage.criterion3?.pass} meet criterion 3, ${coverage.criterion3?.fail} fail.`,
    partial: `Coverage: photo corpus PARTIAL, ${coverage.corpusImagesMissing} files missing: criterion 3 covers the others only.`,
    absent:
      'Coverage: photo corpus ABSENT: criterion 3 and the worker path on photos were NOT checked (INFINITE_VIEWER_V2_CORPUS).',
    'not-run': 'Coverage: the corpus gate did not run: criterion 3 on photos was NOT checked.',
  }[coverage.corpus];
  return corpus ? [tests, corpus] : [tests];
}

export function v2Steps(platform, benchmarkEnvironment) {
  const steps = [
    pythonStep('v2-gates-selftest', 'v2 gate scripts self-test', ['scripts/test-v2-gates.py']),
    cargoStep('v2-rust-format', 'v2 Rust formatting', ['fmt', ...v2Packages, '--', '--check']),
    cargoStep('v2-clippy', 'v2 Clippy', [
      'clippy',
      '--locked',
      ...v2Packages,
      '--all-targets',
      '--all-features',
      '--',
      '-D',
      'warnings',
    ]),
    cargoStep(
      'v2-nextest',
      'v2 Nextest (headless GPUI tests and AX snapshot)',
      [
        'nextest',
        'run',
        '--locked',
        ...v2Packages,
        '--all-features',
        '--profile',
        'ci',
        '--show-progress',
        'none',
        '--status-level',
        'fail',
        '--final-status-level',
        'fail',
        '--color',
        'never',
      ],
      { testSummary: 'nextest' },
    ),
    pythonStep(
      'v2-corpus',
      'v2 decoding on the photo corpus (criterion 3 and the worker path)',
      ['scripts/v2-gates.py', 'corpus'],
      {
        // The gate exits with this code when the corpus is not on the machine: skipped, never passed.
        selfSkip: {
          exitCode: CORPUS_SKIPPED_EXIT_CODE,
          reason: 'the photo corpus is absent: INFINITE_VIEWER_V2_CORPUS does not name its folder',
        },
        cleanPaths: [corpusCoveragePath(platform)],
        coverageReport: corpusCoveragePath(platform),
      },
    ),
  ];
  // The app runs on the three desktop OSes; the NSAccessibility snapshot exists on macOS only.
  if (!['darwin', 'linux', 'win32'].includes(platform)) return steps;
  const accessibilitySnapshot =
    platform === 'darwin'
      ? [
          pythonStep(
            'v2-ax-snapshot',
            'v2 NSAccessibility snapshot',
            ['scripts/v2-gates.py', 'ax-snapshot'],
            {
              dependsOn: ['v2-build-autotest'],
            },
          ),
          pythonStep(
            'v2-ax-focus',
            'v2 keyboard focus as VoiceOver sees it',
            ['scripts/v2-gates.py', 'ax-focus'],
            {
              dependsOn: ['v2-build-autotest'],
            },
          ),
        ]
      : [];
  // Lot A4: the same scenario with an image on the layer, and the camera's presents. macOS only for now: the
  // decode worker's shared memory is POSIX only, and the order is « macOS first ».
  const imageAutotest =
    platform === 'darwin'
      ? [
          pythonStep(
            'v2-autotest-image',
            'v2 viewport layer autotest with an image and the camera',
            ['scripts/v2-gates.py', 'autotest-image'],
            {
              dependsOn: ['v2-build-autotest'],
            },
          ),
        ]
      : [];
  return [
    ...steps,
    // The decode worker is built beside the app: the image run opens a file through it.
    cargoStep('v2-build-autotest', 'v2 release build with the autotest probes', [
      'build',
      '--locked',
      '--release',
      '-p',
      'infinite-viewer-gpui',
      '-p',
      'infinite-viewer-decode-worker',
      '--features',
      'infinite-viewer-gpui/autotest',
    ]),
    pythonStep('v2-autotest', 'v2 viewport layer autotest', ['scripts/v2-gates.py', 'autotest'], {
      dependsOn: ['v2-build-autotest'],
    }),
    ...imageAutotest,
    ...accessibilitySnapshot,
    cargoStep('v2-build-release', 'v2 product build (thin LTO)', [
      'build',
      '--locked',
      '--profile',
      V2_PRODUCT_PROFILE,
      '-p',
      'infinite-viewer-gpui',
      '-p',
      'infinite-viewer-decode-worker',
    ]),
    pythonStep('v2-measure', 'v2 startup, memory and size benchmark', ['scripts/v2-gates.py', 'measure'], {
      dependsOn: ['v2-build-release'],
      env: { ...benchmarkEnvironment, INFINITE_VIEWER_V2_PROFILE: V2_PRODUCT_PROFILE },
    }),
  ];
}

const dependencyAuditToolStep = Object.freeze(
  npmStep('audit-tools', 'Required dependency audit tools', 'quality:tools', {
    args: ['run', 'quality:tools', '--', '--strict-audits'],
  }),
);

export function nativeBinaryPath(platform) {
  if (!nativePlatforms.has(platform)) {
    throw new Error(`Native E2E is supported on macOS, Linux and Windows, not ${platform}.`);
  }
  return platform === 'win32' ? 'target/debug/infinite-viewer.exe' : 'target/debug/infinite-viewer';
}

export function sourceEvidenceEligible(gitSha, gitDirty) {
  return gitSha !== 'unknown' && !gitDirty;
}

function nativeSteps(platform, { withWindowsDisplayMove = false } = {}) {
  const binaryPath = nativeBinaryPath(platform);
  const steps = [
    npmStep('native-e2e-build', 'Build test-only native desktop binary', 'build:e2e:desktop', {
      cleanPaths: [binaryPath],
      env: { VITE_INFINITE_VIEWER_E2E: '1' },
    }),
  ];
  if (withWindowsDisplayMove) {
    steps.push(
      npmStep('windows-display-move', 'Windows physical display migration proof', 'test:e2e:display-move', {
        dependsOn: ['native-e2e-build'],
        env: { INFINITE_VIEWER_E2E_BINARY: binaryPath },
        requiredPath: binaryPath,
      }),
    );
  }
  steps.push(
    npmStep('native-e2e', 'Native embedded WebDriver E2E', 'test:e2e:desktop', {
      dependsOn: ['native-e2e-build'],
      env: { INFINITE_VIEWER_E2E_BINARY: binaryPath },
      requiredPath: binaryPath,
    }),
    npmStep('native-sanitize', 'Sanitize native E2E evidence', 'sanitize:artifacts', always),
    npmStep('native-artifact-safety', 'Native E2E artifact safety', 'validate:artifact-safety', always),
  );
  return steps;
}

function windowsSmbStep(root) {
  return cargoStep(
    'windows-named-smb-rename',
    'Windows named SMB rename proof',
    [
      'test',
      '--locked',
      '-p',
      'infinite-viewer-rename-fs',
      'tests::native_windows_named_smb_share_is_staged_and_published',
      '--',
      '--ignored',
      '--exact',
      '--nocapture',
    ],
    { env: { INFINITE_VIEWER_SMB_TEST_ROOT: root } },
  );
}

function windowsScanLivenessStep() {
  return cargoStep('windows-scan-liveness', 'Windows scan heartbeat liveness proof', [
    'test',
    '--locked',
    '-p',
    'infinite-viewer-desktop',
    '--lib',
    'scan_heartbeat_',
    '--',
    '--nocapture',
  ]);
}

function catalogContentionStep() {
  return cargoStep('catalog-multiprocess-open', 'Catalogue multi-process open proof', [
    'test',
    '--locked',
    '-p',
    'infinite-viewer-catalog-store',
    '--features',
    'open-contention-fixture',
    '--test',
    'multiprocess_open',
    '--',
    '--nocapture',
  ]);
}

function windowsBlockedScanStep() {
  return cargoStep('windows-blocked-scan-takeover', 'Windows blocked scan takeover proof', [
    'test',
    '--locked',
    '-p',
    'infinite-viewer-desktop',
    '--lib',
    'library_commands::scan_state_tests::blocked_ntfs_open_abandon_ack_is_bounded_and_allows_takeover',
    '--',
    '--exact',
    '--nocapture',
  ]);
}

function renameHardKillStep() {
  return cargoStep('rename-hard-kill-recovery', 'Rename hard-kill recovery proof', [
    'test',
    '--locked',
    '-p',
    'infinite-viewer-rename-runtime',
    '--features',
    'hard-kill-fixture',
    '--test',
    'hard_kill',
    '--',
    '--nocapture',
  ]);
}

function windowsRenameChaosSteps() {
  return [
    cargoStep('rename-chaos-1k', 'Rename 1,000-file cycle proof', [
      'test',
      '--locked',
      '-p',
      'infinite-viewer-rename-runtime',
      'tests::thousand_file_cycle_preserves_every_byte_and_catalogue_identity',
      '--',
      '--exact',
      '--nocapture',
    ]),
    cargoStep('rename-third-party-conflicts', 'Rename third-party conflict proof', [
      'test',
      '--locked',
      '-p',
      'infinite-viewer-rename-runtime',
      'third_party',
      '--',
      '--nocapture',
    ]),
    cargoStep('windows-rename-storage-faults', 'Windows rename storage fault proof', [
      'test',
      '--locked',
      '-p',
      'infinite-viewer-rename-runtime',
      'tests::windows_storage_and_permission_faults_resume_without_loss',
      '--',
      '--exact',
      '--nocapture',
    ]),
  ];
}

export function createLocalGatePlan({
  profile = 'fast',
  platform = hostPlatform(),
  architecture = arch(),
  benchmarkMachine,
  withDependencyAudits = false,
  withWindowsSmb = false,
  withWindowsScanLiveness = false,
  withCatalogContention = false,
  withWindowsBlockedScan = false,
  withWindowsDisplayMove = false,
  withRenameHardKill = false,
  withWindowsRenameChaos = false,
  windowsSmbRoot = process.env.INFINITE_VIEWER_SMB_TEST_ROOT,
} = {}) {
  if (!LOCAL_GATE_PROFILES.includes(profile)) {
    throw new Error(
      `Unknown local gate profile ${JSON.stringify(profile)}. Expected ${LOCAL_GATE_PROFILES.join(', ')}.`,
    );
  }

  const machine = validateMachineIdentity(
    benchmarkMachine ??
      process.env.INFINITE_VIEWER_BENCH_MACHINE ??
      process.env.ATLAS_BENCH_MACHINE ??
      localMachineIdentity(platform, architecture),
  );
  const benchmarkEnvironment = { INFINITE_VIEWER_BENCH_MACHINE: machine };
  if (withWindowsSmb && platform !== 'win32') {
    throw new Error('--with-windows-smb is supported only on Windows.');
  }
  if (withWindowsSmb && profile !== 'native' && profile !== 'full') {
    throw new Error('--with-windows-smb requires the native or full profile.');
  }
  if (withWindowsSmb && !windowsSmbRoot) {
    throw new Error('--with-windows-smb requires INFINITE_VIEWER_SMB_TEST_ROOT.');
  }
  if (withWindowsScanLiveness && platform !== 'win32') {
    throw new Error('--with-windows-scan-liveness is supported only on Windows.');
  }
  if (withWindowsScanLiveness && profile !== 'native' && profile !== 'full') {
    throw new Error('--with-windows-scan-liveness requires the native or full profile.');
  }
  if (withCatalogContention && profile !== 'native' && profile !== 'full') {
    throw new Error('--with-catalog-contention requires the native or full profile.');
  }
  if (withWindowsBlockedScan && platform !== 'win32') {
    throw new Error('--with-windows-blocked-scan is supported only on Windows.');
  }
  if (withWindowsBlockedScan && profile !== 'native' && profile !== 'full') {
    throw new Error('--with-windows-blocked-scan requires the native or full profile.');
  }
  if (withWindowsDisplayMove && platform !== 'win32') {
    throw new Error('--with-windows-display-move is supported only on Windows.');
  }
  if (withWindowsDisplayMove && profile !== 'native' && profile !== 'full') {
    throw new Error('--with-windows-display-move requires the native or full profile.');
  }
  if (withRenameHardKill && profile !== 'native' && profile !== 'full') {
    throw new Error('--with-rename-hard-kill requires the native or full profile.');
  }
  if (withWindowsRenameChaos && platform !== 'win32') {
    throw new Error('--with-windows-rename-chaos is supported only on Windows.');
  }
  if (withWindowsRenameChaos && profile !== 'native' && profile !== 'full') {
    throw new Error('--with-windows-rename-chaos requires the native or full profile.');
  }
  const steps = [];
  if (profile === 'fast' || profile === 'quality' || profile === 'full') steps.push(...fastSteps);
  if (profile === 'quality' || profile === 'full') steps.push(...qualitySteps);
  if (withWindowsSmb) steps.push(windowsSmbStep(windowsSmbRoot));
  if (withWindowsScanLiveness) steps.push(windowsScanLivenessStep());
  if (withCatalogContention) steps.push(catalogContentionStep());
  if (withWindowsBlockedScan) steps.push(windowsBlockedScanStep());
  if (withRenameHardKill) steps.push(renameHardKillStep());
  if (withWindowsRenameChaos) steps.push(...windowsRenameChaosSteps());
  if (profile === 'native' || profile === 'full') {
    steps.push(...nativeSteps(platform, { withWindowsDisplayMove }));
  }
  if (profile === 'performance' || profile === 'full') {
    steps.push(...performanceSteps.map((step) => ({ ...step, env: benchmarkEnvironment })));
  }
  if (profile === 'full') {
    steps.push(...soakSteps.map((step) => ({ ...step, env: benchmarkEnvironment })));
  }
  if (profile === 'v2') steps.push(...v2Steps(platform, benchmarkEnvironment));
  if (withDependencyAudits) steps.push(dependencyAuditToolStep, ...dependencyAuditSteps);

  const ids = new Set();
  for (const step of steps) {
    if (ids.has(step.id)) throw new Error(`Duplicate local gate step id: ${step.id}`);
    for (const dependency of step.dependsOn ?? []) {
      if (!ids.has(dependency)) {
        throw new Error(`${step.id} depends on missing or later step ${dependency}.`);
      }
    }
    ids.add(step.id);
  }

  return {
    schemaVersion: 1,
    profile,
    platform,
    architecture,
    machine,
    withDependencyAudits,
    withWindowsSmb,
    withWindowsScanLiveness,
    withCatalogContention,
    withWindowsBlockedScan,
    withWindowsDisplayMove,
    withRenameHardKill,
    withWindowsRenameChaos,
    externalNetworkPolicy: withDependencyAudits ? 'explicit-audits-only' : 'offline',
    steps,
  };
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  if (options.help) {
    printHelp();
    return;
  }

  const plan = createLocalGatePlan({
    profile: options.profile,
    withDependencyAudits: options.withDependencyAudits,
    withWindowsSmb: options.withWindowsSmb,
    withWindowsScanLiveness: options.withWindowsScanLiveness,
    withCatalogContention: options.withCatalogContention,
    withWindowsBlockedScan: options.withWindowsBlockedScan,
    withWindowsDisplayMove: options.withWindowsDisplayMove,
    withRenameHardKill: options.withRenameHardKill,
    withWindowsRenameChaos: options.withWindowsRenameChaos,
  });
  printPlan(plan);
  if (options.planOnly) return;

  const startedAt = new Date().toISOString();
  const gitSha = localGitValue(['rev-parse', 'HEAD']) || 'unknown';
  const gitDirty = Boolean(localGitValue(['status', '--porcelain=v1', '--untracked-files=normal']));
  const evidenceEligible = sourceEvidenceEligible(gitSha, gitDirty);
  if (!evidenceEligible) {
    console.warn(
      'This run can diagnose the working tree, but it is not milestone evidence until it is repeated from a clean commit.',
    );
  }
  if (plan.steps.some(({ requiresPython }) => requiresPython)) {
    // Checked once, before any gate, so a wrong interpreter costs one readable line.
    const pythonCheck = checkPythonEnvironment(resolvePythonExecutable({ workspaceRoot }));
    if (!pythonCheck.ok) {
      console.error(pythonCheck.message);
      process.exitCode = 1;
      return;
    }
  }
  const results = [];
  let gateFailed = false;

  for (const [index, step] of plan.steps.entries()) {
    const unmetDependency = (step.dependsOn ?? []).find(
      (dependency) => results.find(({ id }) => id === dependency)?.status !== 'pass',
    );
    if (unmetDependency) {
      results.push({
        id: step.id,
        label: step.label,
        status: 'skip',
        reason: `required step ${unmetDependency} did not pass`,
        durationMs: 0,
        externalNetwork: step.externalNetwork,
      });
      continue;
    }
    if (!summaryProducerWasAttempted(step, results)) {
      results.push({
        id: step.id,
        label: step.label,
        status: 'skip',
        reason: `producer ${step.summarizes.producerId} did not run`,
        durationMs: 0,
        externalNetwork: step.externalNetwork,
      });
      continue;
    }
    if (gateFailed && !options.keepGoing && !step.alwaysAfterFailure) {
      results.push({
        id: step.id,
        label: step.label,
        status: 'skip',
        reason: 'a previous gate failed',
        durationMs: 0,
        externalNetwork: step.externalNetwork,
      });
      continue;
    }

    const networkMarker = step.externalNetwork ? ' NETWORK' : '';
    console.log(`\n[${index + 1}/${plan.steps.length}]${networkMarker} ${step.label}`);
    // Local gates are intentionally serialized: several commands share target and artifact directories.
    // oxlint-disable-next-line eslint/no-await-in-loop
    const result = await runStep(step, plan, gitSha);
    if (step.coverageReport) {
      // oxlint-disable-next-line eslint/no-await-in-loop
      const coverage = await readCoverageReport(step.coverageReport);
      if (coverage) result.coverage = coverage;
    }
    results.push(result);
    console.log(`${result.status.toUpperCase()} ${step.label} (${formatDuration(result.durationMs)})`);
    if (result.status === 'skip') console.log(`  skipped: ${result.reason}`);
    if (result.status === 'fail') gateFailed = true;
  }

  const failures = results.filter(({ status }) => status === 'fail');
  const coverage = summarizeCoverage(results);
  const report = {
    schemaVersion: 1,
    profile: plan.profile,
    startedAt,
    completedAt: new Date().toISOString(),
    gitSha,
    gitDirty,
    evidenceEligible,
    platform: plan.platform,
    architecture: plan.architecture,
    machine: plan.machine,
    externalNetworkPolicy: plan.externalNetworkPolicy,
    withDependencyAudits: plan.withDependencyAudits,
    withWindowsSmb: plan.withWindowsSmb,
    withWindowsScanLiveness: plan.withWindowsScanLiveness,
    withCatalogContention: plan.withCatalogContention,
    withWindowsBlockedScan: plan.withWindowsBlockedScan,
    withWindowsDisplayMove: plan.withWindowsDisplayMove,
    withRenameHardKill: plan.withRenameHardKill,
    withWindowsRenameChaos: plan.withWindowsRenameChaos,
    keepGoing: options.keepGoing,
    passed: failures.length === 0,
    summary: {
      pass: results.filter(({ status }) => status === 'pass').length,
      fail: failures.length,
      skip: results.filter(({ status }) => status === 'skip').length,
    },
    ...(coverage ? { coverage } : {}),
    steps: results,
  };
  const reportPath = resolve(`artifacts/validation/local-gates-${plan.profile}.json`);
  await mkdir(resolve('artifacts/validation'), { recursive: true });
  await writeFile(reportPath, `${JSON.stringify(report, null, 2)}\n`);
  console.log('');
  for (const line of coverageLines(coverage)) console.log(line);
  console.log(`Local evidence: ${reportPath}`);
  if (!report.passed) process.exitCode = 1;
}

export function summaryProducerWasAttempted(step, results) {
  if (!step.summarizes) return true;
  const producer = results.find(({ id }) => id === step.summarizes.producerId);
  return Boolean(producer && producer.status !== 'skip');
}

/**
 * Runs one step. `echo` is where a counted step's output is shown as it comes: the console, or nowhere in the
 * tests of this function.
 */
export async function runStep(step, plan, gitSha, echo = { stdout: process.stdout, stderr: process.stderr }) {
  const started = performance.now();
  try {
    await clearStepOutputs(step);
    const evidence = await inspectStepEvidence(step, gitSha);
    if (evidence.status !== 'ok') {
      return {
        id: step.id,
        label: step.label,
        status: 'fail',
        exitCode: null,
        signal: null,
        durationMs: performance.now() - started,
        externalNetwork: step.externalNetwork,
        error: evidence.error,
      };
    }
  } catch (error) {
    return {
      id: step.id,
      label: step.label,
      status: 'fail',
      exitCode: null,
      signal: null,
      durationMs: performance.now() - started,
      externalNetwork: step.externalNetwork,
      error: sanitize(error instanceof Error ? (error.stack ?? error.message) : String(error)),
    };
  }
  if (step.requiredPath && !existsSync(resolve(step.requiredPath))) {
    return {
      id: step.id,
      label: step.label,
      status: 'fail',
      exitCode: null,
      signal: null,
      durationMs: performance.now() - started,
      externalNetwork: step.externalNetwork,
      error: `Required native binary is missing: ${step.requiredPath}`,
    };
  }

  const environment = localGateEnvironment(plan, step);
  return new Promise((resolveResult) => {
    const command = step.command === 'python' ? environment.INFINITE_VIEWER_PYTHON : step.command;
    // A step whose output says what it covered is piped through: shown as it comes, and its end kept.
    const counted = Boolean(step.testSummary);
    const child = spawn(command, step.args, {
      cwd: workspaceRoot,
      env: environment,
      shell: process.platform === 'win32',
      stdio: counted ? ['inherit', 'pipe', 'pipe'] : 'inherit',
    });
    let outputEnd = '';
    if (counted) {
      for (const [stream, sink] of [
        [child.stdout, echo.stdout],
        [child.stderr, echo.stderr],
      ]) {
        stream.on('data', (chunk) => {
          sink?.write(chunk);
          outputEnd = (outputEnd + chunk.toString('utf8')).slice(-OUTPUT_END_CHARACTERS);
        });
      }
    }
    let settled = false;
    const settle = (result) => {
      if (settled) return;
      settled = true;
      resolveResult({
        id: step.id,
        label: step.label,
        durationMs: performance.now() - started,
        externalNetwork: step.externalNetwork,
        ...result,
      });
    };
    child.once('error', (error) => {
      settle({
        status: 'fail',
        exitCode: null,
        signal: null,
        error: sanitize(error.stack ?? error.message),
      });
    });
    // `close` comes after the pipes are drained; without pipes, `exit` is the end.
    child.once(counted ? 'close' : 'exit', (code, signal) => {
      settle(stepOutcome(step, code, signal, outputEnd));
    });
  });
}

/** The end of a counted step's output that is kept: the summary is its last lines. */
const OUTPUT_END_CHARACTERS = 16_384;

/** What a step's own report says of its coverage, or null when the step wrote none. Only counts are kept. */
export async function readCoverageReport(path, root = workspaceRoot) {
  let report;
  try {
    report = JSON.parse(await readFile(workspacePath(root, path), 'utf8'));
  } catch {
    return null;
  }
  const { corpus, images, missing, criterion3, workerPath } = report;
  return { corpus, images, missing, criterion3, workerPath };
}

export async function clearStepOutputs(step, root = workspaceRoot) {
  for (const path of step.cleanPaths ?? []) {
    // Local gates are serialized, so deleting each explicit output before its producer is deterministic.
    // oxlint-disable-next-line eslint/no-await-in-loop
    await rm(workspacePath(root, path), { force: true, recursive: false });
  }
}

export async function inspectStepEvidence(step, expectedGitSha, root = workspaceRoot) {
  if (!step.summarizes) return { status: 'ok' };
  const evidencePath = workspacePath(root, step.summarizes.path);
  let report;
  try {
    report = JSON.parse(await readFile(evidencePath, 'utf8'));
  } catch (error) {
    return {
      status: 'invalid',
      error: `Required fresh evidence is unavailable: ${step.summarizes.path} (${error instanceof Error ? error.message : String(error)})`,
    };
  }
  if (report.gitSha !== expectedGitSha) {
    return {
      status: 'invalid',
      error: `Evidence SHA mismatch for ${step.summarizes.path}: expected ${expectedGitSha}, received ${String(report.gitSha ?? 'missing')}`,
    };
  }
  return { status: 'ok' };
}

function workspacePath(root, path) {
  const absoluteRoot = resolve(root);
  const absolutePath = resolve(absoluteRoot, path);
  const relativePath = relative(absoluteRoot, absolutePath);
  if (
    relativePath === '' ||
    isAbsolute(relativePath) ||
    relativePath.startsWith(`..${process.platform === 'win32' ? '\\' : '/'}`) ||
    relativePath === '..'
  ) {
    throw new Error(`Local gate output must stay inside the workspace: ${path}`);
  }
  return absolutePath;
}

export function localGateEnvironment(plan, step, baseEnvironment = process.env) {
  const environment = {
    ...baseEnvironment,
    CI: 'true',
    CARGO_NET_OFFLINE: step.externalNetwork ? 'false' : 'true',
    CARGO_TERM_COLOR: 'always',
    RUST_BACKTRACE: '1',
    npm_config_audit: step.externalNetwork ? 'true' : 'false',
    npm_config_fund: 'false',
    npm_config_offline: step.externalNetwork ? 'false' : 'true',
    npm_config_update_notifier: 'false',
    NO_UPDATE_NOTIFIER: '1',
    INFINITE_VIEWER_BENCH_MACHINE: plan.machine,
    INFINITE_VIEWER_PYTHON: localPythonExecutable(baseEnvironment),
    ...step.env,
  };
  delete environment.GITHUB_STEP_SUMMARY;
  delete environment.GITHUB_OUTPUT;
  delete environment.GITHUB_ENV;
  for (const key of Object.keys(environment)) {
    if (key.startsWith('GITHUB_') || key.startsWith('GH_')) delete environment[key];
  }
  return environment;
}

function parseArguments(arguments_) {
  const options = {
    profile: 'fast',
    withDependencyAudits: false,
    withWindowsSmb: false,
    withWindowsScanLiveness: false,
    withCatalogContention: false,
    withWindowsBlockedScan: false,
    withWindowsDisplayMove: false,
    withRenameHardKill: false,
    withWindowsRenameChaos: false,
    keepGoing: false,
    planOnly: false,
    help: false,
  };
  for (let index = 0; index < arguments_.length; index += 1) {
    const argument = arguments_[index];
    if (argument === '--profile') {
      options.profile = arguments_[index + 1];
      index += 1;
    } else if (argument.startsWith('--profile=')) {
      options.profile = argument.slice('--profile='.length);
    } else if (argument === '--with-dependency-audits') {
      options.withDependencyAudits = true;
    } else if (argument === '--with-windows-smb') {
      options.withWindowsSmb = true;
    } else if (argument === '--with-windows-scan-liveness') {
      options.withWindowsScanLiveness = true;
    } else if (argument === '--with-catalog-contention') {
      options.withCatalogContention = true;
    } else if (argument === '--with-windows-blocked-scan') {
      options.withWindowsBlockedScan = true;
    } else if (argument === '--with-windows-display-move') {
      options.withWindowsDisplayMove = true;
    } else if (argument === '--with-rename-hard-kill') {
      options.withRenameHardKill = true;
    } else if (argument === '--with-windows-rename-chaos') {
      options.withWindowsRenameChaos = true;
    } else if (argument === '--keep-going') {
      options.keepGoing = true;
    } else if (argument === '--plan') {
      options.planOnly = true;
    } else if (argument === '--help' || argument === '-h') {
      options.help = true;
    } else {
      throw new Error(`Unknown argument: ${argument}`);
    }
  }
  if (!options.profile) throw new Error('--profile requires a value');
  return options;
}

function printPlan(plan) {
  console.log(
    `Infinite Viewer local gates: ${plan.profile} · ${plan.platform}/${plan.architecture} · ${plan.externalNetworkPolicy}`,
  );
  for (const [index, step] of plan.steps.entries()) {
    const networkMarker = step.externalNetwork ? ' [external network: dependency audit]' : '';
    console.log(`${String(index + 1).padStart(2, ' ')}. ${step.label}${networkMarker}`);
  }
}

function printHelp() {
  console.log(`Usage: npm run verify:local -- --profile <profile> [options]

Profiles: ${LOCAL_GATE_PROFILES.join(', ')}
  full runs every deterministic gate and the soak offline; dependency audits remain opt-in.
  v2 checks the GPUI preview and opens the app for a few minutes (unlocked session, idle machine).
     Set INFINITE_VIEWER_V2_CORPUS to the photo corpus: without it the report says the photos were not checked.

Options:
  --plan                       Print the resolved local plan without executing it
  --keep-going                 Continue independent gates after a failure
  --with-dependency-audits     Explicitly allow external network for dependency audits
  --with-windows-smb           Run the named SMB proof using INFINITE_VIEWER_SMB_TEST_ROOT
  --with-windows-scan-liveness Run the scan heartbeat lease/cancel/BUSY proof on Windows
  --with-catalog-contention     Run the four-process catalogue open/migration proof
  --with-windows-blocked-scan   Run the NTFS oplock abandonment/takeover proof
  --with-windows-display-move   Move the native window across two physical Windows displays
  --with-rename-hard-kill       Run Forward/Undo hard-kill recovery after native syscalls
  --with-windows-rename-chaos   Run the Windows 1k/third-party/storage-fault rename proofs
  --help                       Show this help

Without --with-dependency-audits, npm and Cargo are forced offline. No profile uploads artifacts.`);
}

function localGitValue(args) {
  const result = spawnSync('git', args, {
    cwd: workspaceRoot,
    encoding: 'utf8',
    shell: process.platform === 'win32',
  });
  return result.status === 0 ? result.stdout.trim() : '';
}

function sanitize(value) {
  return value.replaceAll(workspaceRoot, '<workspace>').replaceAll(homedir(), '<home>');
}

function formatDuration(durationMs) {
  return durationMs >= 1_000 ? `${(durationMs / 1_000).toFixed(1)} s` : `${durationMs.toFixed(0)} ms`;
}

function localMachineIdentity(platform, architecture) {
  const cpuModel = cpus()[0]?.model ?? 'unknown-cpu';
  const memoryGiB = Math.max(1, Math.round(totalmem() / 1024 ** 3));
  return ['local', platform, release(), architecture, cpuModel, `${memoryGiB}gb`]
    .map((part) => slug(String(part)))
    .filter(Boolean)
    .join('-')
    .slice(0, 120)
    .replaceAll(/-$/gu, '');
}

function slug(value) {
  return value
    .toLowerCase()
    .replaceAll(/[^a-z0-9]+/gu, '-')
    .replaceAll(/^-|-$/gu, '')
    .slice(0, 80);
}

function validateMachineIdentity(value) {
  if (!/^[a-z0-9][a-z0-9._-]{2,119}$/iu.test(value)) {
    throw new Error(
      'INFINITE_VIEWER_BENCH_MACHINE must be a 3-120 character non-personal alias using letters, digits, dots, underscores or hyphens.',
    );
  }
  const normalized = slug(value);
  const personalIdentifiers = [homedir().split(/[\\/]/u).at(-1), hostname()]
    .map((identifier) => slug(identifier ?? ''))
    .filter((identifier) => identifier.length >= 3);
  if (personalIdentifiers.some((identifier) => normalized.includes(identifier))) {
    throw new Error('INFINITE_VIEWER_BENCH_MACHINE must not contain the current user name or hostname.');
  }
  return value;
}

function localPythonExecutable(environment) {
  return resolvePythonExecutable({ environment, workspaceRoot }).executable;
}

const invokedPath = process.argv[1] ? resolve(process.argv[1]) : '';
if (invokedPath === fileURLToPath(import.meta.url)) await main();
