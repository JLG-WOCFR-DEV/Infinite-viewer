import { createHash } from 'node:crypto';
import { mkdir, mkdtemp, readFile, readdir, rm, symlink, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
  detectorNoticeEntries,
  noticeDigest,
  packageNoticeFiles,
  publishNoticeCollection,
  rustNoticePackages,
  supplementalNoticeMetadata,
  verifyNoticeInputs,
} from '../../scripts/collect-macos-notices.mjs';

const root = resolve(import.meta.dirname, '../..');
const temporary = [];
const bytes = Buffer.from('Copyright Example\nPermission notice\n');
const digest = noticeDigest(bytes);
const blob = createHash('sha1').update(`blob ${bytes.length}\0`).update(bytes).digest('hex');

async function fixture() {
  const parent = join(root, 'artifacts/distribution-notice-tests');
  await mkdir(parent, { recursive: true });
  const directory = await mkdtemp(join(parent, 'fixture-'));
  temporary.push(directory);
  const vendor = join(directory, 'third_party/distribution-notices');
  await mkdir(join(vendor, 'texts'), { recursive: true });
  await Promise.all(
    ['Cargo.lock', 'package-lock.json', 'rust-toolchain.toml'].map((name) =>
      writeFile(join(directory, name), name),
    ),
  );
  await writeFile(join(vendor, `texts/${digest}.txt`), bytes);
  const manifest = {
    schemaVersion: 1,
    completeForDistribution: false,
    cargoLockSha256: noticeDigest(Buffer.from('Cargo.lock')),
    npmLockSha256: noticeDigest(Buffer.from('package-lock.json')),
    sources: [{ file: `texts/${digest}.txt`, sha256: digest, bytes: bytes.length, expectedBlobSha: blob }],
    supplements: [
      {
        ecosystem: 'rust',
        name: 'example',
        version: '1.0.0',
        license: 'MIT',
        sourceIndexes: [0],
        reviewRequired: ['Attribution incomplete'],
      },
    ],
    pendingGlobalReview: [],
  };
  const availability = {
    schemaVersion: 1,
    completeForDistribution: false,
    cargoLockSha256: manifest.cargoLockSha256,
    packages: [
      {
        name: 'example',
        version: '1.0.0',
        archiveSha256: 'a'.repeat(64),
        sourceUrl: 'https://static.crates.io/crates/example/example-1.0.0.crate',
        installedFilesUnmodified: true,
      },
    ],
  };
  const embedded = {
    schemaVersion: 1,
    completeForDistribution: false,
    cargoLockSha256: manifest.cargoLockSha256,
    rustToolchainFileSha256: noticeDigest(Buffer.from('rust-toolchain.toml')),
    sources: [],
    remainingReview: [],
  };
  const save = async () => {
    await Promise.all(
      [
        ['manifest.json', manifest],
        ['source-availability.json', availability],
        ['embedded-components.json', embedded],
      ].map(([name, value]) => writeFile(join(vendor, name), JSON.stringify(value))),
    );
  };
  await save();
  return { directory, vendor, manifest, availability, embedded, save };
}

afterEach(async () => {
  await Promise.all(temporary.splice(0).map((directory) => rm(directory, { recursive: true, force: true })));
});

