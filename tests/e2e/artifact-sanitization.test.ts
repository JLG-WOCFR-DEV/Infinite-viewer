import { execFile } from 'node:child_process';
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { homedir, tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { promisify } from 'node:util';
import { afterEach, describe, expect, it } from 'vitest';

const execFileAsync = promisify(execFile);
const sanitizer = resolve(import.meta.dirname, '../../scripts/sanitize-text-artifacts.mjs');
const temporaryDirectories: string[] = [];

afterEach(async () => {
  await Promise.all(temporaryDirectories.splice(0).map((path) => rm(path, { recursive: true, force: true })));
});

async function createArtifacts() {
  const root = await realpath(await mkdtemp(resolve(tmpdir(), 'viewer-artifact-sanitization-')));
  temporaryDirectories.push(root);
  const buildLog = resolve(root, 'artifacts/build.log');
  const e2eLog = resolve(root, 'tests/e2e/artifacts/native.log');
  await Promise.all([
    mkdir(resolve(root, 'artifacts')),
    mkdir(resolve(root, 'tests/e2e/artifacts'), { recursive: true }),
  ]);
  const original = `build at ${root}/source, home ${homedir()}/fixture\n`;
  await Promise.all([writeFile(buildLog, original), writeFile(e2eLog, original)]);
  return { root, buildLog, e2eLog, original };
}

describe('artifact sanitization scope', () => {
  it('finishes E2E without rewriting a build log owned by another running job', async () => {
    const fixture = await createArtifacts();
    await execFileAsync(process.execPath, [sanitizer, '--e2e-only'], { cwd: fixture.root });
    expect(await readFile(fixture.buildLog, 'utf8')).toBe(fixture.original);
    expect(await readFile(fixture.e2eLog, 'utf8')).toBe('build at source, home <home>/fixture\n');
  });

  it('keeps the explicit full cleanup covering both artifact trees', async () => {
    const fixture = await createArtifacts();
    await execFileAsync(process.execPath, [sanitizer], { cwd: fixture.root });
    expect(await readFile(fixture.buildLog, 'utf8')).toBe('build at source, home <home>/fixture\n');
    expect(await readFile(fixture.e2eLog, 'utf8')).toBe('build at source, home <home>/fixture\n');
  });

  it('rejects an unknown scope before modifying any artifact', async () => {
    const fixture = await createArtifacts();
    await expect(
      execFileAsync(process.execPath, [sanitizer, '--unknown'], { cwd: fixture.root }),
    ).rejects.toThrow('Unknown artifact sanitization scope');
    expect(await readFile(fixture.buildLog, 'utf8')).toBe(fixture.original);
  });

  it('escapes redaction markers in XML attributes and failure text without changing existing entities', async () => {
    const fixture = await createArtifacts();
    const xml = resolve(fixture.root, 'artifacts/failure.xml');
    await writeFile(
      xml,
      `<testsuites><testsuite><testcase><failure message="at ${homedir()}/file">${fixture.root}\nat /Users/sanitizer-fixture/source &amp; preserved</failure></testcase></testsuite></testsuites>`,
    );
    await execFileAsync(process.execPath, [sanitizer], { cwd: fixture.root });
    const expected =
      '<testsuites><testsuite><testcase><failure message="at &lt;home&gt;/file">&lt;workspace&gt;\nat &lt;home&gt;/source &amp; preserved</failure></testcase></testsuite></testsuites>';
    expect(await readFile(xml, 'utf8')).toBe(expected);
    await execFileAsync(process.execPath, [sanitizer], { cwd: fixture.root });
    expect(await readFile(xml, 'utf8')).toBe(expected);
  });
});
