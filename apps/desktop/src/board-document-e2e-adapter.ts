import {
  BOARD_COMMANDS,
  BoardDocumentStatusSchema,
  BoardOperationPayloadSchema,
  BoardSizePayloadSchema,
  BoardNoteReadSchema,
  ViewportBoardContextSchema,
  type BoardDocumentStatus,
  type BoardOperationResult,
  type BoardOperationPayload,
} from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { installBoardDocumentE2EAdapter } from './services/board-document-service';
import { installBoardSelectionE2EAdapter } from './services/viewport-service';
import { installBoardSizeE2EAdapter } from './services/board-size-service';
import { installBoardGestureFixture } from './board-gesture-e2e-adapter';
import { createBoardSessionFixture } from './board-session-e2e-adapter';
interface FixtureSnapshot {
  count: number;
  name: string;
  notes: Array<[string, string]>;
}
export function installBoardDocumentFixture() {
  let rows: BoardDocumentStatus[] = [];
  let lastRequest: BoardOperationPayload | null = null;
  const histories = new Map<string, { undo: FixtureSnapshot[]; redo: FixtureSnapshot[] }>();
  const notes = new Map<string, Map<string, string>>();
  let noteOutcome: 'revision' | 'lostReply' | null = null;
  let checkpointOutcome: 'resume' | 'revision' | null = null;
  let checkpointId = crypto.randomUUID();
  let checkpointReleased = false;
  const checkpointRequests: unknown[] = [];
  const capture = (doc: BoardDocumentStatus): FixtureSnapshot => ({
    count: doc.nodeCount,
    name: doc.name,
    notes: [...(notes.get(doc.boardId) ?? new Map<string, string>())],
  });
  const receipts = new Map<string, BoardOperationResult>();
  let fail = false;
  const selections = new Map<string, number>();
  const session = createBoardSessionFixture(
    () => rows,
    (id) => selections.get(id) ?? 0,
    (id, count) => selections.set(id, count),
  );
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
    return {
      boardId: doc.boardId,
      revision: doc.revision,
      selectedCount: count,
      activeNodeId: count === 1 ? (notes.get(doc.boardId)?.keys().next().value ?? null) : null,
    };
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
      history.undo.push(capture(doc));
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
      if (command === 'viewport_board_checkpoint_retry') {
        if (!checkpointOutcome || args['checkpointId'] !== checkpointId)
          throw new Error('Wrong fixture checkpoint owner');
        checkpointRequests.push({ checkpointId });
        checkpointReleased = true;
        return null;
      }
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
      if (command === 'library_board_note_read') {
        const request = Schema.decodeUnknownSync(BoardNoteReadSchema)(args);
        const doc = rows.find((row) => row.boardId === request.boardId && row.revision === request.revision);
        if (!doc) throw new Error('Fixture note revision changed');
        return { ...request, text: notes.get(doc.boardId)?.get(request.nodeId) ?? null };
      }
      if (command === 'viewport_board_note_placement') {
        const context = Schema.decodeUnknownSync(ViewportBoardContextSchema)(args['boardContext']);
        if (!rows.some((row) => row.boardId === context.boardId && row.revision === context.revision))
          throw new Error('Fixture placement revision changed');
        // Owned synthetic placement; browser evidence does not qualify the native camera.
        return {
          ...context,
          transform: { rect: { x: -160, y: -110, width: 320, height: 220 }, rotation_degrees: 0, crop: null },
        };
      }
      const payload = Schema.decodeUnknownSync(BoardOperationPayloadSchema)(args['payload']);
      lastRequest = payload;
      if (checkpointOutcome) {
        checkpointRequests.push(structuredClone(args));
        if (!checkpointReleased)
          throw {
            kind: 'checkpointBlocked',
            boardId: payload.boardId,
            operationId: payload.operationId,
            checkpointId,
          };
        const refused = checkpointOutcome === 'revision';
        checkpointOutcome = null;
        if (refused)
          throw {
            kind: 'rejected',
            boardId: payload.boardId,
            operationId: payload.operationId,
            reason: 'revision',
          };
      }
      if (receipts.has(payload.operationId)) return { ...receipts.get(payload.operationId)!, replayed: true };
      const operation = payload.command;
      const editingNote = typeof operation === 'object' && 'EditNodes' in operation;
      let doc = rows.find((row) => row.boardId === payload.boardId);
      const reject = (reason: 'revision' | 'invalidRequest') => ({
        kind: 'rejected',
        boardId: payload.boardId,
        operationId: payload.operationId,
        reason,
      });
      if (editingNote && noteOutcome === 'revision' && doc) {
        noteOutcome = null;
        rows = rows.map((row) =>
          row.boardId === doc?.boardId ? { ...row, revision: row.revision + 1 } : row,
        );
        throw reject('revision');
      }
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
        if (!doc || doc.revision !== payload.expectedRevision) throw reject('revision');
        const history = histories.get(doc.boardId) ?? { undo: [], redo: [] };
        let count = doc.nodeCount;
        let name = doc.name;
        let currentNotes = new Map(notes.get(doc.boardId));
        if (editingNote) {
          const mutation = operation.EditNodes.mutations[0];
          if ('AddNote' in mutation) {
            if (currentNotes.has(mutation.AddNote.id)) throw reject('invalidRequest');
            currentNotes.set(mutation.AddNote.id, mutation.AddNote.text);
            count += 1;
          } else {
            if (!currentNotes.has(mutation.SetNote.id)) throw reject('invalidRequest');
            currentNotes.set(mutation.SetNote.id, mutation.SetNote.text);
          }
        }
        if (operation === 'Undo') {
          const prior = history.undo.pop();
          if (prior) {
            history.redo.push(capture(doc));
            count = prior.count;
            name = prior.name;
            currentNotes = new Map(prior.notes);
          }
        } else if (operation === 'Redo') {
          const next = history.redo.pop();
          if (next) {
            history.undo.push(capture(doc));
            count = next.count;
            name = next.name;
            currentNotes = new Map(next.notes);
          }
        } else {
          history.undo.push(capture(doc));
          history.redo.length = 0;
          if ('AppendAssets' in operation) count += operation.AppendAssets.assets.length;
          if ('AppendSourceSelection' in operation) {
            const source = operation.AppendSourceSelection.source;
            count += source.kind === 'library' ? source.locationIds.length : source.itemIds.length;
          }
        }
        notes.set(doc.boardId, currentNotes);
        histories.set(doc.boardId, history);
        doc = {
          ...doc,
          revision: doc.revision + 1,
          nodeCount: count,
          name,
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
      if (editingNote && noteOutcome === 'lostReply') {
        noteOutcome = null;
        throw new Error('Owned fixture lost the committed note reply');
      }
      return result;
    },
  });
  return {
    setSessionStatus: session.setStatus,
    getSessionRequests: session.readRequests,
    finishSession: session.finish,
    setCheckpointOutcome: (outcome: 'resume' | 'revision' | null) => {
      checkpointOutcome = outcome;
      checkpointId = crypto.randomUUID();
      checkpointReleased = false;
      checkpointRequests.length = 0;
    },
    readCheckpointRequests: () => structuredClone(checkpointRequests),
    setGestureAnswer: gesture.setAnswer,
    readGestureRequests: gesture.readRequests,
    readRequest: () => structuredClone(lastRequest),
    setNoteOutcome: (outcome: 'revision' | 'lostReply' | null) => {
      noteOutcome = outcome;
    },
    readNotes: (boardId: string) => [...(notes.get(boardId) ?? new Map<string, string>())],
    setDocuments: (documents: unknown, failure = false) => {
      rows = [...Schema.decodeUnknownSync(Schema.Array(BoardDocumentStatusSchema))(documents)];
      fail = failure;
      histories.clear();
      notes.clear();
      noteOutcome = null;
      checkpointOutcome = null;
      checkpointRequests.length = 0;
      receipts.clear();
      selections.clear();
      gesture.setAnswer(null);
      lastRequest = null;
    },
  };
}
