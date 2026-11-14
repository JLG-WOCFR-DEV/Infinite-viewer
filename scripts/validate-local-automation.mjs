import { existsSync } from 'node:fs';
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

import {
  CORPUS_SKIPPED_EXIT_CODE,
  LOCAL_GATE_PROFILES,
  clearStepOutputs,
  corpusCoveragePath,
  coverageLines,
  createLocalGatePlan,
  inspectStepEvidence,
  localGateEnvironment,
  nativeBinaryPath,
  parseCargoTestSummary,
  parseNextestSummary,
  readCoverageReport,
  runStep,
  sourceEvidenceEligible,
  stepOutcome,
  summarizeCoverage,
  summaryProducerWasAttempted,
} from './run-local-gates.mjs';

assert(
  JSON.stringify(LOCAL_GATE_PROFILES) ===
    JSON.stringify(['fast', 'quality', 'native', 'performance', 'full', 'v2']),
  'local gate profiles changed unexpectedly',
);

const packageJson = JSON.parse(await readFile('package.json', 'utf8'));
assert(
  packageJson.scripts['cargo:machete'] === 'node scripts/cargo-machete.mjs',
  'the public dependency gate must reject incomplete machete analysis',
);
assert(
  packageJson.scripts['verify:local'] === 'node scripts/run-local-gates.mjs',
  'verify:local must remain the public local gate entry point',
);
assert(
  !packageJson.scripts['validate:ci-workflows'],
  'the local contract must not validate deleted workflows',
);
assert(
  packageJson.scripts['quality:full'] === 'npm run verify:local -- --profile full',
  'quality:full must expose complete local parity',
);
assert(
  packageJson.scripts['quality:local'] === 'npm run verify:local -- --profile quality',
  'quality:local must expose the regular local quality gate',
);
assert(
  packageJson.scripts['quality:ci'] === 'npm run quality:local',
  'quality:ci compatibility alias changed',
);

const workflowEntries = existsSync('.github/workflows') ? await readdir('.github/workflows') : [];
assert(workflowEntries.length === 0, '.github/workflows must remain absent or empty');
assert(!existsSync('.github/dependabot.yml'), '.github/dependabot.yml must remain absent');

