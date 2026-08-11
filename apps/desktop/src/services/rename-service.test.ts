import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { Effect } from 'effect';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import {
  RenameOperationQueryServiceError,
  executeRenamePreview,
  executeRenameResume,
  findLatestActionableRenameOperation,
  getRenameOperationStatus,
  isInvalidatingRenameResumeError,
  isRetryableRenameResumeError,
  listRenameOperations,
  prepareRenamePreview,
  prepareRenameResume,
  prepareRenameUndoPreview,
} from './rename-service';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';
const ASSET_ID = '00000000-0000-4000-8000-000000000002';
const LOCATION_ID = '00000000-0000-4000-8000-000000000003';
const PREVIEW_ID = '00000000-0000-4000-8000-000000000004';
const UNDO_PREVIEW_ID = '00000000-0000-4000-8000-000000000005';
const CASE_ASSET_ID = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
const CASE_LOCATION_ID = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';

function renameSummary(overrides: Record<string, unknown> = {}) {
  return {
    operationId: PREVIEW_ID,
    rootId: ROOT_ID,
    kind: 'forward',
    parentOperationId: null,
    state: 'completed',
    entryCount: 1,
    revision: '7',
    createdAtMs: '1000',
    updatedAtMs: '2000',
    availableAction: 'undo',
    ...overrides,
  };
}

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
  it('lists and loads only decoded root-scoped rename summaries', async () => {
    const cursor = `ivr1_${'11'.repeat(40)}`;
    const calls: Array<{ command: string; args: unknown }> = [];
    mockIPC((command, args) => {
      calls.push({ command, args });
      if (command === 'rename_operations_list') {
        return {
          operations: [renameSummary()],
          nextCursor: cursor,
        };
      }
      if (command === 'rename_operation_status') return null;
      throw new Error(`Unexpected command: ${command}`);
    });

    const page = await Effect.runPromise(listRenameOperations({ rootId: ROOT_ID, limit: 25 }));
    expect(page).toEqual({
      operations: [
        {
          operationId: PREVIEW_ID,
          rootId: ROOT_ID,
          kind: 'forward',
          parentOperationId: null,
          state: 'completed',
          entryCount: 1,
          revision: '7',
          createdAtMs: '1000',
          updatedAtMs: '2000',
          availableAction: 'undo',
        },
      ],
      nextCursor: cursor,
    });
    await expect(
      Effect.runPromise(getRenameOperationStatus({ rootId: ROOT_ID, operationId: PREVIEW_ID })),
    ).resolves.toBeNull();
    expect(calls).toEqual([
      {
        command: 'rename_operations_list',
        args: { payload: { rootId: ROOT_ID, limit: 25 } },
      },
      {
        command: 'rename_operation_status',
        args: { payload: { rootId: ROOT_ID, operationId: PREVIEW_ID } },
      },
    ]);
  });

  it('returns a newer resumable operation instead of exposing an older Undo', async () => {
    const cursor = `ivr1_${'22'.repeat(40)}`;
    const calls: unknown[] = [];
    mockIPC((command, args) => {
      if (command !== 'rename_operations_list') throw new Error(`Unexpected command: ${command}`);
      calls.push(args);
      return {
        operations: [renameSummary({ state: 'prepared', availableAction: 'resume' })],
        nextCursor: cursor,
      };
    });

    await expect(Effect.runPromise(findLatestActionableRenameOperation(ROOT_ID))).resolves.toMatchObject({
      availableAction: 'resume',
      state: 'prepared',
    });
    expect(calls).toEqual([{ payload: { rootId: ROOT_ID, limit: 25 } }]);
  });

  it('skips newer cancelled and rolled-back rows to find their actionable parent', async () => {
    mockIPC(() => ({
      operations: [
        renameSummary({ state: 'cancelled', availableAction: null }),
        renameSummary({ state: 'rolledBack', availableAction: null }),
        renameSummary(),
      ],
      nextCursor: null,
    }));

    await expect(Effect.runPromise(findLatestActionableRenameOperation(ROOT_ID))).resolves.toMatchObject({
      operationId: PREVIEW_ID,
      availableAction: 'undo',
    });
  });

  it('stops actionable history discovery after four pages', async () => {
    let pageIndex = 0;
    mockIPC(() => {
      pageIndex += 1;
      return {
        operations: [renameSummary({ state: 'cancelled', availableAction: null })],
        nextCursor: `ivr1_${pageIndex.toString(16).padStart(80, '0')}`,
      };
    });

    await expect(Effect.runPromise(findLatestActionableRenameOperation(ROOT_ID))).resolves.toBeNull();
    expect(pageIndex).toBe(4);
  });

  it('treats any unsafe non-terminal row without an action as a discovery barrier', async () => {
    mockIPC(() => ({
      operations: [
        renameSummary({ kind: 'legacy', state: 'publishing', availableAction: null }),
        renameSummary(),
      ],
      nextCursor: null,
    }));

    await expect(Effect.runPromise(findLatestActionableRenameOperation(ROOT_ID))).resolves.toBeNull();
  });

  it('returns typed generic errors for invalid queries and malformed native summaries', async () => {
    let invoked = false;
    mockIPC(() => {
      invoked = true;
      return {
        operations: [renameSummary({ state: 'unknown', availableAction: null })],
        nextCursor: null,
      };
    });

    await expect(
      Effect.runPromise(Effect.flip(listRenameOperations({ rootId: ROOT_ID, limit: 101 }))),
    ).resolves.toMatchObject({
      name: 'RenameOperationQueryServiceError',
      code: 'invalidRequest',
    } satisfies Partial<RenameOperationQueryServiceError>);
    expect(invoked).toBe(false);
    const requestWithNativePath = { rootId: ROOT_ID, path: '/private/root' };
    await expect(
      Effect.runPromise(Effect.flip(listRenameOperations(requestWithNativePath))),
    ).resolves.toMatchObject({
      name: 'RenameOperationQueryServiceError',
      code: 'invalidRequest',
    } satisfies Partial<RenameOperationQueryServiceError>);
    expect(invoked).toBe(false);

    await expect(
      Effect.runPromise(Effect.flip(listRenameOperations({ rootId: ROOT_ID }))),
    ).resolves.toMatchObject({
      name: 'RenameOperationQueryServiceError',
      code: 'unavailable',
    } satisfies Partial<RenameOperationQueryServiceError>);
  });

  it('prepares and retries Resume with the exact same opaque token', async () => {
    const calls: Array<{ command: string; args: unknown }> = [];
    let executeAttempts = 0;
    mockIPC((command, args) => {
      calls.push({ command, args });
      if (command === 'rename_resume_prepare') return { resumeToken: UNDO_PREVIEW_ID };
      if (command === 'rename_resume_execute') {
        executeAttempts += 1;
        if (executeAttempts === 1) {
          throw { code: 'indeterminate', message: 'Lost response.' };
        }
        return {
          rootId: ROOT_ID,
          operationId: PREVIEW_ID,
          state: 'rolledBack',
          revision: '8',
          entryCount: 1,
          locationKeys: [LOCATION_ID],
        };
      }
      throw new Error(`Unexpected command: ${command}`);
    });

    const prepared = await Effect.runPromise(
      prepareRenameResume({ rootId: ROOT_ID, operationId: PREVIEW_ID, revision: '7' }),
    );
    await expect(
      Effect.runPromise(
        executeRenameResume(
          {
            rootId: ROOT_ID,
            operationId: PREVIEW_ID,
            revision: '7',
            resumeToken: prepared.resumeToken,
          },
          1,
        ),
      ),
    ).resolves.toMatchObject({ state: 'rolledBack', locationKeys: [LOCATION_ID] });
    expect(calls.slice(1)).toEqual([
      {
        command: 'rename_resume_execute',
        args: {
          payload: {
            rootId: ROOT_ID,
            operationId: PREVIEW_ID,
            revision: '7',
            resumeToken: UNDO_PREVIEW_ID,
          },
        },
      },
      {
        command: 'rename_resume_execute',
        args: {
          payload: {
            rootId: ROOT_ID,
            operationId: PREVIEW_ID,
            revision: '7',
            resumeToken: UNDO_PREVIEW_ID,
          },
        },
      },
    ]);
  });

  it('rejects excess Resume fields and responses correlated to another root', async () => {
    let invoked = false;
    mockIPC((command) => {
      invoked = true;
      return command === 'rename_resume_prepare'
        ? { resumeToken: UNDO_PREVIEW_ID, sourcePath: '/private/file.png' }
        : {
            rootId: CASE_LOCATION_ID,
            operationId: PREVIEW_ID,
            state: 'completed',
            revision: '8',
            entryCount: 1,
            locationKeys: [LOCATION_ID],
          };
    });
    await expect(
      Effect.runPromise(prepareRenameResume({ rootId: ROOT_ID, operationId: PREVIEW_ID, revision: '7' })),
    ).rejects.toThrow(/reprise/);
    expect(invoked).toBe(true);

    mockIPC((command) =>
      command === 'rename_resume_prepare'
        ? { resumeToken: UNDO_PREVIEW_ID }
        : {
            rootId: CASE_LOCATION_ID,
            operationId: PREVIEW_ID,
            state: 'completed',
            revision: '8',
            entryCount: 1,
            locationKeys: [LOCATION_ID],
          },
    );
    await expect(
      Effect.runPromise(
        executeRenameResume(
          {
            rootId: ROOT_ID,
            operationId: PREVIEW_ID,
            revision: '7',
            resumeToken: UNDO_PREVIEW_ID,
          },
          1,
        ),
      ),
    ).rejects.toThrow(/ne correspond pas/);
  });

  it('rejects forbidden native response fields instead of silently stripping them', async () => {
    const extras = [{ sourcePath: '/private/source.png' }, { failureCode: 'private_failure' }];
    let responseIndex = 0;
    mockIPC(() => ({
      operations: [renameSummary(extras[responseIndex++])],
      nextCursor: null,
    }));

    const expectRejectedExtra = () =>
      expect(
        Effect.runPromise(Effect.flip(listRenameOperations({ rootId: ROOT_ID }))),
      ).resolves.toMatchObject({
        name: 'RenameOperationQueryServiceError',
        code: 'unavailable',
      } satisfies Partial<RenameOperationQueryServiceError>);
    await expectRejectedExtra();
    expect(responseIndex).toBe(1);
    await expectRejectedExtra();
    expect(responseIndex).toBe(2);
  });

  it('rejects list and status responses correlated to another root or operation', async () => {
    const otherRootId = '00000000-0000-4000-8000-000000000099';
    const otherOperationId = '00000000-0000-4000-8000-000000000098';
    let statusResponse = renameSummary({ rootId: otherRootId });
    mockIPC((command) => {
      if (command === 'rename_operations_list') {
        return { operations: [renameSummary({ rootId: otherRootId })], nextCursor: null };
      }
      if (command === 'rename_operation_status') return statusResponse;
      throw new Error(`Unexpected command: ${command}`);
    });

    await expect(
      Effect.runPromise(Effect.flip(listRenameOperations({ rootId: ROOT_ID }))),
    ).resolves.toMatchObject({ code: 'unavailable' });
    await expect(
      Effect.runPromise(Effect.flip(getRenameOperationStatus({ rootId: ROOT_ID, operationId: PREVIEW_ID }))),
    ).resolves.toMatchObject({ code: 'unavailable' });

    statusResponse = renameSummary({ operationId: otherOperationId });
    await expect(
      Effect.runPromise(Effect.flip(getRenameOperationStatus({ rootId: ROOT_ID, operationId: PREVIEW_ID }))),
    ).resolves.toMatchObject({ code: 'unavailable' });
  });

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

  it('prepares an exact inverse preview for a completed rename operation', async () => {
    const calls: Array<{ command: string; args: unknown }> = [];
    const forwardPreview = {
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
    mockIPC((command, args) => {
      calls.push({ command, args });
      return {
        previewId: UNDO_PREVIEW_ID,
        planHash: '33'.repeat(32),
        analysisHash: '44'.repeat(32),
        entryCount: 1,
        entries: [
          {
            assetId: ASSET_ID,
            locationKey: LOCATION_ID,
            sourceName: 'après.png',
            targetName: 'avant.png',
          },
        ],
      };
    });

    await expect(
      Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId: ROOT_ID, completedOperationId: PREVIEW_ID },
          { expectedEntryCount: 1, completedPreview: forwardPreview },
        ),
      ),
    ).resolves.toMatchObject({ previewId: UNDO_PREVIEW_ID, entryCount: 1 });
    expect(calls).toEqual([
      {
        command: 'rename_undo_preview',
        args: { payload: { rootId: ROOT_ID, completedOperationId: PREVIEW_ID } },
      },
    ]);
  });

  it('prepares a persisted Undo preview without a previous React preview', async () => {
    mockIPC(() => ({
      previewId: UNDO_PREVIEW_ID,
      planHash: '33'.repeat(32),
      analysisHash: '44'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: ASSET_ID,
          locationKey: LOCATION_ID,
          sourceName: 'après.png',
          targetName: 'avant.png',
        },
      ],
    }));

    await expect(
      Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId: ROOT_ID, completedOperationId: PREVIEW_ID },
          { expectedEntryCount: 1 },
        ),
      ),
    ).resolves.toMatchObject({ previewId: UNDO_PREVIEW_ID, entryCount: 1 });
  });

  it('requires a persisted Undo preview to match the history entry count exactly', async () => {
    mockIPC(() => ({
      previewId: UNDO_PREVIEW_ID,
      planHash: '33'.repeat(32),
      analysisHash: '44'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: ASSET_ID,
          locationKey: LOCATION_ID,
          sourceName: 'après.png',
          targetName: 'avant.png',
        },
      ],
    }));

    await expect(
      Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId: ROOT_ID, completedOperationId: PREVIEW_ID },
          { expectedEntryCount: 2 },
        ),
      ),
    ).rejects.toThrow(/ne correspondent pas/);
  });

  it('normalizes UUID casing while preserving the asset/location bijection', async () => {
    const completedPreview = {
      previewId: 'cccccccc-cccc-4ccc-8ccc-cccccccccccc',
      planHash: '11'.repeat(32),
      analysisHash: '22'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: CASE_ASSET_ID,
          locationKey: CASE_LOCATION_ID,
          sourceName: 'avant.png',
          targetName: 'après.png',
        },
      ],
    } as const;
    mockIPC(() => ({
      previewId: UNDO_PREVIEW_ID,
      planHash: '33'.repeat(32),
      analysisHash: '44'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: CASE_ASSET_ID.toUpperCase(),
          locationKey: CASE_LOCATION_ID.toUpperCase(),
          sourceName: 'après.png',
          targetName: 'avant.png',
        },
      ],
    }));

    await expect(
      Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId: ROOT_ID, completedOperationId: completedPreview.previewId.toUpperCase() },
          { expectedEntryCount: 1, completedPreview },
        ),
      ),
    ).resolves.toMatchObject({ entryCount: 1 });
  });

  it('rejects an internally inconsistent persisted Undo preview', async () => {
    const duplicate = {
      assetId: ASSET_ID,
      locationKey: LOCATION_ID,
      sourceName: 'après.png',
      targetName: 'avant.png',
    };
    mockIPC(() => ({
      previewId: UNDO_PREVIEW_ID,
      planHash: '33'.repeat(32),
      analysisHash: '44'.repeat(32),
      entryCount: 2,
      entries: [duplicate, duplicate],
    }));

    await expect(
      Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId: ROOT_ID, completedOperationId: PREVIEW_ID },
          { expectedEntryCount: 2 },
        ),
      ),
    ).rejects.toThrow(/ne correspondent pas/);
  });

  it('rejects an Undo preview that substitutes a location, asset, or reversed name', async () => {
    const forwardPreview = {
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
    const responses = [
      {
        assetId: ASSET_ID,
        locationKey: '00000000-0000-4000-8000-000000000099',
        sourceName: 'après.png',
        targetName: 'avant.png',
      },
      {
        assetId: ASSET_ID,
        locationKey: LOCATION_ID,
        sourceName: 'après.png',
        targetName: 'autre.png',
      },
      {
        assetId: CASE_ASSET_ID,
        locationKey: LOCATION_ID,
        sourceName: 'après.png',
        targetName: 'avant.png',
      },
    ];
    let responseIndex = 0;
    mockIPC(() => ({
      previewId: UNDO_PREVIEW_ID,
      planHash: '33'.repeat(32),
      analysisHash: '44'.repeat(32),
      entryCount: 1,
      entries: [responses[responseIndex++]],
    }));

    const prepareUndo = () =>
      Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId: ROOT_ID, completedOperationId: PREVIEW_ID },
          { expectedEntryCount: 1, completedPreview: forwardPreview },
        ),
      );
    await expect(prepareUndo()).rejects.toThrow(/ne correspondent pas/);
    await expect(prepareUndo()).rejects.toThrow(/ne correspondent pas/);
    await expect(prepareUndo()).rejects.toThrow(/ne correspondent pas/);
  });

  it('rejects duplicate entries in an otherwise equal-sized Undo preview', async () => {
    const secondLocationId = '00000000-0000-4000-8000-000000000006';
    const forwardPreview = {
      previewId: PREVIEW_ID,
      planHash: '11'.repeat(32),
      analysisHash: '22'.repeat(32),
      entryCount: 2,
      entries: [
        {
          assetId: ASSET_ID,
          locationKey: LOCATION_ID,
          sourceName: 'avant-a.png',
          targetName: 'après-a.png',
        },
        {
          assetId: ASSET_ID,
          locationKey: secondLocationId,
          sourceName: 'avant-b.png',
          targetName: 'après-b.png',
        },
      ],
    } as const;
    const duplicate = {
      assetId: ASSET_ID,
      locationKey: LOCATION_ID,
      sourceName: 'après-a.png',
      targetName: 'avant-a.png',
    };
    mockIPC(() => ({
      previewId: UNDO_PREVIEW_ID,
      planHash: '33'.repeat(32),
      analysisHash: '44'.repeat(32),
      entryCount: 2,
      entries: [duplicate, { ...duplicate, assetId: CASE_ASSET_ID }],
    }));

    await expect(
      Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId: ROOT_ID, completedOperationId: PREVIEW_ID },
          { expectedEntryCount: 2, completedPreview: forwardPreview },
        ),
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
            { assetId: CASE_ASSET_ID, locationKey: LOCATION_ID },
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

  it('classifies structural Resume failures across the Effect and IPC boundary', () => {
    expect(isInvalidatingRenameResumeError({ code: 'staleResume' })).toBe(true);
    expect(isInvalidatingRenameResumeError({ code: 'manualAttention' })).toBe(true);
    expect(isRetryableRenameResumeError({ code: 'indeterminate' })).toBe(true);
    expect(isRetryableRenameResumeError({ code: 'unavailable' })).toBe(true);
    expect(isInvalidatingRenameResumeError({ code: 'indeterminate' })).toBe(false);
    expect(isRetryableRenameResumeError({ code: 'resumeUnavailable' })).toBe(false);
  });
});