describe('pinned distribution notice inputs', () => {
  it('keeps the SDK review blocking after a package license choice is recorded', async () => {
    const f = await fixture();
    f.manifest.supplements[0].license = 'Zlib OR Apache-2.0 OR MIT';
    f.manifest.supplements[0].selectedLicense = 'Zlib';
    f.manifest.supplements[0].reviewRequired = [];
    f.manifest.pendingGlobalReview = ['Apple SDK derivation review'];
    await f.save();
    expect((await verifyNoticeInputs(f.directory)).blockers).toContain('Apple SDK derivation review');
  });

  it.each([
    ['MIT', 'Zlib'],
    ['MIT AND Apache-2.0', 'MIT'],
    ['Apache-2.0 WITH LLVM-exception', 'Apache-2.0'],
    ['Zlib OR MIT', 'Zlib OR MIT'],
  ])('rejects selecting %s as %s without a declared simple alternative', async (license, selected) => {
    const f = await fixture();
    Object.assign(f.manifest.supplements[0], { license, selectedLicense: selected });
    await f.save();
    await expect(verifyNoticeInputs(f.directory)).rejects.toThrow('Selected license');
  });

  it('retains exact upstream bytes and explicit open attribution', async () => {
    const f = await fixture();
    const value = await verifyNoticeInputs(f.directory);
    expect(value.materials[0].bytes).toEqual(bytes);
    expect(value.blockers).toContain('example@1.0.0: Attribution incomplete');
  });

  it('keeps an open package review blocking even when manifest completion flags are set', async () => {
    const f = await fixture();
    f.manifest.completeForDistribution = true;
    f.availability.completeForDistribution = true;
    f.embedded.completeForDistribution = true;
    await f.save();
    expect((await verifyNoticeInputs(f.directory)).blockers).toContain(
      'example@1.0.0: Attribution incomplete',
    );
  });

  it.each(['Cargo.lock', 'package-lock.json', 'rust-toolchain.toml'])(
    'rejects stale %s bindings',
    async (name) => {
      const f = await fixture();
      await writeFile(join(f.directory, name), 'changed');
      await expect(verifyNoticeInputs(f.directory)).rejects.toThrow(/no longer match/u);
    },
  );

  it('rejects modified text even when the length is unchanged', async () => {
    const f = await fixture();
    await writeFile(join(f.vendor, `texts/${digest}.txt`), Buffer.alloc(bytes.length, 120));
    await expect(verifyNoticeInputs(f.directory)).rejects.toThrow('Pinned notice content changed');
  });

  it('checks the upstream Git blob independently of SHA-256', async () => {
    const f = await fixture();
    f.manifest.sources[0].expectedBlobSha = '0'.repeat(40);
    await f.save();
    await expect(verifyNoticeInputs(f.directory)).rejects.toThrow('Pinned upstream Git blob changed');
  });

  it('rejects traversal in a manifest source', async () => {
    const f = await fixture();
    f.manifest.sources[0].file = '../../Cargo.lock';
    await f.save();
    await expect(verifyNoticeInputs(f.directory)).rejects.toThrow('Invalid notice path');
  });

  it('rejects a symlink to a file outside the notice directory', async () => {
    const f = await fixture();
    const path = join(f.vendor, `texts/${digest}.txt`);
    await rm(path);
    await symlink(join(f.directory, 'Cargo.lock'), path);
    await expect(verifyNoticeInputs(f.directory)).rejects.toThrow('regular file');
  });

  it('rejects supplemental references outside the source list', async () => {
    const f = await fixture();
    f.manifest.supplements[0].sourceIndexes = [1];
    await f.save();
    await expect(verifyNoticeInputs(f.directory)).rejects.toThrow('Invalid supplemental source reference');
  });

  it('rejects a substituted source download location', async () => {
    const f = await fixture();
    f.availability.packages[0].sourceUrl = 'https://example.invalid/source.crate';
    await f.save();
    await expect(verifyNoticeInputs(f.directory)).rejects.toThrow('Unexpected MPL source URL');
  });
});

const graphPackage = (id, source = 'registry') => ({ id, name: id, source });
const edge = (id, kind = null) => ({ pkg: id, dep_kinds: [{ kind }] });
const pkg = (materials) => ({
  ecosystem: 'rust',
  name: 'example',
  version: '1.0.0',
  license: 'MIT',
  materials,
});

