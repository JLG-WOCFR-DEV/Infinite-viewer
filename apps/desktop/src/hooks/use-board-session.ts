import { useEffect, useState, useSyncExternalStore } from 'react';
import type { BoardDocumentWorkspace } from '../board-document-workspace';
import { BoardSessionWorkspace } from '../board-session-workspace';
import { boardSessionAvailable } from '../services/board-session-service';

export function useBoardSession(boards: BoardDocumentWorkspace) {
  const [workspace] = useState(() => new BoardSessionWorkspace(boards));
  const snapshot = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot, workspace.getSnapshot);
  const available = boardSessionAvailable();
  useEffect(() => (available ? workspace.connect() : undefined), [workspace, available]);
  const attention =
    available &&
    Boolean(
      snapshot.error ||
      snapshot.selectionError ||
      snapshot.status?.failure ||
      snapshot.status?.state === 'unconfirmed',
    );
  return { workspace, snapshot, available, attention };
}
