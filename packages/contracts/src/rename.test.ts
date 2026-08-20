import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import {
  RENAME_COMMANDS,
  RenameExecutionResultSchema,
  RenameOperationReportResultSchema,
  RenameOperationStatusResultSchema,
  RenameOperationSummarySchema,
  RenameOperationsListRequestSchema,
  RenameOperationsPageSchema,
  RenamePreviewResultSchema,
  RenameResumeExecuteRequestSchema,
  RenameResumePrepareResultSchema,
  RenameResumeResultSchema,
  RenameUndoPreviewRequestSchema,
} from './rename';

const FIRST_ID = '00000000-0000-4000-8000-000000000001';
const SECOND_ID = '00000000-0000-4000-8000-000000000002';
const THIRD_ID = '00000000-0000-4000-8000-000000000003';

function validOperationSummary(overrides: Record<string, unknown> = {}) {
  return {
    operationId: FIRST_ID,
    rootId: SECOND_ID,
    kind: 'forward',
    parentOperationId: null,
    state: 'completed',
    entryCount: 1,
    revision: '1',
    createdAtMs: '1000',
    updatedAtMs: '2000',
    availableAction: 'undo',
    ...overrides,
  };
}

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

  it('keeps Resume capability payloads opaque, redacted, and internally complete', () => {
    expect(
      Schema.decodeUnknownSync(RenameResumeExecuteRequestSchema)({
        rootId: FIRST_ID,
        operationId: SECOND_ID,
        revision: '7',
        resumeToken: THIRD_ID,
      }),
    ).toBeDefined();
    expect(Schema.decodeUnknownSync(RenameResumePrepareResultSchema)({ resumeToken: THIRD_ID })).toEqual({
      resumeToken: THIRD_ID,
    });
    expect(
      Schema.decodeUnknownSync(RenameResumeResultSchema)({
        rootId: FIRST_ID,
        operationId: SECOND_ID,
        state: 'rolledBack',
        revision: '8',
        entryCount: 1,
        locationKeys: [THIRD_ID],
      }),
    ).toBeDefined();
    expect(() =>
      Schema.decodeUnknownSync(RenameResumeResultSchema)({
        rootId: FIRST_ID,
        operationId: SECOND_ID,
        state: 'completed',
        revision: '8',
        entryCount: 2,
        locationKeys: [THIRD_ID, THIRD_ID],
      }),
    ).toThrow(/filter/);
    expect(RENAME_COMMANDS.resumePrepare).toBe('rename_resume_prepare');
    expect(RENAME_COMMANDS.resumeExecute).toBe('rename_resume_execute');
  });

  it('decodes the exact redacted rename history summary with decimal counters', () => {
    const summary = Schema.decodeUnknownSync(RenameOperationSummarySchema)({
      ...validOperationSummary(),
      kind: 'undo',
      parentOperationId: THIRD_ID,
      state: 'catalogPending',
      entryCount: 2,
      revision: '18446744073709551615',
      updatedAtMs: '9223372036854775807',
      availableAction: 'resume',
    });
    expect(summary).toEqual({
      operationId: FIRST_ID,
      rootId: SECOND_ID,
      kind: 'undo',
      parentOperationId: THIRD_ID,
      state: 'catalogPending',
      entryCount: 2,
      revision: '18446744073709551615',
      createdAtMs: '1000',
      updatedAtMs: '9223372036854775807',
      availableAction: 'resume',
    });
    const encoded = JSON.stringify(summary).toLowerCase();
    for (const forbidden of ['path', 'name', 'fingerprint', 'failure', 'hash']) {
      expect(encoded).not.toContain(forbidden);
    }
  });

  it('keeps list cursors opaque and bounds optional page sizes', () => {
    const cursor = `ivr1_${'11'.repeat(40)}`;
    expect(
      Schema.decodeUnknownSync(RenameOperationsListRequestSchema)({
        rootId: FIRST_ID,
        limit: 100,
        cursor,
      }),
    ).toEqual({ rootId: FIRST_ID, limit: 100, cursor });
    expect(
      Schema.decodeUnknownSync(RenameOperationsPageSchema)({ operations: [], nextCursor: null }),
    ).toEqual({ operations: [], nextCursor: null });
    for (const request of [
      { rootId: FIRST_ID, limit: 0 },
      { rootId: FIRST_ID, limit: 101 },
      { rootId: FIRST_ID, cursor: 'invalid' },
    ]) {
      expect(() => Schema.decodeUnknownSync(RenameOperationsListRequestSchema)(request)).toThrow(
        /Expected|between|pattern/,
      );
    }
    expect(RENAME_COMMANDS.operationsList).toBe('rename_operations_list');
    expect(RENAME_COMMANDS.operationStatus).toBe('rename_operation_status');
  });

  it('accepts null for a root-scoped missing status and rejects malformed summaries', () => {
    expect(Schema.decodeUnknownSync(RenameOperationStatusResultSchema)(null)).toBeNull();
    for (const invalid of [
      { state: 'unknown', revision: '1' },
      { state: 'completed', revision: 1 },
      { state: 'completed', revision: '-1' },
    ]) {
      expect(() =>
        Schema.decodeUnknownSync(RenameOperationSummarySchema)({
          operationId: FIRST_ID,
          rootId: SECOND_ID,
          kind: 'forward',
          parentOperationId: null,
          state: invalid.state,
          entryCount: 1,
          revision: invalid.revision,
          createdAtMs: '0',
          updatedAtMs: '0',
          availableAction: null,
        }),
      ).toThrow(/Expected|pattern/);
    }
  });

  it('decodes an exhaustive redacted line report and rejects contradictory rows', () => {
    const report = {
      operationId: FIRST_ID,
      rootId: SECOND_ID,
      state: 'publishing',
      revision: '7',
      updatedAtMs: '2000',
      attentionRequired: false,
      entryCount: 2,
      entries: [
        {
          entryIndex: 0,
          assetId: THIRD_ID,
          locationKey: '00000000-0000-4000-8000-000000000004',
          sourceName: 'avant-a.png',
          targetName: 'après-a.png',
          state: 'published',
          updatedAtMs: '1900',
          attentionRequired: false,
        },
        {
          entryIndex: 1,
          assetId: '00000000-0000-4000-8000-000000000005',
          locationKey: '00000000-0000-4000-8000-000000000006',
          sourceName: 'avant-b.png',
          targetName: 'après-b.png',
          state: 'staged',
          updatedAtMs: '2000',
          attentionRequired: false,
        },
      ],
    };
    expect(Schema.decodeUnknownSync(RenameOperationReportResultSchema)(report)).toEqual(report);
    expect(RENAME_COMMANDS.operationReport).toBe('rename_operation_report');
    const encoded = JSON.stringify(report).toLowerCase();
    for (const forbidden of ['path', 'fingerprint', 'failure', 'planhash', 'analysishash', '.iv-stage']) {
      expect(encoded).not.toContain(forbidden);
    }
    const [firstEntry, secondEntry] = report.entries;
    if (!firstEntry || !secondEntry) throw new Error('The report fixture must contain two entries.');
    for (const invalid of [
      { ...report, entryCount: 1 },
      { ...report, entries: [{ ...firstEntry, entryIndex: 1 }, secondEntry] },
      {
        ...report,
        entries: [firstEntry, { ...secondEntry, locationKey: firstEntry.locationKey }],
      },
      { ...report, entries: [firstEntry, { ...secondEntry, updatedAtMs: '2001' }] },
      { ...report, state: 'completed' },
    ]) {
      expect(() => Schema.decodeUnknownSync(RenameOperationReportResultSchema)(invalid)).toThrow(/filter/);
    }
    expect(Schema.decodeUnknownSync(RenameOperationReportResultSchema)(null)).toBeNull();
  });

  it('rejects impossible lineage, action, bounds, and timestamp combinations', () => {
    const invalidSummaries = [
      validOperationSummary({ kind: 'undo', parentOperationId: null }),
      validOperationSummary({ kind: 'undo', parentOperationId: FIRST_ID }),
      validOperationSummary({ kind: 'forward', parentOperationId: THIRD_ID }),
      validOperationSummary({ availableAction: 'undo', state: 'publishing' }),
      validOperationSummary({ availableAction: 'undo', kind: 'undo', parentOperationId: THIRD_ID }),
      validOperationSummary({ availableAction: 'resume', state: 'completed' }),
      validOperationSummary({ availableAction: 'resume', kind: 'legacy' }),
      validOperationSummary({ availableAction: 'reviewRoot', state: 'completed' }),
      validOperationSummary({ entryCount: 10_001 }),
      validOperationSummary({ revision: '18446744073709551616' }),
      validOperationSummary({ createdAtMs: '9223372036854775808' }),
      validOperationSummary({ updatedAtMs: '9223372036854775808' }),
      validOperationSummary({ createdAtMs: '2001', updatedAtMs: '2000' }),
    ];
    for (const summary of invalidSummaries) {
      expect(() => Schema.decodeUnknownSync(RenameOperationSummarySchema)(summary)).toThrow(
        /Expected|filter|between/,
      );
    }
    for (const extra of [{ sourcePath: '/private/source.png' }, { failureCode: 'private_failure' }]) {
      expect(() =>
        Schema.decodeUnknownSync(RenameOperationSummarySchema, {
          onExcessProperty: 'error',
        })(validOperationSummary(extra)),
      ).toThrow(/is unexpected|Expected/);
    }
  });

  it('accepts only the closed available-action matrix while permitting null', () => {
    const validActions = [
      validOperationSummary({ availableAction: 'undo' }),
      ...['prepared', 'staging', 'publishing', 'catalogPending', 'rollingBack'].map((state) =>
        validOperationSummary({ state, availableAction: 'resume' }),
      ),
      validOperationSummary({ state: 'needsAttention', availableAction: 'reviewRoot' }),
      validOperationSummary({ kind: 'legacy', state: 'prepared', availableAction: null }),
      validOperationSummary({
        kind: 'undo',
        parentOperationId: THIRD_ID,
        state: 'completed',
        availableAction: null,
      }),
    ];
    for (const summary of validActions) {
      expect(Schema.decodeUnknownSync(RenameOperationSummarySchema)(summary)).toBeDefined();
    }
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
