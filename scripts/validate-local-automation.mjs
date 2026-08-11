import { existsSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';

import {
  LOCAL_GATE_PROFILES,
  createLocalGatePlan,
  localGateEnvironment,
  nativeBinaryPath,
  sourceEvidenceEligible,
} from './run-local-gates.mjs';

assert(
  JSON.stringify(LOCAL_GATE_PROFILES) ===
    JSON.stringify(['fast', 'quality', 'native', 'performance', 'full']),
  'local gate profiles changed unexpectedly',
);

const packageJson = JSON.parse(await readFile('package.json', 'utf8'));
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

for (const platform of ['darwin', 'win32']) {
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
  const buildIndex = nativePlan.steps.findIndex(({ id }) => id === 'native-e2e-build');
  const e2eIndex = nativePlan.steps.findIndex(({ id }) => id === 'native-e2e');
  assert(buildIndex >= 0 && e2eIndex > buildIndex, `native ${platform} must build before E2E`);
  assert(
    nativePlan.steps[buildIndex].env.VITE_ATLAS_E2E === '1',
    `native ${platform} build must enable the test-only E2E feature`,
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

assert(nativeBinaryPath('darwin') === 'target/debug/atlas-desktop', 'macOS binary path changed');
assert(nativeBinaryPath('win32') === 'target/debug/atlas-desktop.exe', 'Windows binary path changed');
assert(sourceEvidenceEligible('0123456789abcdef', false), 'clean commits must be evidence eligible');
assert(!sourceEvidenceEligible('0123456789abcdef', true), 'dirty trees must not be milestone evidence');
assert(!sourceEvidenceEligible('unknown', false), 'unknown revisions must not be milestone evidence');
assertThrows(() => nativeBinaryPath('linux'), 'native E2E must reject unsupported platforms');
assertThrows(
  () => createLocalGatePlan({ profile: 'unknown', platform: 'darwin' }),
  'unknown profiles must fail closed',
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
  explicitMachine.steps.every(({ env }) => env?.ATLAS_BENCH_MACHINE === 'studio-m4-64gb'),
  'performance steps must receive the resolved machine identity',
);
const previousMachine = process.env.ATLAS_BENCH_MACHINE;
try {
  process.env.ATLAS_BENCH_MACHINE = 'env-macos-arm64-m4-64gb';
  assert(
    createLocalGatePlan({ profile: 'performance', platform: 'darwin' }).machine === 'env-macos-arm64-m4-64gb',
    'ATLAS_BENCH_MACHINE from the environment must be preserved',
  );
} finally {
  if (previousMachine === undefined) delete process.env.ATLAS_BENCH_MACHINE;
  else process.env.ATLAS_BENCH_MACHINE = previousMachine;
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
  'Local automation validated: five offline profiles, explicit audits only, macOS/Windows native build-before-E2E, no hosted workflows.',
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
