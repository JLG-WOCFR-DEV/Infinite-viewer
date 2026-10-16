import {
  SOURCE_QUERY_RENAME_MUTATION_COMMANDS,
  SourceQueryRenamePreviewRequestSchema,
  SourceQueryRenamePreviewResultSchema,
  SourceQueryRenameUndoPreviewRequestSchema,
  SourceQueryRenameExecuteRequestSchema,
  SourceQueryRenameMutationResultSchema,
  SourceQueryRenameResumePrepareRequestSchema,
  SourceQueryRenameResumePrepareResultSchema,
  SourceQueryRenameResumeExecuteRequestSchema,
  type SourceQueryRenamePreviewRequest,
  type SourceQueryRenameUndoPreviewRequest,
  type SourceQueryRenameExecuteRequest,
  type SourceQueryRenameResumePrepareRequest,
  type SourceQueryRenameResumeExecuteRequest,
} from '@infinite-viewer/contracts';
import { invokeSourceQueryCommand } from './source-query-service';
import { Data, Effect, Option, Schema } from 'effect';

const ErrorCode = Schema.Literal(
  'invalidRequest',
  'stalePreview',
  'expiredPreview',
  'staleResume',
  'resumeUnavailable',
  'undoUnavailable',
  'undoConflict',
  'manualAttention',
  'indeterminate',
  'unavailable',
);
const NativeError = Schema.Struct({ code: ErrorCode, message: Schema.String });
type ErrorCode = typeof ErrorCode.Type;
const strict = { onExcessProperty: 'error' } as const;

export class SourceQueryRenameMutationError extends Data.TaggedError('SourceQueryRenameMutationError')<{
  readonly code: ErrorCode;
  readonly message: string;
  readonly cause?: unknown;
}> {}

function failure(code: ErrorCode, cause: unknown) {
  return new SourceQueryRenameMutationError({
    code,
    message:
      code === 'invalidRequest'
        ? 'La demande de renommage multi-sources est invalide.'
        : 'Le renommage multi-sources n’a pas pu aboutir.',
    cause,
  });
}
function nativeFailure(cause: unknown) {
  const parsed = Schema.decodeUnknownOption(NativeError, strict)(cause);
  return Option.isSome(parsed)
    ? new SourceQueryRenameMutationError({ ...parsed.value, cause })
    : failure('indeterminate', cause);
}
const sameId = (first: string, second: string) => first.toLowerCase() === second.toLowerCase();

/** No automatic mutation retry: a caller must use the same frozen confirmation or an explicit resume token. */
export function createSourceQueryRenameMutator(
  invokeCommand: (command: string, payload: unknown) => Promise<unknown>,
) {
  const exchange = <A, I, B, J>(
    command: string,
    payload: unknown,
    requestSchema: Schema.Schema<A, I>,
    responseSchema: Schema.Schema<B, J>,
    accepts: (request: A, response: B) => boolean,
  ) =>
    Effect.gen(function* () {
      const request = yield* Schema.decodeUnknown(
        requestSchema,
        strict,
      )(payload).pipe(Effect.mapError((cause) => failure('invalidRequest', cause)));
      const value = yield* Effect.tryPromise({
        try: () => invokeCommand(command, request),
        catch: nativeFailure,
      });
      const response = yield* Schema.decodeUnknown(
        responseSchema,
        strict,
      )(value).pipe(Effect.mapError((cause) => failure('indeterminate', cause)));
      if (!accepts(request, response))
        return yield* Effect.fail(failure('indeterminate', 'foreign mutation response'));
      return response;
    });
  return {
    preview: (payload: SourceQueryRenamePreviewRequest) =>
      exchange(
        SOURCE_QUERY_RENAME_MUTATION_COMMANDS.preview,
        payload,
        SourceQueryRenamePreviewRequestSchema,
        SourceQueryRenamePreviewResultSchema,
        (request, result) =>
          sameId(request.queryId, result.queryId) &&
          request.expectedRevision === result.expectedRevision &&
          result.entryCount <= request.itemIds.length,
      ),
    undoPreview: (payload: SourceQueryRenameUndoPreviewRequest) =>
      exchange(
        SOURCE_QUERY_RENAME_MUTATION_COMMANDS.undoPreview,
        payload,
        SourceQueryRenameUndoPreviewRequestSchema,
        SourceQueryRenamePreviewResultSchema,
        (request, result) =>
          sameId(request.queryId, result.queryId) &&
          request.expectedRevision === result.expectedRevision &&
          !sameId(request.completedOperationId, result.operationId),
      ),
    execute: (payload: SourceQueryRenameExecuteRequest) =>
      exchange(
        SOURCE_QUERY_RENAME_MUTATION_COMMANDS.execute,
        payload,
        SourceQueryRenameExecuteRequestSchema,
        SourceQueryRenameMutationResultSchema,
        (request, result) =>
          sameId(request.queryId, result.queryId) && sameId(request.operationId, result.operationId),
      ),
    prepareResume: (payload: SourceQueryRenameResumePrepareRequest) =>
      exchange(
        SOURCE_QUERY_RENAME_MUTATION_COMMANDS.prepareResume,
        payload,
        SourceQueryRenameResumePrepareRequestSchema,
        SourceQueryRenameResumePrepareResultSchema,
        (request, result) =>
          sameId(request.queryId, result.queryId) &&
          sameId(request.operationId, result.operationId) &&
          request.revision === result.revision,
      ),
    resume: (payload: SourceQueryRenameResumeExecuteRequest) =>
      exchange(
        SOURCE_QUERY_RENAME_MUTATION_COMMANDS.resume,
        payload,
        SourceQueryRenameResumeExecuteRequestSchema,
        SourceQueryRenameMutationResultSchema,
        (request, result) =>
          sameId(request.queryId, result.queryId) &&
          sameId(request.operationId, result.operationId) &&
          BigInt(result.revision) >= BigInt(request.revision),
      ),
  };
}

export const sourceQueryRenameMutator = createSourceQueryRenameMutator((command, payload) =>
  invokeSourceQueryCommand(command, { payload }),
);
