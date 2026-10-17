import type { BoardNoteSnapshot } from '@infinite-viewer/contracts';
import { useEffect, useState } from 'react';
import type { BoardWorkspaceSnapshot } from '../board-document-workspace';
import { readBoardNote } from '../services/board-document-service';

/** Selection reads are owned by a document revision and discarded after it changes. */
export function useSelectedBoardNote(snapshot: BoardWorkspaceSnapshot) {
  const doc = snapshot.active;
  const boardId = doc?.boardId ?? null;
  const revision = doc?.revision ?? null;
  const selectionCurrent = Boolean(
    doc && snapshot.selection?.boardId === doc.boardId && snapshot.selection.revision === doc.revision,
  );
  const nodeId =
    selectionCurrent && snapshot.selection?.selectedCount === 1 ? snapshot.selection.activeNodeId : null;
  const [loaded, setLoaded] = useState<{ key: string; note: BoardNoteSnapshot | null } | null>(null);
  const [readIntent, setReadIntent] = useState(0);
  const key = boardId && nodeId ? `${boardId}:${revision}:${nodeId}:${readIntent}` : null;
  useEffect(() => {
    if (!key || !boardId || revision === null || !nodeId) return undefined;
    let cancelled = false;
    void readBoardNote({ boardId, revision, nodeId }).then(
      (note) => {
        if (!cancelled) setLoaded({ key, note });
      },
      () => {
        if (!cancelled) setLoaded({ key, note: null });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [key, boardId, revision, nodeId]);
  return {
    selectionCurrent,
    note: loaded?.key === key ? loaded.note : null,
    readFailed: Boolean(key && loaded?.key === key && !loaded.note),
    reread: () => setReadIntent((value) => value + 1),
  };
}
