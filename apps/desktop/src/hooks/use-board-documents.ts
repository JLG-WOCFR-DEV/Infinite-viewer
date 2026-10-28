import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { BoardDocumentWorkspace } from '../board-document-workspace';
import { boardDocumentsAvailable } from '../services/board-document-service';
import {
  readBoardCameraPublication,
  subscribeBoardCameraPublication,
} from '../services/board-publication-service';
export function useBoardDocuments() {
  const [workspace] = useState(() => new BoardDocumentWorkspace());
  const snapshot = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot, workspace.getSnapshot);
  const boardId = snapshot.active?.boardId;
  const revision = snapshot.active?.revision;
  // Metadata and same-revision selection refreshes must not recreate a scene or its input runner.
  const context = useMemo(
    () => (boardId !== undefined && revision !== undefined ? { boardId, revision } : null),
    [boardId, revision],
  );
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
  return {
    workspace,
    snapshot: snapshot.closing ? { ...snapshot, busy: true } : snapshot,
    context,
    available,
  };
}
