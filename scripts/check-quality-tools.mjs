import { spawnSync } from 'node:child_process';

const required = [
  { command: 'cargo', args: ['--version'], expected: /^cargo 1\.96\./u, description: 'Cargo 1.96' },
  { command: 'rustc', args: ['--version'], expected: /^rustc 1\.96\./u, description: 'Rust 1.96' },
  { command: 'rustfmt', args: ['--version'] },
  { command: 'cargo', args: ['clippy', '--version'] },
  {
    command: 'node',
    args: ['--version'],
    expected: /^v22\.(?:1[89]|[2-9][0-9])\./u,
    description: 'Node 22.18+',
  },
  { command: 'npm', args: ['--version'], expected: /^10\./u, description: 'npm 10' },
  { command: 'taplo', args: ['--version'], expected: /\b0\.10\.0\b/u, description: 'Taplo 0.10.0' },
];

const qualityTools = [
  {
    command: 'cargo',
    args: ['nextest', '--version'],
    expected: /\b0\.9\.143\b/u,
    description: 'cargo-nextest 0.9.143',
  },
  {
    command: 'cargo',
    args: ['deny', '--version'],
    expected: /\b0\.20\.2\b/u,
    description: 'cargo-deny 0.20.2',
  },
  {
    command: 'cargo',
    args: ['llvm-cov', '--version'],
    expected: /\b0\.8\.7\b/u,
    description: 'cargo-llvm-cov 0.8.7',
  },
  {
    command: 'cargo',
    args: ['machete', '--version'],
    expected: /\b0\.9\.2\b/u,
    description: 'cargo-machete 0.9.2',
  },
];

const auditTools = [
  {
    command: 'cargo',
    args: ['deny', '--version'],
    expected: /\b0\.20\.2\b/u,
    description: 'cargo-deny 0.20.2',
  },
  {
    command: 'cargo',
    args: ['audit', '--version'],
    expected: /\b0\.22\.2\b/u,
    description: 'cargo-audit 0.22.2',
  },
];

const strictQuality = process.argv.includes('--strict-quality');
const strictAudits = process.argv.includes('--strict-audits');

let failed = false;
for (const { command, args, expected, description } of required) {
  const result = spawnSync(command, args, { encoding: 'utf8' });
  const output = (result.stdout || result.stderr).trim();
  if (result.status !== 0 || (expected && !expected.test(output))) {
    failed = true;
    console.error(`FAIL ${command} ${args.join(' ')}${description ? ` (expected ${description})` : ''}`);
  } else {
    console.log(`PASS ${output}`);
  }
}
checkTools(qualityTools, strictQuality, 'full local quality');
checkTools(auditTools, strictAudits, 'network dependency audits');

if (failed) process.exitCode = 1;

function checkTools(tools, strict, purpose) {
  const seen = new Set();
  for (const { command, args, expected, description } of tools) {
    const key = `${command} ${args.join(' ')}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const result = spawnSync(command, args, { encoding: 'utf8' });
    const output = (result.stdout || result.stderr).trim();
    if (result.status === 0 && (!expected || expected.test(output))) {
      console.log(`PASS ${output}`);
      continue;
    }
    if (strict) {
      failed = true;
      console.error(`FAIL ${key} (expected ${description}; required for ${purpose})`);
    } else {
      console.log(`SKIP ${key} (install ${description} for ${purpose})`);
    }
  }
}
