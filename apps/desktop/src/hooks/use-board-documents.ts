import { useEffect, useState, useSyncExternalStore } from 'react';
import { BoardDocumentWorkspace } from '../board-document-workspace';
import { boardDocumentsAvailable } from '../services/board-document-service';
export function useBoardDocuments() {
  const [workspace] = useState(() => new BoardDocumentWorkspace());
  const snapshot = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot, workspace.getSnapshot);
  const available = boardDocumentsAvailable();
  useEffect(() => {
    if (available) void workspace.refresh();
  }, [workspace, available]);
  return { workspace, snapshot, available };
}
