import type { RenameOperationSummary } from '@infinite-viewer/contracts';
import { describe, expect, it } from 'vitest';

import type { RenameSession } from '../hooks/use-rename-session';
import { renameSessionKey } from './application-inspector-model';

const ROOT_ID = '00000000-0000-4000-8000-000000000001';

function operation(): RenameOperationSummary & { readonly availableAction: 'resume' } {
  return {
    operationId: '00000000-0000-4000-8000-000000000002',
    rootId: ROOT_ID,
    kind: 'forward',
    parentOperationId: null,
    state: 'prepared',
    entryCount: 2,
    revision: 'revision-1',
    createdAtMs: '1',
    updatedAtMs: '2',
    availableAction: 'resume',
  };
}

describe('renameSessionKey', () => {
  it('tracks an ordinary selection by its ordered location keys', () => {
    const session: RenameSession = {
      rootId: ROOT_ID,
      selections: [
        { assetId: 'asset-1', locationKey: 'location-1' },
        { assetId: 'asset-2', locationKey: 'location-2' },
      ],
    };
    expect(renameSessionKey(session)).toBe(`${ROOT_ID}:location-1|location-2`);
  });

  it('tracks a history session by operation instead of an empty selection', () => {
    const session: RenameSession = { rootId: ROOT_ID, selections: [], historyOperation: operation() };
    expect(renameSessionKey(session)).toBe(`${ROOT_ID}:00000000-0000-4000-8000-000000000002`);
  });
});
