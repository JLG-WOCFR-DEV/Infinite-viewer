import assert from 'node:assert/strict';
import { test } from 'node:test';

import { runCargoMachete } from './cargo-machete.mjs';

function check(result) {
  const stdout = [];
  const stderr = [];
  const code = runCargoMachete({
    execute: (command, args, options) => {
      assert.equal(command, 'cargo');
      assert.deepEqual(args, ['machete', '--with-metadata']);
      assert.equal(options.encoding, 'utf8');
      assert.equal(options.maxBuffer, 16 * 1024 * 1024);
      return { status: 0, signal: null, stdout: '', stderr: '', ...result };
    },
    stdout: (text) => stdout.push(text),
    stderr: (text) => stderr.push(text),
  });
  return { code, stdout: stdout.join(''), stderr: stderr.join('') };
}

await test('metadata failures cannot become a success when machete exits zero', () => {
  const stderr =
    'error when handling ./crates/catalog-store/Cargo.toml: `cargo metadata` exited with an error: error: failed to download `clipboard-win v5.4.1`\n';
  const stdout = "cargo-machete didn't find any unused dependencies in this directory. Good job!\nDone!\n";
  const result = check({ stdout, stderr });
  assert.notEqual(result.code, 0);
  assert.equal(result.stdout, stdout);
  assert.ok(result.stderr.includes(stderr));
});

await test('errors on either stream and ANSI-colored diagnostics remain failures', () => {
  for (const message of [
    'error: metadata unavailable\n',
    '\u001b[31merror when handling ./Cargo.toml: missing cache\u001b[0m\n',
  ]) {
    assert.notEqual(check({ stdout: message }).code, 0);
    assert.notEqual(check({ stderr: message }).code, 0);
  }
});

await test('a completed scan without diagnostic errors passes and preserves its output', () => {
  const stdout = "cargo-machete didn't find any unused dependencies in this directory. Good job!\nDone!\n";
  assert.deepEqual(check({ stdout }), { code: 0, stdout, stderr: '' });
});

await test('existing findings and tool errors keep their nonzero exit code', () => {
  assert.equal(check({ status: 1 }).code, 1);
  assert.equal(check({ status: 2 }).code, 2);
});

await test('spawn errors, signals and missing statuses never pass', () => {
  assert.notEqual(check({ status: null, error: new Error('cargo missing') }).code, 0);
  assert.notEqual(check({ status: null, signal: 'SIGTERM' }).code, 0);
  assert.notEqual(check({ status: null }).code, 0);
});