for (const platform of ['darwin', 'linux', 'win32']) {
  for (const profile of LOCAL_GATE_PROFILES) {
    const plan = createLocalGatePlan({
      profile,
      platform,
      architecture: 'test-arch',
      benchmarkMachine: `local-${platform}-test-machine`,
    });
    assert(plan.steps.length > 0, `${profile} must contain local gates on ${platform}`);
    assert(
      plan.steps.every(({ externalNetwork }) => !externalNetwork),
      `${profile} must be offline unless dependency audits are explicit`,
    );
    assertNoRemoteAutomation(plan);
  }

  const nativePlan = createLocalGatePlan({
    profile: 'native',
    platform,
    architecture: 'test-arch',
    benchmarkMachine: `local-${platform}-test-machine`,
  });
  for (const profile of ['quality', 'full']) {
    const plan = createLocalGatePlan({ profile, platform });
    const machete = plan.steps.find(({ id }) => id === 'cargo-machete');
    assert(
      machete?.command === 'node' && machete.args.join(' ') === 'scripts/cargo-machete.mjs',
      `${profile} must reject incomplete machete analysis on ${platform}`,
    );
    const boundary = plan.steps.find(({ id }) => id === 'production-frontend-boundary');
    assert(
      boundary?.command === 'npm' && boundary.args.join(' ') === 'run validate:production-frontend',
      `${profile} must check generated production and E2E frontend bundles on ${platform}`,
    );
  }
  const buildIndex = nativePlan.steps.findIndex(({ id }) => id === 'native-e2e-build');
  const e2eIndex = nativePlan.steps.findIndex(({ id }) => id === 'native-e2e');
  assert(buildIndex >= 0 && e2eIndex > buildIndex, `native ${platform} must build before E2E`);
  assert(
    nativePlan.steps[buildIndex].env.VITE_INFINITE_VIEWER_E2E === '1',
    `native ${platform} build must enable the test-only E2E feature`,
  );
  assert(
    nativePlan.steps[buildIndex].cleanPaths?.includes(nativeBinaryPath(platform)),
    `native ${platform} build must remove a stale binary before compiling`,
  );
  assert(
    nativePlan.steps[e2eIndex].env.INFINITE_VIEWER_E2E_BINARY === nativeBinaryPath(platform),
    `native ${platform} E2E must use its OS binary`,
  );
  assert(
    nativePlan.steps[e2eIndex].requiredPath === nativeBinaryPath(platform),
    `native ${platform} E2E must verify its built binary exists`,
  );
  assert(
    nativePlan.steps[e2eIndex].dependsOn?.includes('native-e2e-build'),
    `native ${platform} E2E must not reuse a stale binary after a failed build`,
  );

  const catalogContentionPlan = createLocalGatePlan({
    profile: 'native',
    platform,
    architecture: 'test-arch',
    benchmarkMachine: `local-${platform}-test-machine`,
    withCatalogContention: true,
  });
  const catalogContentionStep = catalogContentionPlan.steps.find(
    ({ id }) => id === 'catalog-multiprocess-open',
  );
  assert(
    catalogContentionPlan.withCatalogContention,
    `catalogue contention evidence flag must be preserved on ${platform}`,
  );
  assert(
    catalogContentionStep?.args.includes('infinite-viewer-catalog-store') &&
      catalogContentionStep.args.includes('open-contention-fixture') &&
      catalogContentionStep.args.includes('multiprocess_open') &&
      catalogContentionStep.args.includes('--nocapture'),
    `catalogue contention gate must run the four-process integration proof on ${platform}`,
  );

  const renameHardKillPlan = createLocalGatePlan({
    profile: 'native',
    platform,
    architecture: 'test-arch',
    benchmarkMachine: `local-${platform}-test-machine`,
    withRenameHardKill: true,
  });
  const renameHardKillStep = renameHardKillPlan.steps.find(({ id }) => id === 'rename-hard-kill-recovery');
  assert(
    renameHardKillPlan.withRenameHardKill,
    `rename hard-kill evidence flag must be preserved on ${platform}`,
  );
  assert(
    renameHardKillStep?.args.includes('infinite-viewer-rename-runtime') &&
      renameHardKillStep.args.includes('hard-kill-fixture') &&
      renameHardKillStep.args.includes('hard_kill') &&
      renameHardKillStep.args.includes('--nocapture'),
    `rename hard-kill gate must run the four Forward/Undo crash fixtures on ${platform}`,
  );

  if (platform === 'win32') {
    const smbRoot = '\\\\server\\named-share\\fixture';
    const smbPlan = createLocalGatePlan({
      profile: 'native',
      platform,
      architecture: 'test-arch',
      benchmarkMachine: 'local-win32-test-machine',
      withWindowsSmb: true,
      windowsSmbRoot: smbRoot,
    });
    const smbStep = smbPlan.steps.find(({ id }) => id === 'windows-named-smb-rename');
    assert(smbPlan.withWindowsSmb, 'Windows SMB evidence flag must be preserved in the plan');
    assert(
      smbStep?.env.INFINITE_VIEWER_SMB_TEST_ROOT === smbRoot,
      'Windows SMB gate must receive the configured UNC root without putting it in command arguments',
    );
    assert(
      smbStep?.args.includes('tests::native_windows_named_smb_share_is_staged_and_published') &&
        smbStep.args.includes('--ignored') &&
        smbStep.args.includes('--exact'),
      'Windows SMB gate must run only the explicit ignored named-share proof',
    );
    assert(
      !smbStep.args.some((argument) => argument.includes('named-share')),
      'Windows SMB root must not be serialized in command arguments',
    );

    const scanLivenessPlan = createLocalGatePlan({
      profile: 'native',
      platform,
      architecture: 'test-arch',
      benchmarkMachine: 'local-win32-test-machine',
      withWindowsScanLiveness: true,
    });
    const scanLivenessStep = scanLivenessPlan.steps.find(({ id }) => id === 'windows-scan-liveness');
    assert(
      scanLivenessPlan.withWindowsScanLiveness,
      'Windows scan liveness evidence flag must be preserved in the plan',
    );
    assert(
      scanLivenessStep?.args.includes('infinite-viewer-desktop') &&
        scanLivenessStep.args.includes('--lib') &&
        scanLivenessStep.args.includes('scan_heartbeat_') &&
        scanLivenessStep.args.includes('--nocapture'),
      'Windows scan liveness gate must run the three heartbeat lease/cancel/BUSY tests',
    );

    const blockedScanPlan = createLocalGatePlan({
      profile: 'native',
      platform,
      architecture: 'test-arch',
      benchmarkMachine: 'local-win32-test-machine',
      withWindowsBlockedScan: true,
    });
    const blockedScanStep = blockedScanPlan.steps.find(({ id }) => id === 'windows-blocked-scan-takeover');
    assert(
      blockedScanPlan.withWindowsBlockedScan,
      'Windows blocked scan evidence flag must be preserved in the plan',
    );
    assert(
      blockedScanStep?.args.includes(
        'library_commands::scan_state_tests::blocked_ntfs_open_abandon_ack_is_bounded_and_allows_takeover',
      ) &&
        blockedScanStep.args.includes('--exact') &&
        blockedScanStep.args.includes('--nocapture'),
      'Windows blocked scan gate must run only the exact NTFS oplock takeover proof',
    );

    const displayMovePlan = createLocalGatePlan({
      profile: 'native',
      platform,
      architecture: 'test-arch',
      benchmarkMachine: 'local-win32-test-machine',
      withWindowsDisplayMove: true,
    });
    const displayMoveStep = displayMovePlan.steps.find(({ id }) => id === 'windows-display-move');
    assert(
      displayMovePlan.withWindowsDisplayMove,
      'Windows physical display evidence flag must be preserved in the plan',
    );
    assert(
      displayMoveStep?.args.includes('test:e2e:display-move') &&
        displayMoveStep.dependsOn?.includes('native-e2e-build') &&
        displayMoveStep.env.INFINITE_VIEWER_E2E_BINARY === 'target/debug/infinite-viewer.exe',
      'Windows physical display gate must reuse the freshly built isolated native E2E binary',
    );

    const renameChaosPlan = createLocalGatePlan({
      profile: 'native',
      platform,
      architecture: 'test-arch',
      benchmarkMachine: 'local-win32-test-machine',
      withWindowsRenameChaos: true,
    });
    const renameChaos1kStep = renameChaosPlan.steps.find(({ id }) => id === 'rename-chaos-1k');
    const renameThirdPartyStep = renameChaosPlan.steps.find(
      ({ id }) => id === 'rename-third-party-conflicts',
    );
    const renameStorageFaultStep = renameChaosPlan.steps.find(
      ({ id }) => id === 'windows-rename-storage-faults',
    );
    assert(
      renameChaosPlan.withWindowsRenameChaos,
      'Windows rename chaos evidence flag must be preserved in the plan',
    );
    assert(
      renameChaos1kStep?.args.includes(
        'tests::thousand_file_cycle_preserves_every_byte_and_catalogue_identity',
      ) && renameChaos1kStep.args.includes('--exact'),
      'Windows rename chaos gate must run the exact 1,000-file cycle proof',
    );
    assert(
      renameThirdPartyStep?.args.includes('third_party') && renameThirdPartyStep.args.includes('--nocapture'),
      'Windows rename chaos gate must run the three third-party conflict proofs',
    );
    assert(
      renameStorageFaultStep?.args.includes(
        'tests::windows_storage_and_permission_faults_resume_without_loss',
      ) && renameStorageFaultStep.args.includes('--exact'),
      'Windows rename chaos gate must run the exact storage and permission fault proof',
    );
  }

  const fullPlan = createLocalGatePlan({
    profile: 'full',
    platform,
    architecture: 'test-arch',
    benchmarkMachine: `local-${platform}-test-machine`,
  });
  for (const requiredStep of [
    'contracts',
    'browser-e2e',
    'native-e2e',
    'benchmark-corpus',
    'soak-core',
    'soak-benchmark',
  ]) {
    assert(
      fullPlan.steps.some(({ id }) => id === requiredStep),
      `full ${platform} plan is missing ${requiredStep}`,
    );
  }

  const auditedPlan = createLocalGatePlan({
    profile: 'full',
    platform,
    architecture: 'test-arch',
    benchmarkMachine: `local-${platform}-test-machine`,
    withDependencyAudits: true,
  });
  const networkSteps = auditedPlan.steps.filter(({ externalNetwork }) => externalNetwork);
  assert(networkSteps.length === 3, 'explicit audited plan must contain the three dependency audits');
  assert(
    networkSteps.every(({ id }) => id.startsWith('audit-')),
    'only dependency audit steps may use the external network',
  );
  assertNoRemoteAutomation(auditedPlan);
}

