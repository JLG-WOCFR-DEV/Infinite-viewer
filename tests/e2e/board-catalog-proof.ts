import { realpath } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, dirname, join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { Schema } from 'effect';

const HexId = Schema.String.pipe(Schema.pattern(/^[0-9a-f]{32}$/u));
const Rows = Schema.Array(
  Schema.Struct({
    nodeId: HexId,
    assetId: HexId,
    locationId: HexId,
    sourceAssetId: HexId,
    sourceLocationId: HexId,
    sourceRootId: HexId,
    present: Schema.Literal(0, 1),
    zOrder: Schema.Number.pipe(Schema.int()),
  }),
);

/** Read only the disposable catalogue owned by the standard per-spec launcher. */
export async function readOwnedBoardRows(
  boardId: string,
  profileRoot = process.env['INFINITE_VIEWER_TEST_PROFILE_ROOT'],
) {
  const id = Schema.decodeUnknownSync(Schema.UUID)(boardId);
  if (!profileRoot) throw new Error('The isolated desktop profile is required for board proof');
  const [profile, temporary] = await Promise.all([realpath(profileRoot), realpath(tmpdir())]);
  if (dirname(profile) !== temporary || !basename(profile).startsWith('infinite-viewer-e2e-profile-')) {
    throw new Error('Board proof refuses a catalogue outside an owned temporary profile');
  }
  const path = join(profile, 'app-data', 'catalog', 'infinite-viewer.sqlite3');
  if ((await realpath(path)) !== path) throw new Error('Board proof refuses a redirected catalogue');
  const database = new DatabaseSync(path, { readOnly: true, allowExtension: false });
  try {
    database.exec('PRAGMA query_only=ON; PRAGMA busy_timeout=2000;');
    const rows = database
      .prepare(
        `SELECT lower(hex(n.id)) AS nodeId, lower(hex(n.asset_id)) AS assetId,
                lower(hex(n.location_id)) AS locationId, n.present, n.z_order AS zOrder,
                lower(hex(s.original_asset_id)) AS sourceAssetId,
                lower(hex(s.original_location_id)) AS sourceLocationId,
                lower(hex(s.original_root_id)) AS sourceRootId
         FROM board_nodes n LEFT JOIN board_node_sources s ON s.node_id=n.id
         WHERE n.board_id=? ORDER BY n.z_order,n.id`,
      )
      .all(Buffer.from(id.replaceAll('-', ''), 'hex'));
    return Schema.decodeUnknownSync(Rows)(rows);
  } finally {
    database.close();
  }
}
