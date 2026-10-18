import {
  BOARD_COMMANDS,
  BoardDocumentsPageSchema,
  BoardDocumentStatusSchema,
  BoardOperationPayloadSchema,
  BoardOperationResultSchema,
  BoardOperationRejectionSchema,
  BoardCheckpointBlockedSchema,
  type BoardRejectionReason,
  type BoardOperationPayload,
  BoardNoteReadSchema,
  BoardNoteSnapshotSchema,
  BoardNotePlacementSchema,
  ViewportBoardContextSchema,
  type BoardNoteRead,
  type ViewportBoardContext,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { Effect, Either, Schema } from 'effect';
import { isE2EMode } from '../e2e-mode';

export interface BoardDocumentAdapter {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
}
const rejectionMessages: Record<BoardRejectionReason, string> = {
  revision: 'Le moodboard a changé. Actualisez avant de réessayer cette action.',
  capacity:
    'Cet ajout dépasserait la capacité du moodboard : 100 000 éléments conservés, y compris ceux masqués par l’historique. Réduisez la sélection ou choisissez un autre moodboard.',
  sourceChanged: 'Les sources ont changé. Actualisez la sélection avant de l’ajouter.',
  sourceUnavailable: 'Une image de la sélection n’est plus disponible. Aucun ajout n’a été effectué.',
  invalidRequest: 'Cette action ne peut pas être enregistrée. Vérifiez la sélection et le document.',
  historyUnavailable: 'Cette action n’est plus disponible dans l’historique.',
  documentUnavailable: 'Ce moodboard n’est plus disponible.',
};
export class BoardCommandRejected extends Error {
  constructor(readonly reason: BoardRejectionReason) {
    super(rejectionMessages[reason]);
  }
}
export class BoardRevisionConflict extends BoardCommandRejected {
  constructor() {
    super('revision');
  }
}
export class BoardCheckpointBlocked extends Error {
  constructor(readonly checkpointId: string) {
    super('La sauvegarde de la vue doit être reprise avant cette action. Réessayez l’enregistrement.');
  }
}
function operationFailure(
  cause: unknown,
  request: BoardOperationPayload,
  priorOutcomeUncertain: boolean,
): Error {
  const blocked = decodeCheckpointBlockage(cause, request.boardId, request.operationId);
  if (blocked) return blocked;
  const decoded = Schema.decodeUnknownEither(BoardOperationRejectionSchema)(cause);
  if (
    !priorOutcomeUncertain &&
    Either.isRight(decoded) &&
    decoded.right.boardId.toLowerCase() === request.boardId.toLowerCase() &&
    decoded.right.operationId.toLowerCase() === request.operationId.toLowerCase()
  ) {
    return decoded.right.reason === 'revision'
      ? new BoardRevisionConflict()
      : new BoardCommandRejected(decoded.right.reason);
  }
  return new Error('L’enregistrement n’a pas pu être confirmé. Réessayez.', { cause });
}
export function decodeCheckpointBlockage(
  cause: unknown,
  boardId: string,
  operationId: string,
): BoardCheckpointBlocked | null {
  let value = cause;
  if (typeof value === 'string') {
    if (value.length > 1024) return null;
    try {
      value = JSON.parse(value) as unknown;
    } catch {
      return null;
    }
  }
  const blocked = Schema.decodeUnknownEither(BoardCheckpointBlockedSchema)(value);
  if (
    Either.isRight(blocked) &&
    blocked.right.boardId.toLowerCase() === boardId.toLowerCase() &&
    blocked.right.operationId.toLowerCase() === operationId.toLowerCase()
  )
    return new BoardCheckpointBlocked(blocked.right.checkpointId);
  return null;
}
let adapter: BoardDocumentAdapter | null = null;
export function boardDocumentsAvailable(): boolean {
  return (typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined) || adapter !== null;
}
export function installBoardDocumentE2EAdapter(value: BoardDocumentAdapter) {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('Document fixtures require an E2E build.');
  adapter = value;
}
function call<A, I>(
  command: string,
  args: Record<string, unknown>,
  schema: Schema.Schema<A, I>,
  failure: (cause: unknown) => Error = (cause) =>
    new Error('Le document n’a pas pu être chargé. Réessayez.', { cause }),
) {
  return Effect.tryPromise({
    try: () => {
      if (typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined)
        return invoke<unknown>(command, args);
      if (adapter) return adapter.invoke(command, args);
      return Promise.reject(new Error('Les moodboards nécessitent l’application native.'));
    },
    catch: failure,
  }).pipe(
    Effect.flatMap((value) =>
      Schema.decodeUnknown(schema)(value).pipe(
        Effect.mapError((cause) => new Error('La réponse du document est invalide. Réessayez.', { cause })),
      ),
    ),
  );
}
async function run<A, E>(effect: Effect.Effect<A, E>): Promise<A> {
  const result = await Effect.runPromise(Effect.either(effect));
  if (Either.isLeft(result)) throw result.left;
  return result.right;
}
export function listBoardDocuments(after: string | null = null) {
  return run(
    Schema.decodeUnknown(Schema.NullOr(Schema.UUID))(after).pipe(
      Effect.flatMap((id) =>
        call(BOARD_COMMANDS.list, { after: id, includeDeleted: false, limit: 100 }, BoardDocumentsPageSchema),
      ),
    ),
  );
}
export function readBoardDocument(boardId: string) {
  return run(
    Effect.gen(function* () {
      const id = yield* Schema.decodeUnknown(Schema.UUID)(boardId);
      const doc = yield* call(BOARD_COMMANDS.read, { boardId: id }, BoardDocumentStatusSchema);
      if (doc.boardId.toLowerCase() !== id.toLowerCase())
        return yield* Effect.fail(new Error('La réponse concerne un autre document.'));
      return doc;
    }),
  );
}
export function readBoardNote(input: BoardNoteRead) {
  return run(
    Effect.gen(function* () {
      const request = yield* Schema.decodeUnknown(BoardNoteReadSchema)(input);
      const note = yield* call('library_board_note_read', { ...request }, BoardNoteSnapshotSchema);
      if (
        note.boardId.toLowerCase() !== request.boardId.toLowerCase() ||
        note.nodeId.toLowerCase() !== request.nodeId.toLowerCase() ||
        note.revision !== request.revision
      )
        return yield* Effect.fail(new Error('La note a changé. Actualisez avant de la modifier.'));
      return note;
    }),
  );
}
export function readBoardNotePlacement(input: ViewportBoardContext) {
  return run(
    Effect.gen(function* () {
      const boardContext = yield* Schema.decodeUnknown(ViewportBoardContextSchema)(input);
      const placement = yield* call(
        'viewport_board_note_placement',
        { boardContext },
        BoardNotePlacementSchema,
      );
      if (
        placement.boardId.toLowerCase() !== boardContext.boardId.toLowerCase() ||
        placement.revision !== boardContext.revision
      )
        return yield* Effect.fail(new Error('La vue a changé. Rouvrez le formulaire pour placer la note.'));
      return placement;
    }),
  );
}
export async function leaveBoardDocument(boardId: string): Promise<void> {
  if (typeof window === 'undefined' || window.__TAURI_INTERNALS__ === undefined) return;
  await run(
    Schema.decodeUnknown(Schema.UUID)(boardId).pipe(
      Effect.flatMap((id) =>
        Effect.tryPromise({
          try: () => invoke('viewport_board_leave', { boardId: id }),
          catch: (cause) => new Error('La vue du moodboard n’a pas pu être enregistrée.', { cause }),
        }),
      ),
    ),
  );
}
export function retryBoardCheckpoint(checkpointId: string) {
  return run(
    Schema.decodeUnknown(Schema.UUID)(checkpointId).pipe(
      Effect.flatMap((id) =>
        call(
          'viewport_board_checkpoint_retry',
          { checkpointId: id },
          Schema.Null,
          (cause) => new Error('La sauvegarde de la vue n’a pas pu être reprise. Réessayez.', { cause }),
        ),
      ),
    ),
  );
}
export function applyBoardDocument(payload: BoardOperationPayload, priorOutcomeUncertain = false) {
  return run(
    Effect.gen(function* () {
      const request = yield* Schema.decodeUnknown(BoardOperationPayloadSchema)(payload).pipe(
        Effect.mapError(() =>
          priorOutcomeUncertain
            ? new Error('Le résultat initial ne peut pas être confirmé. Réessayez l’action conservée.')
            : new BoardCommandRejected('invalidRequest'),
        ),
      );
      const result = yield* call(
        BOARD_COMMANDS.apply,
        { payload: request, ...(priorOutcomeUncertain ? { priorOutcomeUncertain: true } : {}) },
        BoardOperationResultSchema,
        (cause) => operationFailure(cause, request, priorOutcomeUncertain),
      );
      if (
        result.boardId.toLowerCase() !== request.boardId.toLowerCase() ||
        result.operationId.toLowerCase() !== request.operationId.toLowerCase() ||
        result.revision < result.committedRevision
      )
        return yield* Effect.fail(new Error('La réponse ne correspond pas à cette opération.'));
      return result;
    }),
  );
}
