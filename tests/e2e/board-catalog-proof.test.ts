import { mkdir, mkdtemp, readFile, rm, symlink } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { expect, test } from 'vitest';
import { readOwnedBoardRows } from './board-catalog-proof';

const boardId = 'ad000000-0000-4000-8000-000000000001';

async function fixture(run: (profile: string, path: string) => Promise<void>) {
  const profile = await mkdtemp(join(tmpdir(), 'infinite-viewer-e2e-profile-proof-'));
  const directory = join(profile, 'app-data', 'catalog');
  await mkdir(directory, { recursive: true });
  const path = join(directory, 'infinite-viewer.sqlite3');
  const database = new DatabaseSync(path);
  database.exec(`
    CREATE TABLE board_nodes(id BLOB,board_id BLOB,asset_id BLOB,location_id BLOB,present INTEGER,z_order INTEGER);
    CREATE TABLE board_node_sources(node_id BLOB,original_asset_id BLOB,original_location_id BLOB,original_root_id BLOB);
    INSERT INTO board_nodes VALUES
      (zeroblob(16),x'ad000000000040008000000000000001',x'ad000000000040008000000000000002',x'ad000000000040008000000000000003',1,0);
    INSERT INTO board_node_sources VALUES
      (zeroblob(16),x'ad000000000040008000000000000002',x'ad000000000040008000000000000003',x'ad000000000040008000000000000004');
  `);
  database.close();
  try {
    await run(profile, path);
  } finally {
    await rm(profile, { recursive: true, force: true });
  }
}

test('reads the persisted identities and presence without changing catalogue bytes', async () => {
  await fixture(async (profile, path) => {
    const before = await readFile(path);
    expect(await readOwnedBoardRows(boardId, profile)).toEqual([
      {
        nodeId: '00000000000000000000000000000000',
        assetId: 'ad000000000040008000000000000002',
        locationId: 'ad000000000040008000000000000003',
        sourceAssetId: 'ad000000000040008000000000000002',
        sourceLocationId: 'ad000000000040008000000000000003',
        sourceRootId: 'ad000000000040008000000000000004',
        present: 1,
        zOrder: 0,
      },
    ]);
    expect(await readFile(path)).toEqual(before);
    expect(await readOwnedBoardRows('ad000000-0000-4000-8000-000000000099', profile)).toEqual([]);
  });
});

test('does not hide a node whose recovery evidence is missing', async () => {
  await fixture(async (profile, path) => {
    const database = new DatabaseSync(path);
    database.exec('DELETE FROM board_node_sources;');
    database.close();
    await expect(readOwnedBoardRows(boardId, profile)).rejects.toThrow('sourceAssetId');
  });
});

test('refuses profiles outside the temporary launcher namespace', async () => {
  await expect(readOwnedBoardRows(boardId, tmpdir())).rejects.toThrow('outside an owned temporary profile');
});

test('refuses a catalogue redirected outside its profile', async () => {
  await fixture(async (profile, path) => {
    const redirected = join(profile, 'redirected.sqlite3');
    const database = new DatabaseSync(redirected);
    database.close();
    await rm(path);
    await symlink(redirected, path);
    await expect(readOwnedBoardRows(boardId, profile)).rejects.toThrow('redirected catalogue');
  });
});
