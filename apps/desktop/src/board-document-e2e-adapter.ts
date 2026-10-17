import {
  BOARD_COMMANDS,
  BoardDocumentStatusSchema,
  BoardOperationPayloadSchema,
  BoardSizePayloadSchema,
  type BoardDocumentStatus,
  type BoardOperationResult,
  type BoardOperationPayload,
} from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { installBoardDocumentE2EAdapter } from './services/board-document-service';
import { installBoardSelectionE2EAdapter } from './services/viewport-service';
import { installBoardSizeE2EAdapter } from './services/board-size-service';
import { installBoardGestureFixture } from './board-gesture-e2e-adapter';
export function installBoardDocumentFixture() {
  let rows: BoardDocumentStatus[] = [];
  let lastRequest: BoardOperationPayload | null = null;
  const histories = new Map<string, { undo: number[]; redo: number[] }>();
  const receipts = new Map<string, BoardOperationResult>();
  let fail = false;
  const selections = new Map<string, number>();
  const gesture = installBoardGestureFixture(
    () => rows,
    (id, count) => selections.set(id, count),
  );
  installBoardSelectionE2EAdapter(async (payload) => {
    const doc = rows.find((row) => row.boardId === payload.boardContext.boardId);
    if (!doc || doc.revision !== payload.boardContext.revision)
      throw new Error('Fixture selection scope mismatch');
    const previous = selections.get(doc.boardId) ?? 0;
    const count =
      payload.action.type === 'all' ? doc.nodeCount : payload.action.type === 'clear' ? 0 : previous;
    selections.set(doc.boardId, count);
    return { boardId: doc.boardId, revision: doc.revision, selectedCount: count, activeNodeId: null };
  });
  installBoardSizeE2EAdapter({
    invoke: async (command, args) => {
      if (command === 'viewport_board_gesture') return { active: false, document: null };
      if (command === 'viewport_board_gesture_context') {
        const context = args['boardContext'];
        if (!context || typeof context !== 'object') throw new Error('Missing fixture scope');
        const row = rows.find(
          (doc) =>
            doc.boardId === Reflect.get(context, 'boardId') &&
            doc.revision === Reflect.get(context, 'revision'),
        );
        if (!row) throw new Error('Fixture size scope mismatch');
        return { boardId: row.boardId, revision: row.revision, scopeGeneration: 1 };
      }
      const payload = Schema.decodeUnknownSync(BoardSizePayloadSchema)(args['payload']);
      if (receipts.has(payload.interactionId))
        return {
          active: false,
          document: receipts.get(payload.interactionId)!,
          selection: {
            boardId: payload.context.boardId,
            revision: receipts.get(payload.interactionId)!.revision,
            selectedCount: selections.get(payload.context.boardId) ?? 0,
            activeNodeId: null,
          },
        };
      const doc = rows.find(
        (row) => row.boardId === payload.context.boardId && row.revision === payload.context.revision,
      );
      if (!doc || !selections.get(doc.boardId) || fail) throw new Error('Fixture size request refused');
      const history = histories.get(doc.boardId) ?? { undo: [], redo: [] };
      history.undo.push(doc.nodeCount);
      history.redo.length = 0;
      histories.set(doc.boardId, history);
      const result = {
        ...doc,
        revision: doc.revision + 1,
        undoCount: history.undo.length,
        redoCount: 0,
        operationId: payload.interactionId,
        committedRevision: doc.revision + 1,
        replayed: false,
      };
      rows = [result, ...rows.filter((row) => row.boardId !== doc.boardId)];
      receipts.set(payload.interactionId, result);
      return {
        active: false,
        document: result,
        selection: {
          boardId: result.boardId,
          revision: result.revision,
          selectedCount: selections.get(result.boardId) ?? 0,
          activeNodeId: null,
        },
      };
    },
  });
  installBoardDocumentE2EAdapter({
    invoke: async (command, args) => {
      if (fail) throw new Error('Owned document fixture refused this request');
      if (command === BOARD_COMMANDS.list) {
        const after = typeof args['after'] === 'string' ? args['after'] : null;
        const sorted = rows.toSorted((a, b) => a.boardId.localeCompare(b.boardId));
        const remaining = sorted.filter((row) => !after || row.boardId > after);
        const documents = remaining.slice(0, 100);
        return { documents, nextAfterId: remaining.length > 100 ? documents.at(-1)!.boardId : null };
      }
      if (command === BOARD_COMMANDS.read) {
        const row = rows.find((doc) => doc.boardId === args['boardId']);
        if (!row) throw new Error('Missing fixture document');
        return row;
      }
      const payload = Schema.decodeUnknownSync(BoardOperationPayloadSchema)(args['payload']);
      lastRequest = payload;
      if (receipts.has(payload.operationId)) return { ...receipts.get(payload.operationId)!, replayed: true };
      const operation = payload.command;
      // This fixture owns document counters only, not node contents. Until the
      // note editor has its own fixture, never acknowledge a note it did not save.
      if (typeof operation === 'object' && 'EditNodes' in operation)
        throw {
          kind: 'rejected',
          boardId: payload.boardId,
          operationId: payload.operationId,
          reason: 'invalidRequest',
        };
      let doc = rows.find((row) => row.boardId === payload.boardId);
      if (typeof operation === 'object' && 'CreateDocument' in operation) {
        if (doc || payload.expectedRevision !== 0) throw new Error('Fixture conflict');
        doc = {
          boardId: payload.boardId,
          name: operation.CreateDocument.name,
          revision: 0,
          deleted: false,
          undoCount: 0,
          redoCount: 0,
          nodeCount: 0,
        };
      } else {
        if (!doc || doc.revision !== payload.expectedRevision) throw new Error('Fixture conflict');
        const history = histories.get(doc.boardId) ?? { undo: [], redo: [] };
        let count = doc.nodeCount;
        if (operation === 'Undo') {
          history.redo.push(count);
          count = history.undo.pop() ?? count;
        } else if (operation === 'Redo') {
          history.undo.push(count);
          count = history.redo.pop() ?? count;
        } else {
          history.undo.push(count);
          history.redo.length = 0;
          if ('AppendAssets' in operation) count += operation.AppendAssets.assets.length;
          if ('AppendSourceSelection' in operation) {
            const source = operation.AppendSourceSelection.source;
            count += source.kind === 'library' ? source.locationIds.length : source.itemIds.length;
          }
        }
        histories.set(doc.boardId, history);
        doc = {
          ...doc,
          revision: doc.revision + 1,
          nodeCount: count,
          undoCount: history.undo.length,
          redoCount: history.redo.length,
          ...(typeof operation === 'object' && 'Rename' in operation ? { name: operation.Rename.name } : {}),
        };
      }
      rows = [doc, ...rows.filter((row) => row.boardId !== doc.boardId)];
      const result = {
        ...doc,
        operationId: payload.operationId,
        committedRevision: doc.revision,
        replayed: false,
      };
      receipts.set(payload.operationId, result);
      return result;
    },
  });
  return {
    setGestureAnswer: gesture.setAnswer,
    readGestureRequests: gesture.readRequests,
    readRequest: () => structuredClone(lastRequest),
    setDocuments: (documents: unknown, failure = false) => {
      rows = [...Schema.decodeUnknownSync(Schema.Array(BoardDocumentStatusSchema))(documents)];
      fail = failure;
      histories.clear();
      receipts.clear();
      selections.clear();
      gesture.setAnswer(null);
      lastRequest = null;
    },
  };
}