// Lot C2: the v2 profile and the `cargo v2-*` aliases name the same packages, and the corpus gate and the runner
// agree on the exit code of a skipped gate.
const packagesOf = (args) => args.filter((_, index) => args[index - 1] === '-p');
const cargoConfig = await readFile('.cargo/config.toml', 'utf8');
const aliasPackages = (alias) =>
  packagesOf(cargoConfig.match(new RegExp(`^${alias} = "(.*)"$`, 'm'))?.[1].split(' ') ?? []);
const v2AliasPackages = aliasPackages('v2-test');
assert(v2AliasPackages.length >= 11, 'the cargo v2-test alias must name the v2 packages');
for (const alias of ['v2-check', 'v2-clippy']) {
  assert(
    JSON.stringify(aliasPackages(alias)) === JSON.stringify(v2AliasPackages),
    `the cargo ${alias} alias must name the packages of v2-test`,
  );
}
const corpusGateSkippedCode = Number(
  (await readFile('scripts/v2-gates.py', 'utf8')).match(/^SKIPPED = (\d+)$/m)?.[1],
);
assert(
  corpusGateSkippedCode === CORPUS_SKIPPED_EXIT_CODE,
  'the corpus gate and the gate runner must agree on the exit code of a skipped gate',
);

for (const platform of ['darwin', 'linux', 'win32']) {
  const v2Plan = createLocalGatePlan({
    profile: 'v2',
    platform,
    architecture: 'test-arch',
    benchmarkMachine: `local-${platform}-test-machine`,
  });
  const ids = v2Plan.steps.map(({ id }) => id);
  assert(
    ids.every((id) => id.startsWith('v2-')),
    `the v2 profile must not run V1 gates on ${platform}`,
  );
  for (const id of ['v2-gates-selftest', 'v2-rust-format', 'v2-clippy', 'v2-nextest']) {
    assert(ids.includes(id), `the v2 profile must run ${id} on ${platform}`);
  }
  for (const id of ['v2-build-autotest', 'v2-autotest', 'v2-build-release', 'v2-measure']) {
    assert(ids.includes(id), `the v2 profile must drive the app (${id}) on ${platform}`);
  }
  for (const id of ['v2-ax-snapshot', 'v2-ax-focus']) {
    assert(
      ids.includes(id) === (platform === 'darwin'),
      `${id} runs on macOS only; Narrator and Orca passes stay manual (${platform})`,
    );
  }
  assert(
    ids.includes('v2-autotest-image') === (platform === 'darwin'),
    `the autotest with an image runs on macOS only for now (${platform})`,
  );
  const step = (id) => v2Plan.steps.find((candidate) => candidate.id === id);
  assert(
    platform !== 'darwin' ||
      (step('v2-autotest-image').dependsOn?.includes('v2-build-autotest') &&
        ids.indexOf('v2-autotest-image') > ids.indexOf('v2-autotest')),
    `the autotest with an image must use the autotest build, after the plain autotest (${platform})`,
  );
  assert(
    step('v2-build-autotest').args?.includes('infinite-viewer-decode-worker') &&
      step('v2-build-autotest').args?.includes('infinite-viewer-gpui/autotest'),
    `the autotest build must make the decode worker beside the app, without its fault points (${platform})`,
  );
  assert(
    step('v2-autotest').dependsOn?.includes('v2-build-autotest') &&
      (platform !== 'darwin' ||
        ['v2-ax-snapshot', 'v2-ax-focus'].every((id) => step(id).dependsOn?.includes('v2-build-autotest'))),
    `the autotest and AX snapshot must use the autotest build (${platform})`,
  );
  assert(
    step('v2-measure').dependsOn?.includes('v2-build-release') &&
      ids.indexOf('v2-build-release') > ids.indexOf(platform === 'darwin' ? 'v2-ax-focus' : 'v2-autotest'),
    `the benchmark must measure the product build, made after the autotest runs (${platform})`,
  );
  assert(
    step('v2-measure').env?.INFINITE_VIEWER_BENCH_MACHINE === `local-${platform}-test-machine`,
    `the benchmark must record the non-personal machine alias (${platform})`,
  );
  const productProfile =
    step('v2-build-release').args?.[step('v2-build-release').args.indexOf('--profile') + 1];
  assert(
    productProfile === 'release-v2-thin' &&
      step('v2-measure').env?.INFINITE_VIEWER_V2_PROFILE === productProfile,
    `the benchmark must measure the release-v2-thin product build it just made (${platform})`,
  );
  assert(
    step('v2-build-release').args?.includes('infinite-viewer-decode-worker'),
    `the product build must include the decode worker the benchmark weighs (${platform})`,
  );
  // Lot C2: the profile says what it covered.
  for (const id of ['v2-rust-format', 'v2-clippy', 'v2-nextest']) {
    assert(
      JSON.stringify(packagesOf(step(id).args)) === JSON.stringify(v2AliasPackages),
      `${id} must cover the packages of the cargo v2-test alias, in its order (${platform})`,
    );
  }
  assert(
    step('v2-nextest').testSummary === 'nextest',
    `the test step must report how many tests it ran and skipped (${platform})`,
  );
  const corpus = step('v2-corpus');
  assert(
    corpus && ids.indexOf('v2-corpus') === ids.indexOf('v2-nextest') + 1,
    `the corpus gate runs on every platform, right after the tests (${platform})`,
  );
  assert(
    corpus.selfSkip?.exitCode === corpusGateSkippedCode && corpus.selfSkip.reason.includes('absent'),
    `a run without the corpus must be skipped with the code the gate exits with, and say why (${platform})`,
  );
  assert(
    corpus.coverageReport === corpusCoveragePath(platform) &&
      corpus.cleanPaths?.includes(corpus.coverageReport) &&
      corpus.coverageReport === `artifacts/v2/local-gates/corpus-gate-${platform}.json`,
    `the corpus gate's report must be removed before the gate and read after it (${platform})`,
  );
  assert(
    v2Plan.steps.every(
      ({ id, selfSkip, testSummary }) =>
        (!selfSkip || id === 'v2-corpus') && (!testSummary || id === 'v2-nextest'),
    ),
    `only the corpus gate may skip itself, and only the test step is counted (${platform})`,
  );
}

