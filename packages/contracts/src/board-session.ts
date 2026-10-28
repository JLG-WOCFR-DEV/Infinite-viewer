import { Schema } from 'effect';
import { BoardDocumentStatusSchema } from './board-document';
import { ViewportBoardSelectionResultSchema } from './viewport';

const Id = Schema.UUID.pipe(Schema.filter((id) => id !== '00000000-0000-0000-0000-000000000000'));
export const SessionSequenceSchema = Schema.String.pipe(
  Schema.pattern(/^(0|[1-9][0-9]{0,19})$/),
  Schema.filter((value) => BigInt(value) <= 18_446_744_073_709_551_615n),
);
export const BoardSessionTargetSchema = Schema.Struct({
  checkpointId: Id,
  boardId: Id,
  installationId: Id,
});
export const BoardSessionActionSchema = Schema.Struct({
  kind: Schema.Literal('retry', 'recover'),
  target: BoardSessionTargetSchema,
});
export const BoardSessionConfirmationSchema = Schema.Struct({
  target: BoardSessionTargetSchema,
  capturedSequence: SessionSequenceSchema,
});
export const BoardSessionActionFailureSchema = Schema.Literal(
  'invalid',
  'busy',
  'stale',
  'recoveryRequired',
  'unconfirmed',
  'unavailable',
);
const Phase = Schema.Literal(
  'idle',
  'preparing',
  'preparationFailed',
  'saving',
  'unconfirmed',
  'rejected',
  'confirmed',
  'abandoned',
);
const Failure = Schema.Struct({
  kind: Schema.Literal('rejected', 'preparationFailed'),
  checkpointId: Id,
  boardId: Schema.NullOr(Id),
  installationId: Schema.NullOr(Id),
  reason: Schema.String.pipe(Schema.pattern(/^[a-zA-Z][a-zA-Z0-9]{0,63}$/)),
});
const Status = Schema.Struct({
  sequence: SessionSequenceSchema,
  current: Schema.NullOr(Schema.Struct({ boardId: Id, installationId: Id, modified: Schema.Boolean })),
  state: Schema.Literal('idle', 'modified', 'saving', 'unconfirmed', 'recoveryRequired', 'saved'),
  attempt: Schema.Struct({ phase: Phase, target: Schema.NullOr(BoardSessionTargetSchema) }),
  failure: Schema.NullOr(Failure),
  action: Schema.NullOr(BoardSessionActionSchema),
});
const sameId = (a: string | null, b: string) => a?.toLowerCase() === b.toLowerCase();
export function sameSessionTarget(a: BoardSessionTarget, b: BoardSessionTarget): boolean {
  return (
    sameId(a.checkpointId, b.checkpointId) &&
    sameId(a.boardId, b.boardId) &&
    sameId(a.installationId, b.installationId)
  );
}
function coherentAction(status: typeof Status.Type): boolean {
  const { action, attempt, current, failure, state } = status;
  if (!action) return true;
  if (action.kind === 'retry')
    return (
      state === 'unconfirmed' && attempt.target !== null && sameSessionTarget(attempt.target, action.target)
    );
  return (
    state === 'recoveryRequired' &&
    current !== null &&
    failure !== null &&
    sameId(current.boardId, action.target.boardId) &&
    sameId(current.installationId, action.target.installationId) &&
    sameId(failure.checkpointId, action.target.checkpointId) &&
    sameId(failure.boardId, action.target.boardId) &&
    sameId(failure.installationId, action.target.installationId)
  );
}
export const BoardSessionStatusSchema = Status.pipe(
  Schema.filter((status) => {
    const { attempt, failure, current } = status;
    const expected =
      attempt.phase === 'preparing' || attempt.phase === 'saving'
        ? 'saving'
        : attempt.phase === 'unconfirmed'
          ? 'unconfirmed'
          : failure
            ? 'recoveryRequired'
            : current
              ? current.modified
                ? 'modified'
                : 'saved'
              : 'idle';
    return status.state === expected && coherentAction(status);
  }),
);
export type BoardSessionTarget = typeof BoardSessionTargetSchema.Type;
export type BoardSessionAction = typeof BoardSessionActionSchema.Type;
export type BoardSessionConfirmation = typeof BoardSessionConfirmationSchema.Type;
export type BoardSessionActionFailure = typeof BoardSessionActionFailureSchema.Type;
export type BoardSessionStatus = typeof BoardSessionStatusSchema.Type;
export const BoardSessionIdentitySchema = Schema.Struct({ boardId: Id, installationId: Id });
export type BoardSessionIdentity = typeof BoardSessionIdentitySchema.Type;
export function sameSessionInstallation(
  a: BoardSessionIdentity | null,
  b: BoardSessionIdentity | null,
): boolean {
  return a === null || b === null
    ? a === b
    : sameId(a.boardId, b.boardId) && sameId(a.installationId, b.installationId);
}
export const BoardSessionRefreshSchema = Schema.Struct({
  identity: BoardSessionIdentitySchema,
  status: BoardSessionStatusSchema,
  document: BoardDocumentStatusSchema,
  selection: ViewportBoardSelectionResultSchema,
}).pipe(
  Schema.filter(
    ({ identity, status, document, selection }) =>
      sameSessionInstallation(identity, status.current) &&
      sameId(identity.boardId, document.boardId) &&
      sameId(identity.boardId, selection.boardId) &&
      !document.deleted &&
      document.revision === selection.revision,
  ),
);
export type BoardSessionRefresh = typeof BoardSessionRefreshSchema.Type;
export const BOARD_SESSION_EVENT = 'viewport://board-session-status';
export const BOARD_SESSION_COMMANDS = {
  read: 'viewport_board_session_status',
  action: 'viewport_board_session_action',
  refresh: 'viewport_board_session_refresh',
} as const;
