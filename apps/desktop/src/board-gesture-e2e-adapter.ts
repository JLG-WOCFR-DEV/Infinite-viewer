import { Schema } from 'effect';
import {
  BoardGesturePayloadSchema,
  type BoardDocumentStatus,
  type BoardGesturePayload,
} from '@infinite-viewer/contracts';
import { installBoardGestureE2EAdapter } from './services/board-gesture-service';

/** Browser transport fixture only: an explicit response, never a replacement selection algorithm. */
export function installBoardGestureFixture(
  documents: () => ReadonlyArray<BoardDocumentStatus>,
  accept: (id: string, count: number) => void,
) {
  let answer: number | null = null;
  const requests: BoardGesturePayload[] = [];
  installBoardGestureE2EAdapter(async (command, args) => {
    if (command === 'viewport_board_gesture_context') {
      const context = args['boardContext'];
      if (!context || typeof context !== 'object') throw new Error('Missing gesture fixture scope');
      const doc = documents().find(
        (row) =>
          row.boardId === Reflect.get(context, 'boardId') &&
          row.revision === Reflect.get(context, 'revision'),
      );
      if (!doc) throw new Error('Stale gesture fixture scope');
      return { boardId: doc.boardId, revision: doc.revision, scopeGeneration: 1 };
    }
    const payload = Schema.decodeUnknownSync(BoardGesturePayloadSchema)(args['payload']);
    requests.push(payload);
    if (requests.length > 64) requests.shift();
    if (payload.action.type !== 'end' || answer === null)
      return { active: payload.action.type === 'update', document: null };
    const doc = documents().find(
      (row) => row.boardId === payload.context.boardId && row.revision === payload.context.revision,
    );
    if (!doc || answer > doc.nodeCount) throw new Error('Invalid fixture answer');
    accept(doc.boardId, answer);
    return {
      active: false,
      document: null,
      selection: { boardId: doc.boardId, revision: doc.revision, selectedCount: answer, activeNodeId: null },
    };
  });
  return {
    setAnswer: (count: number | null) => {
      if (count !== null && (!Number.isSafeInteger(count) || count < 0))
        throw new Error('Invalid selection count');
      answer = count;
      requests.length = 0;
    },
    readRequests: () => structuredClone(requests),
  };
}