// Lot C2: what Nextest's summary says, in each shape it takes.
assert(
  JSON.stringify(
    parseNextestSummary(
      '    Starting 70 tests across 9 binaries (1 test skipped)\n     Summary [   3.284s] 70 tests run: 70 passed, 1 skipped\n',
    ),
  ) === JSON.stringify({ run: 70, planned: 70, passed: 70, failed: 0, skipped: 1, flaky: 0 }),
  'a passing Nextest summary must give its counts',
);
assert(
  JSON.stringify(parseNextestSummary('     Summary [   0.5s] 1 test run: 1 passed, 0 skipped')) ===
    JSON.stringify({ run: 1, planned: 1, passed: 1, failed: 0, skipped: 0, flaky: 0 }),
  'a single test is counted',
);
assert(
  JSON.stringify(
    parseNextestSummary(
      '\u001B[1m     Summary\u001B[0m [  12.0s] 65/70 tests run: 60 passed (1 flaky, 2 slow), 4 failed, 1 timed out, 3 skipped',
    ),
  ) === JSON.stringify({ run: 65, planned: 70, passed: 60, failed: 5, skipped: 3, flaky: 1 }),
  'a cancelled, coloured summary with failures, a timeout and a flaky test must give its counts',
);
assert(
  parseNextestSummary(
    '     Summary [ 1s] 3 tests run: 3 passed\n     Summary [ 2s] 9 tests run: 9 passed, 2 skipped',
  ).run === 9,
  "the last summary of the output is the run's",
);
assert(parseNextestSummary('error: no tests to run') === null, 'an output without a summary gives nothing');
assert(parseNextestSummary('') === null, 'an empty output gives nothing');

