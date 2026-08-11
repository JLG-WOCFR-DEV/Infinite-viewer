import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { Effect } from 'effect';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { executeRenamePreview, prepareRenamePreview } from './rename-service';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';
const ASSET_ID = '00000000-0000-4000-8000-000000000002';
const LOCATION_ID = '00000000-0000-4000-8000-000000000003';
const PREVIEW_ID = '00000000-0000-4000-8000-000000000004';

beforeEach(() => {
  Object.defineProperty(globalThis, 'window', {
    configurable: true,
    value: globalThis,
  });
});

afterEach(() => {
  clearMocks();
});

describe('rename IPC service', () => {
  it('confirms exactly the opaque preview identifier and plan hash returned by Rust', async () => {
    const planHash = '11'.repeat(32);
    const calls: Array<{ command: string; args: unknown }> = [];
    const request = {
      rootId: ROOT_ID,
      template: 'photo-{seq:00}.{ext}',
      selections: [{ assetId: ASSET_ID, locationKey: LOCATION_ID }],
    } as const;
    mockIPC((command, args) => {
      calls.push({ command, args });
      if (command === 'rename_preview') {
        return {
          previewId: PREVIEW_ID,
          planHash,
          analysisHash: '22'.repeat(32),
          entryCount: 1,
          entries: [
            {
              assetId: ASSET_ID,
              locationKey: LOCATION_ID,
              sourceName: 'avant.png',
              targetName: 'photo-01.png',
            },
          ],
        };
      }
      if (command === 'rename_execute') {
        return { operationId: PREVIEW_ID, state: 'completed', renamedCount: 1 };
      }
      throw new Error(`Unexpected command: ${command}`);
    });

    const preview = await Effect.runPromise(prepareRenamePreview(request));
    await expect(
      Effect.runPromise(executeRenamePreview({ previewId: preview.previewId, planHash: preview.planHash })),
    ).resolves.toEqual({ operationId: PREVIEW_ID, state: 'completed', renamedCount: 1 });
    expect(calls).toEqual([
      { command: 'rename_preview', args: { payload: request } },
      {
        command: 'rename_execute',
        args: { payload: { previewId: PREVIEW_ID, planHash } },
      },
    ]);
  });

  it('rejects an incomplete native preview before React can confirm it', async () => {
    mockIPC(() => ({
      previewId: PREVIEW_ID,
      planHash: '11'.repeat(32),
      analysisHash: '22'.repeat(32),
      entryCount: 2,
      entries: [
        {
          assetId: ASSET_ID,
          locationKey: LOCATION_ID,
          sourceName: 'avant.png',
          targetName: 'après.png',
        },
      ],
    }));

    await expect(
      Effect.runPromise(
        prepareRenamePreview({
          rootId: ROOT_ID,
          template: '{name}.{ext}',
          selections: [{ assetId: ASSET_ID, locationKey: LOCATION_ID }],
        }),
      ),
    ).rejects.toThrow(/nombre de fichiers/);
  });
});
