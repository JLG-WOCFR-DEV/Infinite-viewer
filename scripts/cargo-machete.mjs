import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { stripVTControlCharacters } from 'node:util';

export function runCargoMachete({
  execute = spawnSync,
  stdout = (text) => process.stdout.write(text),
  stderr = (text) => process.stderr.write(text),
} = {}) {
  const result = execute('cargo', ['machete', '--with-metadata'], {
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
    shell: process.platform === 'win32',
  });
  stdout(result.stdout ?? '');
  stderr(result.stderr ?? '');
  if (result.error) stderr(`${result.error.message}\n`);
  if (result.error || result.signal) return result.status || 1;
  if (result.status !== 0) return result.status ?? 1;
  const output = stripVTControlCharacters(`${result.stdout ?? ''}\n${result.stderr ?? ''}`);
  if (/(?:^|\n)\s*error(?: when handling\b|:|\[)/iu.test(output)) {
    stderr('cargo-machete reported an incomplete analysis despite exiting zero.\n');
    return 1;
  }
  return 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = runCargoMachete();
}
