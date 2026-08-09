import { spawnSync } from 'node:child_process';

const required = [
  ['cargo', ['--version']],
  ['rustc', ['--version']],
  ['rustfmt', ['--version']],
  ['cargo', ['clippy', '--version']],
  ['node', ['--version']],
  ['npm', ['--version']],
  ['taplo', ['--version']],
];

const optional = [
  ['cargo', ['nextest', '--version']],
  ['cargo', ['deny', '--version']],
  ['cargo', ['audit', '--version']],
  ['cargo', ['llvm-cov', '--version']],
  ['cargo', ['machete', '--version']],
];

let failed = false;
for (const [command, args] of required) {
  const result = spawnSync(command, args, { encoding: 'utf8' });
  if (result.status !== 0) {
    failed = true;
    console.error(`FAIL ${String(command)} ${String(args.join(' '))}`);
  } else {
    console.log(`PASS ${String(result.stdout || result.stderr).trim()}`);
  }
}
for (const [command, args] of optional) {
  const result = spawnSync(command, args, { encoding: 'utf8' });
  if (result.status !== 0) {
    console.log(`SKIP ${String(command)} ${String(args.join(' '))} (install for full CI parity)`);
  } else {
    console.log(`PASS ${String(result.stdout || result.stderr).trim()}`);
  }
}
if (failed) process.exitCode = 1;
