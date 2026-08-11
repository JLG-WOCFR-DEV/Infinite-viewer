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
    await expect(Effect.runPromise(executeRenamePreview(preview))).resolves.toEqual({
      operationId: PREVIEW_ID,
      state: 'completed',
      renamedCount: 1,
    });
    expect(calls).toEqual([
      { command: 'rename_preview', args: { payload: request } },
      {
        command: 'rename_execute',
        args: { payload: { previewId: PREVIEW_ID, planHash } },
      },
    ]);
  });

  it('rejects an equal-sized preview that substitutes another opaque location', async () => {
    mockIPC(() => ({
      previewId: PREVIEW_ID,
      planHash: '11'.repeat(32),
      analysisHash: '22'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: ASSET_ID,
          locationKey: '00000000-0000-4000-8000-000000000099',
          sourceName: 'tiers.png',
          targetName: 'photo-01.png',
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
    ).rejects.toThrow(/ne correspondent pas/);
  });

  it('rejects duplicate selections before invoking native code', async () => {
    let invoked = false;
    mockIPC(() => {
      invoked = true;
      return null;
    });
    await expect(
      Effect.runPromise(
        prepareRenamePreview({
          rootId: ROOT_ID,
          template: '{name}.{ext}',
          selections: [
            { assetId: ASSET_ID, locationKey: LOCATION_ID },
            { assetId: ASSET_ID, locationKey: LOCATION_ID },
          ],
        }),
      ),
    ).rejects.toThrow(/double/);
    expect(invoked).toBe(false);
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
    ).rejects.toThrow(/ne correspondent pas/);
  });

  it('rejects a terminal result for another preview operation', async () => {
    const planHash = '11'.repeat(32);
    mockIPC((command) =>
      command === 'rename_preview'
        ? {
            previewId: PREVIEW_ID,
            planHash,
            analysisHash: '22'.repeat(32),
            entryCount: 1,
            entries: [
              {
                assetId: ASSET_ID,
                locationKey: LOCATION_ID,
                sourceName: 'avant.png',
                targetName: 'après.png',
              },
            ],
          }
        : {
            operationId: '00000000-0000-4000-8000-000000000099',
            state: 'completed',
            renamedCount: 1,
          },
    );
    const preview = await Effect.runPromise(
      prepareRenamePreview({
        rootId: ROOT_ID,
        template: '{name}.{ext}',
        selections: [{ assetId: ASSET_ID, locationKey: LOCATION_ID }],
      }),
    );
    await expect(Effect.runPromise(executeRenamePreview(preview))).rejects.toThrow(/ne correspond pas/);
  });

  it('retries the exact confirmation when the first native response is lost', async () => {
    const planHash = '11'.repeat(32);
    const preview = {
      previewId: PREVIEW_ID,
      planHash,
      analysisHash: '22'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: ASSET_ID,
          locationKey: LOCATION_ID,
          sourceName: 'avant.png',
          targetName: 'après.png',
        },
      ],
    } as const;
    const calls: unknown[] = [];
    mockIPC((command, args) => {
      if (command !== 'rename_execute') throw new Error(`Unexpected command: ${command}`);
      calls.push(args);
      if (calls.length === 1) {
        throw new Error('transport response lost after native completion');
      }
      return { operationId: PREVIEW_ID, state: 'completed', renamedCount: 1 };
    });

    await expect(Effect.runPromise(executeRenamePreview(preview))).resolves.toMatchObject({
      operationId: PREVIEW_ID,
      state: 'completed',
    });
    expect(calls).toEqual([
      { payload: { previewId: PREVIEW_ID, planHash } },
      { payload: { previewId: PREVIEW_ID, planHash } },
    ]);
  });

  it('does not retry a typed stale-preview rejection', async () => {
    let calls = 0;
    mockIPC(() => {
      calls += 1;
      const error = new Error('La confirmation ne correspond plus à l’aperçu affiché.');
      Object.assign(error, { code: 'stalePreview' });
      throw error;
    });
    const preview = {
      previewId: PREVIEW_ID,
      planHash: '11'.repeat(32),
      analysisHash: '22'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: ASSET_ID,
          locationKey: LOCATION_ID,
          sourceName: 'avant.png',
          targetName: 'après.png',
        },
      ],
    } as const;

    await expect(Effect.runPromise(executeRenamePreview(preview))).rejects.toThrow(/ne correspond plus/);
    expect(calls).toBe(1);
  });
});
