import {
  SOURCE_QUERY_RENAME_COMMANDS,
  SourceQueryRenameOperationsListRequestSchema,
  SourceQueryRenameOperationsPageSchema,
  SourceQueryRenameOperationStatusRequestSchema,
  SourceQueryRenameOperationStatusResultSchema,
  SourceQueryRenameOperationReportResultSchema,
} from '@infinite-viewer/contracts';
import type {
  SourceQueryRenameOperationsListRequest,
  SourceQueryRenameOperationStatusRequest,
} from '@infinite-viewer/contracts';
import { invokeSourceQueryCommand } from './source-query-service';
import { Data, Effect, Schema } from 'effect';

export class SourceQueryRenameReadError extends Data.TaggedError('SourceQueryRenameReadError')<{
  readonly code: 'invalidRequest' | 'unavailable';
  readonly message: string;
  readonly cause?: unknown;
}> {}
const options = { onExcessProperty: 'error' } as const;
const invalid = (cause: unknown) =>
  new SourceQueryRenameReadError({
    code: 'invalidRequest',
    message: 'La demande d’historique multi-sources est invalide.',
    cause,
  });
const unavailable = (cause: unknown) =>
  new SourceQueryRenameReadError({
    code: 'unavailable',
    message: 'L’historique multi-sources n’a pas pu être chargé.',
    cause,
  });
const sameId = (first: string, second: string) => first.toLowerCase() === second.toLowerCase();

/** Injectable I/O boundary; every response is decoded and bound to the requested owner. */
export function createSourceQueryRenameReader(
  invokeCommand: (command: string, payload: unknown) => Promise<unknown>,
) {
  const read = (command: string, payload: unknown) =>
    Effect.tryPromise({ try: () => invokeCommand(command, payload), catch: unavailable });
  return {
    listOperations: (payload: SourceQueryRenameOperationsListRequest) =>
      Effect.gen(function* () {
        const request = yield* Schema.decodeUnknown(
          SourceQueryRenameOperationsListRequestSchema,
          options,
        )(payload).pipe(Effect.mapError(invalid));
        const value = yield* read(SOURCE_QUERY_RENAME_COMMANDS.operationsList, request);
        const page = yield* Schema.decodeUnknown(
          SourceQueryRenameOperationsPageSchema,
          options,
        )(value).pipe(Effect.mapError(unavailable));
        if (!sameId(page.queryId, request.queryId))
          return yield* Effect.fail(unavailable('foreign query response'));
        return page;
      }),
    operationStatus: (payload: SourceQueryRenameOperationStatusRequest) =>
      Effect.gen(function* () {
        const request = yield* Schema.decodeUnknown(
          SourceQueryRenameOperationStatusRequestSchema,
          options,
        )(payload).pipe(Effect.mapError(invalid));
        const value = yield* read(SOURCE_QUERY_RENAME_COMMANDS.operationStatus, request);
        const status = yield* Schema.decodeUnknown(
          SourceQueryRenameOperationStatusResultSchema,
          options,
        )(value).pipe(Effect.mapError(unavailable));
        if (
          status !== null &&
          (!sameId(status.queryId, request.queryId) || !sameId(status.operationId, request.operationId))
        )
          return yield* Effect.fail(unavailable('foreign operation response'));
        return status;
      }),
    operationReport: (payload: SourceQueryRenameOperationStatusRequest) =>
      Effect.gen(function* () {
        const request = yield* Schema.decodeUnknown(
          SourceQueryRenameOperationStatusRequestSchema,
          options,
        )(payload).pipe(Effect.mapError(invalid));
        const value = yield* read(SOURCE_QUERY_RENAME_COMMANDS.operationReport, request);
        const report = yield* Schema.decodeUnknown(
          SourceQueryRenameOperationReportResultSchema,
          options,
        )(value).pipe(Effect.mapError(unavailable));
        if (
          report !== null &&
          (!sameId(report.queryId, request.queryId) || !sameId(report.operationId, request.operationId))
        )
          return yield* Effect.fail(unavailable('foreign report response'));
        return report;
      }),
  };
}

export const sourceQueryRenameReader = createSourceQueryRenameReader((command, payload) =>
  invokeSourceQueryCommand(command, { payload }),
);
