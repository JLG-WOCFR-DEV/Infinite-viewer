import { useEffect, useState, useSyncExternalStore } from 'react';
import type { BoardDocumentWorkspace } from '../board-document-workspace';
import { ApplicationCloseWorkspace } from '../application-close-workspace';
import { applicationCloseAvailable } from '../services/application-close-service';

export function useApplicationClose(boards: BoardDocumentWorkspace) {
  const [workspace] = useState(() => new ApplicationCloseWorkspace(boards));
  const snapshot = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot, workspace.getSnapshot);
  useEffect(() => (applicationCloseAvailable() ? workspace.connect() : undefined), [workspace]);
  return { workspace, snapshot };
}