describe('notice coverage', () => {
  it('checks procedural macro classification against Cargo instead of excluding the package', () => {
    const supplemental = {
      ...pkg([]),
      distributionRole: 'build-time-proc-macro',
      reviewRequired: ['Missing notice'],
    };
    const installed = { ...pkg([]), targets: [{ kind: ['proc-macro'] }] };
    expect(supplementalNoticeMetadata(installed, supplemental)).toMatchObject({
      distributionRole: 'build-time-proc-macro',
      reviewRequired: ['Missing notice'],
    });
    installed.targets.push({ kind: ['lib'] });
    expect(() => supplementalNoticeMetadata(installed, supplemental)).toThrow('Cargo targets');
    expect(() => supplementalNoticeMetadata(pkg([]), supplemental)).toThrow('Cargo targets');
  });

  it('rejects a license choice attached to a different installed package', () => {
    expect(() =>
      supplementalNoticeMetadata(pkg([]), { ...pkg([]), version: '2.0.0', selectedLicense: 'MIT' }),
    ).toThrow('package identity');
  });

  it('collects uncommon license suffixes and nested exceptions without copying code or nested npm installs', async () => {
    const f = await fixture();
    const names = [
      'LICENSE.MIT',
      'LICENSE_APACHE-2.0',
      'COPYING',
      'src/unicode_tables/LICENSE-UNICODE',
      'licenses/LLVM-exception',
      'src/copying.rs',
      'node_modules/child/LICENSE',
    ];
    await Promise.all(
      names.map(async (name) => {
        await mkdir(join(f.directory, 'package', name, '..'), { recursive: true });
        await writeFile(join(f.directory, 'package', name), bytes);
      }),
    );
    const files = await packageNoticeFiles(join(f.directory, 'package'));
    expect(files.map((entry) => entry.sourcePath).toSorted((a, b) => a.localeCompare(b))).toEqual(
      names.slice(0, 5).toSorted((a, b) => a.localeCompare(b)),
    );
  });

  it('traverses normal and build dependencies once, excluding dev-only edges', () => {
    const metadata = {
      packages: [
        graphPackage('app', null),
        graphPackage('normal'),
        graphPackage('build'),
        graphPackage('shared'),
        graphPackage('dev'),
      ],
      resolve: {
        nodes: [
          { id: 'app', deps: [edge('normal'), edge('build', 'build'), edge('dev', 'dev')] },
          { id: 'normal', deps: [edge('shared')] },
          { id: 'build', deps: [edge('shared')] },
          { id: 'shared', deps: [edge('normal')] },
          { id: 'dev', deps: [] },
        ],
      },
    };
    expect(
      rustNoticePackages(metadata, ['app'])
        .map((entry) => entry.name)
        .toSorted((a, b) => a.localeCompare(b)),
    ).toEqual(['build', 'normal', 'shared']);
  });

  it('refuses an incomplete Cargo graph', () => {
    expect(() =>
      rustNoticePackages({ packages: [{ id: 'app', name: 'app', source: null }], resolve: { nodes: [] } }, [
        'app',
      ]),
    ).toThrow('Incomplete Cargo dependency graph');
  });
});

