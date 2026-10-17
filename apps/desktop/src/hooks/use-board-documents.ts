import { useEffect, useState, useSyncExternalStore } from 'react';
import { BoardDocumentWorkspace } from '../board-document-workspace';
import { boardDocumentsAvailable } from '../services/board-document-service';
import {
  readBoardCameraPublication,
  subscribeBoardCameraPublication,
} from '../services/board-publication-service';
export function useBoardDocuments() {
  const [workspace] = useState(() => new BoardDocumentWorkspace());
  const snapshot = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot, workspace.getSnapshot);
  const available = boardDocumentsAvailable();
  useEffect(() => {
    if (available) void workspace.refresh();
  }, [workspace, available]);
  useEffect(() => {
    if (!available) return undefined;
    let disposed = false;
    let received = 0;
    let stop: (() => void) | undefined;
    const receive = (notice: Parameters<typeof workspace.acceptCameraPublication>[0]) => {
      if (!disposed) {
        received += 1;
        workspace.acceptCameraPublication(notice);
      }
    };
    void subscribeBoardCameraPublication(receive)
      .then(async (unsubscribe) => {
        if (disposed) {
          unsubscribe();
          return;
        }
        stop = unsubscribe;
        const latest = await readBoardCameraPublication();
        if (latest) receive(latest);
      })
      .catch(() => {
        if (!disposed && received === 0) workspace.reportPublicationError();
      });
    return () => {
      disposed = true;
      stop?.();
    };
  }, [workspace, available]);
  return { workspace, snapshot: snapshot.closing ? { ...snapshot, busy: true } : snapshot, available };
}
