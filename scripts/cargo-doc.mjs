import { spawnSync } from 'node:child_process';

const result = spawnSync(
  'cargo',
  ['doc', '--workspace', '--all-features', '--no-deps', '--document-private-items'],
  {
    stdio: 'inherit',
    env: { ...process.env, RUSTDOCFLAGS: '-D warnings' },
    shell: process.platform === 'win32',
  },
);
process.exitCode = result.status ?? 1;