describe('notice publication', () => {
  const source = { gitSha: 'a'.repeat(40), dirty: true, sha256: 'b'.repeat(64) };

  it('publishes the choice, historical provenance and remaining review together', async () => {
    const f = await fixture();
    const entry = {
      ...pkg([
        {
          bytes,
          label: 'Historical upstream notice',
          sourceUrl: 'https://example.invalid/LICENSE',
          origin: 'Historical notice; current authors may differ.',
        },
      ]),
      selectedLicense: 'MIT',
      attributionNotes: ['Current declaration retained separately.'],
    };
    const result = await publishNoticeCollection(
      f.directory,
      await verifyNoticeInputs(f.directory),
      [entry],
      [],
      source,
      { draft: true },
    );
    const notice = await readFile(join(result.destination, 'NOTICE-DRAFT.md'), 'utf8');
    expect(notice).toContain('Selected license: MIT');
    expect(notice).toContain('Historical upstream notice');
    expect(notice).toContain('https://example.invalid/LICENSE');
    expect(notice).toContain('Historical notice; current authors may differ.');
    expect(notice).toContain('Current declaration retained separately.');
    expect(notice).toContain('Attribution incomplete');
    expect(result.inventory.packages[0].selectedLicense).toBe('MIT');
    expect(result.inventory.completeForDistribution).toBe(false);
  });

  it('refuses normal output while any attribution remains open', async () => {
    const f = await fixture();
    await expect(
      publishNoticeCollection(
        f.directory,
        await verifyNoticeInputs(f.directory),
        [pkg([{ sourcePath: 'LICENSE', bytes }])],
        [],
        source,
        { draft: false },
      ),
    ).rejects.toThrow('incomplete');
  });

  it('never marks an explicit draft ready, including when its supplied review list is empty', async () => {
    const f = await fixture();
    const inputs = await verifyNoticeInputs(f.directory);
    inputs.blockers = [];
    const result = await publishNoticeCollection(
      f.directory,
      inputs,
      [pkg([{ sourcePath: 'LICENSE', bytes }])],
      [],
      source,
      { draft: true },
    );
    expect(result.inventory.completeForDistribution).toBe(false);
    expect(await readFile(join(result.destination, 'NOTICE-DRAFT.md'), 'utf8')).toContain(
      'NOT APPROVED FOR DISTRIBUTION',
    );
  });

  it('blocks a package without text even if the input review was completed', async () => {
    const f = await fixture();
    const inputs = await verifyNoticeInputs(f.directory);
    inputs.blockers = [];
    await expect(
      publishNoticeCollection(f.directory, inputs, [pkg([])], [], source, { draft: false }),
    ).rejects.toThrow('incomplete');
  });

  it('deduplicates identical texts referenced concurrently within a package and as extras', async () => {
    const f = await fixture();
    const material = { sourcePath: 'LICENSE', bytes };
    const result = await publishNoticeCollection(
      f.directory,
      await verifyNoticeInputs(f.directory),
      [pkg([material, material])],
      [material],
      source,
      { draft: true },
    );
    expect(result.inventory.textFiles).toBe(1);
    expect(await readFile(join(result.destination, result.inventory.packages[0].files[0].file))).toEqual(
      bytes,
    );
  });

  it('rejects private paths and removes only its own incomplete output', async () => {
    const f = await fixture();
    const parent = join(f.directory, 'artifacts/distribution-notices');
    await mkdir(parent, { recursive: true });
    await writeFile(join(parent, 'keep'), 'untouched');
    await expect(
      publishNoticeCollection(
        f.directory,
        await verifyNoticeInputs(f.directory),
        [
          pkg([
            { sourcePath: 'LICENSE', bytes },
            { sourcePath: 'NOTICE', bytes: Buffer.from(f.directory) },
          ]),
        ],
        [],
        source,
        { draft: true },
      ),
    ).rejects.toThrow('private paths');
    expect(await readdir(parent)).toEqual(['keep']);
  });
});

function stagedDetectorFixture() {
  return {
    schemaVersion: 1,
    component: 'infinite-viewer-file-type-sidecar',
    target: 'aarch64-apple-darwin',
    buildProfile: 'release',
    onnxRuntime: '1.24.2',
    magika: '1.1.0',
    model: { name: 'standard_v3_3', sha256: digest },
    files: [
      { name: 'LICENSE.onnxruntime.txt', role: 'notice' },
      { name: 'ThirdPartyNotices.onnxruntime.txt', role: 'notice' },
      { name: 'LICENSE.magika.license.txt', role: 'license' },
      { name: 'LICENSE.ort.license-apache.txt', role: 'license' },
      { name: 'LICENSE.ort.license-mit.txt', role: 'license' },
      { name: 'LICENSE.ort-sys.license-apache.txt', role: 'license' },
      { name: 'LICENSE.ort-sys.license-mit.txt', role: 'license' },
    ],
  };
}

describe('detector notice completeness', () => {
  const model = { packageVersion: '1.1.0', model: 'standard_v3_3', sha256: digest };

  it('requires every staged runtime and wrapper notice', () => {
    const stage = stagedDetectorFixture();
    expect(detectorNoticeEntries(stage, model)).toHaveLength(7);
    stage.files.pop();
    expect(() => detectorNoticeEntries(stage, model)).toThrow('incomplete or duplicated');
  });

  it('does not let a repeated notice stand in for a missing one', () => {
    const stage = stagedDetectorFixture();
    stage.files[6] = stage.files[0];
    expect(() => detectorNoticeEntries(stage, model)).toThrow('incomplete or duplicated');
  });

  it('rejects notices collected for a different runtime release', () => {
    const stage = stagedDetectorFixture();
    stage.onnxRuntime = '1.0.0';
    expect(() => detectorNoticeEntries(stage, model)).toThrow('differs from the reviewed notice inputs');
  });
});
