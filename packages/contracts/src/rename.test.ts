import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import {
  RENAME_COMMANDS,
  RenameExecutionResultSchema,
  RenamePreviewResultSchema,
  RenameUndoPreviewRequestSchema,
} from './rename';

const FIRST_ID = '00000000-0000-4000-8000-000000000001';
const SECOND_ID = '00000000-0000-4000-8000-000000000002';
const THIRD_ID = '00000000-0000-4000-8000-000000000003';

describe('rename IPC boundary', () => {
  it('decodes only redacted leaf-name preview evidence', () => {
    const preview = Schema.decodeUnknownSync(RenamePreviewResultSchema)({
      previewId: FIRST_ID,
      planHash: '11'.repeat(32),
      analysisHash: '22'.repeat(32),
      entryCount: 1,
      entries: [
        {
          assetId: SECOND_ID,
          locationKey: THIRD_ID,
          sourceName: 'avant.png',
          targetName: 'après.png',
        },
      ],
    });

    expect(preview.entries[0]).toEqual({
      assetId: SECOND_ID,
      locationKey: THIRD_ID,
      sourceName: 'avant.png',
      targetName: 'après.png',
    });
    expect(JSON.stringify(preview)).not.toContain('absolutePath');
    expect(JSON.stringify(preview)).not.toContain('pathKey');
  });

  it('accepts only the completed terminal execution shape', () => {
    expect(
      Schema.decodeUnknownSync(RenameExecutionResultSchema)({
        operationId: FIRST_ID,
        state: 'completed',
        renamedCount: 2,
      }),
    ).toEqual({ operationId: FIRST_ID, state: 'completed', renamedCount: 2 });
    expect(() =>
      Schema.decodeUnknownSync(RenameExecutionResultSchema)({
        operationId: FIRST_ID,
        state: 'needsAttention',
        renamedCount: 0,
      }),
    ).toThrow(/completed/);
  });

  it('keeps Undo preview requests root-scoped and opaque', () => {
    expect(
      Schema.decodeUnknownSync(RenameUndoPreviewRequestSchema)({
        rootId: FIRST_ID,
        completedOperationId: SECOND_ID,
      }),
    ).toEqual({ rootId: FIRST_ID, completedOperationId: SECOND_ID });
    expect(RENAME_COMMANDS.undoPreview).toBe('rename_undo_preview');
  });

  it('rejects hashes that are not canonical lowercase SHA-256 hex', () => {
    for (const planHash of ['11', 'GG'.repeat(32), 'AA'.repeat(32)]) {
      expect(() =>
        Schema.decodeUnknownSync(RenamePreviewResultSchema)({
          previewId: FIRST_ID,
          planHash,
          analysisHash: '22'.repeat(32),
          entryCount: 1,
          entries: [
            {
              assetId: SECOND_ID,
              locationKey: THIRD_ID,
              sourceName: 'avant.png',
              targetName: 'après.png',
            },
          ],
        }),
      ).toThrow(/pattern|Expected/);
    }
  });
});