// Lot C2: what an exit code means for each kind of step.
const countedStep = { testSummary: 'nextest' };
const skippingStep = { selfSkip: { exitCode: CORPUS_SKIPPED_EXIT_CODE, reason: 'the corpus is absent' } };
const summaryText = '     Summary [ 1s] 310 tests run: 310 passed, 1 skipped';
assert(
  stepOutcome({}, 0, null).status === 'pass' && stepOutcome({}, 1, null).status === 'fail',
  'plain steps pass on 0',
);
assert(
  stepOutcome({}, CORPUS_SKIPPED_EXIT_CODE, null).status === 'fail',
  'the skip code is a failure for a step that may not skip itself',
);
const selfSkipped = stepOutcome(skippingStep, CORPUS_SKIPPED_EXIT_CODE, null);
assert(
  selfSkipped.status === 'skip' &&
    selfSkipped.selfSkipped === true &&
    selfSkipped.reason === 'the corpus is absent',
  'a step that skips itself is skipped, never passed, and says why',
);
assert(
  stepOutcome(skippingStep, 0, null).status === 'pass' &&
    stepOutcome(skippingStep, 1, null).status === 'fail',
  'a step that may skip itself still passes on 0 and fails on anything else',
);
const counted = stepOutcome(countedStep, 0, null, summaryText);
assert(
  counted.status === 'pass' && counted.tests.run === 310 && counted.tests.skipped === 1,
  'a passing test step carries its counts',
);
const silent = stepOutcome(countedStep, 0, null, 'Finished');
assert(
  silent.status === 'fail' && silent.error.includes('no summary'),
  'a test step that passes without saying what it ran must fail',
);
const failing = stepOutcome(
  countedStep,
  100,
  null,
  '     Summary [ 1s] 310 tests run: 308 passed, 2 failed, 1 skipped',
);
assert(
  failing.status === 'fail' && failing.tests.failed === 2,
  'a failing test step still carries its counts',
);

// Lot C2: the three values the report carries, and the lines that say them.
const testsResult = { id: 'v2-nextest', status: 'pass', tests: counted.tests };
const corpusPresent = {
  id: 'v2-corpus',
  status: 'pass',
  coverage: {
    corpus: 'present',
    images: 68,
    missing: 0,
    criterion3: { pass: 46, fail: 0 },
    workerPath: { same: 61, refusedByBoth: 11, different: 0 },
  },
};
const covered = summarizeCoverage([testsResult, corpusPresent]);
assert(
  covered.testsRun === 310 &&
    covered.testsSkipped === 1 &&
    covered.corpus === 'present' &&
    covered.criterion3.pass === 46,
  'the coverage must carry the tests run, the tests skipped and the corpus',
);
assert(
  coverageLines(covered).join('\n').includes('310 tests run, 1 skipped') &&
    coverageLines(covered).join('\n').includes('corpus present, 68 images: 46 meet criterion 3, 0 fail'),
  'the console must say what a covered run covered',
);
const withoutCorpus = summarizeCoverage([testsResult, { id: 'v2-corpus', ...selfSkipped }]);
assert(
  withoutCorpus.corpus === 'absent' && withoutCorpus.criterion3 === null,
  'a run without the corpus must say so',
);
assert(
  coverageLines(withoutCorpus).some((line) => line.includes('ABSENT') && line.includes('NOT checked')),
  'the console must say that a run without the corpus did not check the photos',
);
const partial = summarizeCoverage([
  testsResult,
  { ...corpusPresent, coverage: { ...corpusPresent.coverage, corpus: 'partial', missing: 30 } },
]);
assert(
  partial.corpus === 'partial' &&
    coverageLines(partial).some((line) => line.includes('PARTIAL, 30 files missing')),
  'a corpus that lacks files must be named partial',
);
const cutShort = summarizeCoverage([
  { id: 'v2-clippy', status: 'fail' },
  { id: 'v2-nextest', status: 'skip', reason: 'a previous gate failed' },
  { id: 'v2-corpus', status: 'skip', reason: 'a previous gate failed' },
]);
assert(
  cutShort.testsRun === null &&
    cutShort.corpus === 'not-run' &&
    coverageLines(cutShort).every((line) => /unknown|NOT checked/.test(line)),
  'a run cut short must not read as covered',
);
assert(
  summarizeCoverage([{ id: 'format', status: 'pass' }]) === null,
  'a profile that counts nothing has no coverage',
);
assert(coverageLines(null).length === 0, 'and prints none');

// Lot C3: the bytes of the frozen V1 are checked by every profile that runs the fast gates, never by the v2 one,
// and the step says how many tests it ran and ignored: the test is ignored where no hashes were recorded.
for (const profile of ['fast', 'quality', 'full']) {
  const plan = createLocalGatePlan({
    profile,
    platform: 'darwin',
    architecture: 'test-arch',
    benchmarkMachine: 'local-darwin-test-machine',
  });
  const v1Bytes = plan.steps.find(({ id }) => id === 'v1-bytes');
  assert(
    v1Bytes?.command === 'cargo' &&
      v1Bytes.args.join(' ') === 'test --locked -p infinite-viewer-media-worker --test v1_bytes' &&
      v1Bytes.testSummary === 'cargo-test' &&
      !v1Bytes.externalNetwork,
    `${profile} must compare the V1's decoded bytes with the recorded hashes, offline, and count the tests`,
  );
}
assert(
  JSON.stringify(
    parseCargoTestSummary(
      'running 2 tests\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 26.44s\n',
    ),
  ) === JSON.stringify({ run: 2, planned: 2, passed: 2, failed: 0, skipped: 0, flaky: 0 }),
  'a passing cargo test summary must give its counts',
);
const ignoredRun = parseCargoTestSummary(
  'test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\u001B[1mtest result: FAILED. 3 passed; 2 failed; 0 ignored; 0 measured\u001B[0m',
);
assert(
  ignoredRun.run === 6 && ignoredRun.failed === 2 && ignoredRun.skipped === 1,
  'cargo test summaries add up over the test binaries, and an ignored test is a skipped one',
);
assert(
  parseCargoTestSummary('error: could not compile') === null,
  'an output without a result gives nothing',
);
const v1BytesStep = { testSummary: 'cargo-test' };
const platformWithoutHashes = stepOutcome(
  v1BytesStep,
  0,
  null,
  'test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out',
);
const fastCoverage = summarizeCoverage([{ id: 'v1-bytes', ...platformWithoutHashes }]);
assert(
  fastCoverage.testsRun === 1 && fastCoverage.testsSkipped === 1 && fastCoverage.corpus === null,
  'a platform without recorded hashes must show its ignored test in the coverage',
);
assert(
  coverageLines(fastCoverage).length === 1 &&
    coverageLines(fastCoverage)[0].includes('1 tests run, 1 skipped'),
  'a profile without the corpus gate says nothing of the corpus',
);
assert(
  stepOutcome(v1BytesStep, 0, null, 'Finished').status === 'fail',
  'a V1 bytes step that says nothing of its tests must fail',
);
assert(
  stepOutcome({ testSummary: 'unknown-runner' }, 0, null, 'test result: ok. 1 passed; 0 failed; 0 ignored;')
    .status === 'fail',
  'a step counted by a runner nobody parses must fail',
);

