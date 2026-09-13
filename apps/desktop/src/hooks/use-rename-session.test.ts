import type { BrowseAsset, RenameOperationSummary } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import {
  createRenameHistorySession,
  createRenameSelectionSession,
  isInvalidatedRenameResume,
  visibleRenameOperation,
  visibleRenameSession,
} from './use-rename-session';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';
const OTHER_ROOT_ID = '00000000-0000-4000-8000-000000000002';
const OPERATION_ID = '00000000-0000-4000-8000-000000000003';

function asset(assetId: string, locationKey: string): BrowseAsset {
  return {
    assetId,
    locationKey,
    layoutIndex: 0,
    rootId: ROOT_ID,
    relativePath: 'image.png',
    fileName: 'image.png',
    mediaType: 'image/png',
    width: 1_200,
    height: 800,
    rating: 0,
    favorite: false,
    label: null,
    missing: false,
    geometryRevision: 0,
    quarterTurns: 0,
    straightenDegrees: 0,
    crop: null,
    previewCachePath: null,
    canvasRect: null,
  };
}

function operation(overrides: Partial<RenameOperationSummary> = {}): RenameOperationSummary {
  return {
    operationId: OPERATION_ID,
    rootId: ROOT_ID,
    kind: 'forward',
    parentOperationId: null,
    state: 'prepared',
    entryCount: 2,
    revision: 'revision-1',
    createdAtMs: '1',
    updatedAtMs: '2',
    availableAction: 'resume',
    ...overrides,
  };
}

describe('rename session projection', () => {
  it('projects only stable asset and location identifiers into a selection session', () => {
    expect(
      createRenameSelectionSession(ROOT_ID, [asset('asset-1', 'location-1'), asset('asset-2', 'location-2')]),
    ).toEqual({
      rootId: ROOT_ID,
      selections: [
        { assetId: 'asset-1', locationKey: 'location-1' },
        { assetId: 'asset-2', locationKey: 'location-2' },
      ],
    });
    expect(createRenameSelectionSession(ROOT_ID, [])).toBeNull();
  });

  it('opens history only for an actionable operation owned by the active root', () => {
    expect(
      createRenameHistorySession(ROOT_ID.toUpperCase(), operation())?.historyOperation?.availableAction,
    ).toBe('resume');
    expect(createRenameHistorySession(OTHER_ROOT_ID, operation())).toBeNull();
    expect(createRenameHistorySession(ROOT_ID, operation({ availableAction: null }))).toBeNull();
  });

  it('suppresses only the exact invalidated resume revision', () => {
    const invalidated = { rootId: ROOT_ID, operationId: OPERATION_ID, revision: 'revision-1' };
    expect(isInvalidatedRenameResume(operation(), invalidated)).toBe(true);
    expect(isInvalidatedRenameResume(operation({ revision: 'revision-2' }), invalidated)).toBe(false);
    expect(isInvalidatedRenameResume(operation({ availableAction: 'reviewRoot' }), invalidated)).toBe(false);
  });

  it('hides a session or history operation that belongs to another library', () => {
    const session = createRenameSelectionSession(ROOT_ID, [asset('asset-1', 'location-1')]);
    expect(visibleRenameSession(session, ROOT_ID)).toEqual(session);
    expect(visibleRenameSession(session, OTHER_ROOT_ID)).toBeNull();
    expect(visibleRenameOperation(operation(), ROOT_ID.toUpperCase())).toEqual(operation());
    expect(visibleRenameOperation(operation(), OTHER_ROOT_ID)).toBeNull();
  });
});
