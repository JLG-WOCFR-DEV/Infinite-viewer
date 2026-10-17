import type { NoteTextNotice } from '@infinite-viewer/contracts';
import { useEffect, useState } from 'react';
import { readNoteTextNotice, subscribeNoteTextNotice } from '../services/note-text-service';

export function useNoteTextNotice(
  boardId: string | undefined,
  revision: number | undefined,
): NoteTextNotice['notice'] {
  const [snapshot, setSnapshot] = useState<NoteTextNotice | null>(null);
  useEffect(() => {
    if (!boardId || revision === undefined) return undefined;
    let disposed = false;
    let received = 0;
    let stop: (() => void) | undefined;
    void subscribeNoteTextNotice((notice) => {
      if (disposed || notice.boardId !== boardId || notice.revision !== revision) return;
      received += 1;
      setSnapshot(notice);
    })
      .then(async (unsubscribe) => {
        if (disposed) {
          unsubscribe();
          return;
        }
        stop = unsubscribe;
        const before = received;
        const initial = await readNoteTextNotice();
        if (!disposed && before === received) setSnapshot(initial);
      })
      .catch(() => {
        if (!disposed && received === 0) setSnapshot({ boardId, revision, notice: 'unavailable' });
      });
    return () => {
      disposed = true;
      stop?.();
    };
  }, [boardId, revision]);
  return snapshot && snapshot.boardId === boardId && snapshot.revision === revision
    ? snapshot.notice
    : 'clear';
}