// Lot C3: the recorded file holds names and hashes only, three paths for each fixture of the repository.
const recordedV1Bytes = (await readFile('crates/media-worker/tests/v1-bytes/macos-aarch64.txt', 'utf8'))
  .trimEnd()
  .split('\n');
assert(
  recordedV1Bytes.every((line) =>
    /^[\w.-]+ (preview-4096|preview-512|full) ([0-9a-f]{64}|refused)$/.test(line),
  ),
  'the recorded V1 bytes must hold fixture names, paths and hashes only',
);
const fixtureNames = (await readdir('tests/fixtures'))
  .filter((name) => name.endsWith('.b64'))
  .map((name) => name.slice(0, -'.b64'.length))
  .toSorted();
assert(
  JSON.stringify(recordedV1Bytes.map((line) => line.split(' ').slice(0, 2).join(' '))) ===
    JSON.stringify(
      fixtureNames.flatMap((name) =>
        ['preview-4096', 'preview-512', 'full'].map((path) => `${name} ${path}`),
      ),
    ),
  'every fixture of the repository must have its three recorded V1 hashes, and nothing else',
);

// Lot C2: the same, through real processes: a counted step's output is shown and its summary read, on either
// stream, and a gate that exits with the skip code is skipped.
const realPlan = createLocalGatePlan({
  profile: 'v2',
  platform: 'darwin',
  architecture: 'test-arch',
  benchmarkMachine: 'local-darwin-test-machine',
});
const quiet = { stdout: null, stderr: null };
const printing = (statement) => ({ id: 'probe', label: 'probe', command: 'node', args: ['-e', statement] });
const ranOnStderr = await runStep(
  {
    ...printing("console.error('     Summary [ 1s] 12 tests run: 12 passed, 3 skipped')"),
    testSummary: 'nextest',
  },
  realPlan,
  'unknown',
  quiet,
);
assert(
  ranOnStderr.status === 'pass' && ranOnStderr.tests.run === 12 && ranOnStderr.tests.skipped === 3,
  'the summary of a real counted step must be read from its error stream',
);
const ranOnStdout = await runStep(
  {
    ...printing(
      "console.log('x'.repeat(40000)); console.log('     Summary [ 1s] 7 tests run: 5 passed, 2 failed, 0 skipped'); process.exit(100)",
    ),
    testSummary: 'nextest',
  },
  realPlan,
  'unknown',
  quiet,
);
assert(
  ranOnStdout.status === 'fail' && ranOnStdout.exitCode === 100 && ranOnStdout.tests.failed === 2,
  'the summary must be read after a long output, and a failing run keeps its counts',
);
const ranSilent = await runStep(
  { ...printing("console.log('done')"), testSummary: 'nextest' },
  realPlan,
  'unknown',
  quiet,
);
assert(ranSilent.status === 'fail', 'a real counted step that prints no summary must fail');
const ranSkipped = await runStep(
  { ...printing(`process.exit(${CORPUS_SKIPPED_EXIT_CODE})`), selfSkip: skippingStep.selfSkip },
  realPlan,
  'unknown',
  quiet,
);
assert(
  ranSkipped.status === 'skip' && ranSkipped.selfSkipped,
  'a real gate that exits with the skip code is skipped',
);
const ranPlain = await runStep(
  printing(`process.exit(${CORPUS_SKIPPED_EXIT_CODE})`),
  realPlan,
  'unknown',
  quiet,
);
assert(ranPlain.status === 'fail', 'and the same code from any other step is a failure');

