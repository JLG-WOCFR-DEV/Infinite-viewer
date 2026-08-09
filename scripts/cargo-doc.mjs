import { spawnSync } from 'node:child_process';

const forwardedArgs = process.argv.slice(2);
const hasPackageSelection = forwardedArgs.some((argument) => argument === '--package' || argument === '-p');
const cargoArgs = ['doc', '--locked'];
if (!hasPackageSelection) cargoArgs.push('--workspace');
cargoArgs.push('--all-features', '--no-deps', '--document-private-items', ...forwardedArgs);

const result = spawnSync('cargo', cargoArgs, {
  stdio: 'inherit',
  env: { ...process.env, RUSTDOCFLAGS: '-D warnings' },
  shell: process.platform === 'win32',
});
process.exitCode = result.status ?? 1;