// Lot C2: the runner keeps the counts of the corpus gate's report, and nothing else of it.
const coverageRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-coverage-'));
try {
  const reportPath = corpusCoveragePath('darwin');
  await mkdir(join(coverageRoot, 'artifacts/v2/local-gates'), { recursive: true });
  assert(
    (await readCoverageReport(reportPath, coverageRoot)) === null,
    'a gate that wrote no report covered nothing',
  );
  await writeFile(
    join(coverageRoot, reportPath),
    JSON.stringify({
      corpus: 'present',
      images: 68,
      missing: 0,
      criterion3: { pass: 46, fail: 0 },
      workerPath: { same: 61, refusedByBoth: 11, different: 0 },
      machine: { alias: 'local-darwin-test-machine' },
      checks: [{ check: 'images that fail criterion 3', ok: true }],
    }),
  );
  const read = await readCoverageReport(reportPath, coverageRoot);
  assert(
    JSON.stringify(Object.keys(read)) ===
      JSON.stringify(['corpus', 'images', 'missing', 'criterion3', 'workerPath']) &&
      read.corpus === 'present' &&
      read.criterion3.pass === 46,
    'the counts of the corpus gate must reach the run report, and only they',
  );
  await writeFile(join(coverageRoot, reportPath), '{ not json');
  assert(
    (await readCoverageReport(reportPath, coverageRoot)) === null,
    'an unreadable report covers nothing',
  );
} finally {
  await rm(coverageRoot, { recursive: true, force: true });
}

const performancePlan = createLocalGatePlan({
  profile: 'performance',
  platform: 'darwin',
  benchmarkMachine: 'local-darwin-test-machine',
});
const corpusProducer = performancePlan.steps.find(({ id }) => id === 'benchmark-corpus');
const loadSummary = performancePlan.steps.find(({ id }) => id === 'benchmark-load-summary');
const decodeSummary = performancePlan.steps.find(({ id }) => id === 'benchmark-decode-summary');
assert(
  corpusProducer.cleanPaths?.includes('artifacts/benchmarks/corpus-load.json') &&
    corpusProducer.cleanPaths?.includes('artifacts/benchmarks/corpus-decode.json'),
  'the corpus producer must delete both stale reports before running',
);
assert(
  loadSummary.summarizes?.producerId === 'benchmark-corpus' &&
    decodeSummary.summarizes?.producerId === 'benchmark-corpus',
  'corpus summaries must be tied to an attempted producer',
);
assert(
  !summaryProducerWasAttempted(loadSummary, [{ id: 'benchmark-corpus', status: 'skip' }]),
  'a skipped producer must not permit an old summary to run',
);
assert(
  summaryProducerWasAttempted(loadSummary, [{ id: 'benchmark-corpus', status: 'fail' }]),
  'a failed producer may summarize the fresh red report it emitted',
);

const evidenceRoot = await mkdtemp(join(tmpdir(), 'infinite-viewer-local-evidence-'));
try {
  const evidenceDirectory = resolve(evidenceRoot, 'artifacts/benchmarks');
  const evidencePath = resolve(evidenceDirectory, 'corpus-load.json');
  const evidenceStep = {
    cleanPaths: ['artifacts/benchmarks/corpus-load.json'],
    summarizes: { producerId: 'producer', path: 'artifacts/benchmarks/corpus-load.json' },
  };
  await mkdir(evidenceDirectory, { recursive: true });
  await writeFile(evidencePath, `${JSON.stringify({ gitSha: 'stale-sha' })}\n`);
  assert(
    (await inspectStepEvidence(evidenceStep, 'current-sha', evidenceRoot)).status === 'invalid',
    'a stale benchmark SHA must fail evidence inspection',
  );
  await clearStepOutputs(evidenceStep, evidenceRoot);
  assert(!existsSync(evidencePath), 'producer cleanup must remove a stale report');
  await writeFile(evidencePath, `${JSON.stringify({ gitSha: 'current-sha' })}\n`);
  assert(
    (await inspectStepEvidence(evidenceStep, 'current-sha', evidenceRoot)).status === 'ok',
    'fresh benchmark evidence must be accepted',
  );
} finally {
  await rm(evidenceRoot, { recursive: true, force: true });
}

assert(nativeBinaryPath('darwin') === 'target/debug/infinite-viewer', 'macOS binary path changed');
assert(nativeBinaryPath('linux') === 'target/debug/infinite-viewer', 'Linux binary path changed');
assert(nativeBinaryPath('win32') === 'target/debug/infinite-viewer.exe', 'Windows binary path changed');
assert(sourceEvidenceEligible('0123456789abcdef', false), 'clean commits must be evidence eligible');
assert(!sourceEvidenceEligible('0123456789abcdef', true), 'dirty trees must not be milestone evidence');
assert(!sourceEvidenceEligible('unknown', false), 'unknown revisions must not be milestone evidence');
assertThrows(() => nativeBinaryPath('freebsd'), 'native E2E must reject unsupported platforms');
assertThrows(
  () => createLocalGatePlan({ profile: 'unknown', platform: 'darwin' }),
  'unknown profiles must fail closed',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'native',
      platform: 'darwin',
      withWindowsSmb: true,
      windowsSmbRoot: '\\\\server\\share',
    }),
  'Windows SMB evidence must reject non-Windows hosts',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'native',
      platform: 'win32',
      withWindowsSmb: true,
      windowsSmbRoot: '',
    }),
  'Windows SMB evidence must require an explicit UNC root',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'fast',
      platform: 'win32',
      withWindowsSmb: true,
      windowsSmbRoot: '\\\\server\\share',
    }),
  'Windows SMB evidence must remain attached to native/full profiles',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'native',
      platform: 'darwin',
      withWindowsScanLiveness: true,
    }),
  'Windows scan liveness evidence must reject non-Windows hosts',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'fast',
      platform: 'win32',
      withWindowsScanLiveness: true,
    }),
  'Windows scan liveness evidence must remain attached to native/full profiles',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'fast',
      platform: 'win32',
      withCatalogContention: true,
    }),
  'catalogue contention evidence must remain attached to native/full profiles',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'native',
      platform: 'darwin',
      withWindowsBlockedScan: true,
    }),
  'Windows blocked scan evidence must reject non-Windows hosts',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'fast',
      platform: 'win32',
      withWindowsBlockedScan: true,
    }),
  'Windows blocked scan evidence must remain attached to native/full profiles',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'native',
      platform: 'darwin',
      withWindowsDisplayMove: true,
    }),
  'Windows physical display evidence must reject non-Windows hosts',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'fast',
      platform: 'win32',
      withWindowsDisplayMove: true,
    }),
  'Windows physical display evidence must remain attached to native/full profiles',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'fast',
      platform: 'win32',
      withRenameHardKill: true,
    }),
  'rename hard-kill evidence must remain attached to native/full profiles',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'native',
      platform: 'darwin',
      withWindowsRenameChaos: true,
    }),
  'Windows rename chaos evidence must reject non-Windows hosts',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'fast',
      platform: 'win32',
      withWindowsRenameChaos: true,
    }),
  'Windows rename chaos evidence must remain attached to native/full profiles',
);
assertThrows(
  () =>
    createLocalGatePlan({
      profile: 'performance',
      platform: 'darwin',
      benchmarkMachine: '/Users/personal-host',
    }),
  'unsafe benchmark aliases must fail closed',
);
const explicitMachine = createLocalGatePlan({
  profile: 'performance',
  platform: 'darwin',
  benchmarkMachine: 'studio-m4-64gb',
});
assert(explicitMachine.machine === 'studio-m4-64gb', 'explicit benchmark machine identity is ignored');
assert(
  explicitMachine.steps.every(({ env }) => env?.INFINITE_VIEWER_BENCH_MACHINE === 'studio-m4-64gb'),
  'performance steps must receive the resolved machine identity',
);
const previousCanonicalMachine = process.env.INFINITE_VIEWER_BENCH_MACHINE;
const previousCompatibilityMachine = process.env.ATLAS_BENCH_MACHINE;
try {
  delete process.env.INFINITE_VIEWER_BENCH_MACHINE;
  process.env.ATLAS_BENCH_MACHINE = 'env-macos-arm64-m4-64gb';
  assert(
    createLocalGatePlan({ profile: 'performance', platform: 'darwin' }).machine === 'env-macos-arm64-m4-64gb',
    'ATLAS_BENCH_MACHINE compatibility alias must be preserved',
  );
  process.env.INFINITE_VIEWER_BENCH_MACHINE = 'canonical-macos-arm64-m4-64gb';
  assert(
    createLocalGatePlan({ profile: 'performance', platform: 'darwin' }).machine ===
      'canonical-macos-arm64-m4-64gb',
    'INFINITE_VIEWER_BENCH_MACHINE must precede the compatibility alias',
  );
} finally {
  if (previousCanonicalMachine === undefined) delete process.env.INFINITE_VIEWER_BENCH_MACHINE;
  else process.env.INFINITE_VIEWER_BENCH_MACHINE = previousCanonicalMachine;
  if (previousCompatibilityMachine === undefined) delete process.env.ATLAS_BENCH_MACHINE;
  else process.env.ATLAS_BENCH_MACHINE = previousCompatibilityMachine;
}
const offlineStep = explicitMachine.steps[0];
const offlineEnvironment = localGateEnvironment(explicitMachine, offlineStep, {
  GITHUB_TOKEN: 'must-not-survive',
  GH_TOKEN: 'must-not-survive',
});
assert(offlineEnvironment.CARGO_NET_OFFLINE === 'true', 'regular Cargo gates must be offline');
assert(offlineEnvironment.npm_config_offline === 'true', 'regular npm gates must be offline');
assert(offlineEnvironment.CI === 'true', 'Tauri-compatible CI boolean must be used');
assert(!offlineEnvironment.GITHUB_TOKEN && !offlineEnvironment.GH_TOKEN, 'hosted tokens must be removed');
const auditedEnvironment = localGateEnvironment(
  explicitMachine,
  createLocalGatePlan({
    profile: 'fast',
    platform: 'darwin',
    withDependencyAudits: true,
  }).steps.find(({ externalNetwork }) => externalNetwork),
  {},
);
assert(auditedEnvironment.CARGO_NET_OFFLINE === 'false', 'explicit audits must allow Cargo network');
assert(auditedEnvironment.npm_config_offline === 'false', 'explicit audits must allow npm network');

console.log(
  'Local automation validated: six offline profiles, fresh SHA-bound evidence, macOS/Windows native build-before-E2E, no hosted workflows.',
);

function assertNoRemoteAutomation(plan) {
  const forbidden = /(?:^|\s)(?:gh|curl|wget|scp|rsync)\b|git\s+push|upload-artifact|github\.com/iu;
  for (const step of plan.steps) {
    const commandLine = [step.command, ...step.args].join(' ');
    assert(!forbidden.test(commandLine), `${step.id} contains remote or upload automation`);
  }
}

function assertThrows(callback, message) {
  let threw = false;
  try {
    callback();
  } catch {
    threw = true;
  }
  assert(threw, message);
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}
