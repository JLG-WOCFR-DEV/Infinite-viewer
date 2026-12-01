import type {
  RenameExecutionResult,
  RenameOperationReportResult,
  RenameOperationSummary,
  RenameOperationStatusRequest,
  RenameOperationStatusResult,
  RenameOperationsListRequest,
  RenameOperationsPage,
  RenamePreviewRequest,
  RenamePreviewResult,
  RenameResumeExecuteRequest,
  RenameResumePrepareRequest,
  RenameResumePrepareResult,
  RenameResumeResult,
  RenameUndoPreviewRequest,
} from '@infinite-viewer/contracts';
import {
  RENAME_COMMANDS,
  RenameExecutionResultSchema,
  RenameOperationReportResultSchema,
  RenameOperationStatusRequestSchema,
  RenameOperationStatusResultSchema,
  RenameOperationsListRequestSchema,
  RenameOperationsPageSchema,
  RenamePreviewResultSchema,
  RenameResumeExecuteRequestSchema,
  RenameResumePrepareRequestSchema,
  RenameResumePrepareResultSchema,
  RenameResumeResultSchema,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';

import { isE2EMode } from '../e2e-mode';

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

const decodePreview = Schema.decodeUnknownEffect(RenamePreviewResultSchema);
const decodeExecution = Schema.decodeUnknownEffect(RenameExecutionResultSchema);
const decodeOperationsListRequest = Schema.decodeUnknownEffect(RenameOperationsListRequestSchema, {
  onExcessProperty: 'error',
});
const decodeOperationsPage = Schema.decodeUnknownEffect(RenameOperationsPageSchema, {
  onExcessProperty: 'error',
});
const decodeOperationStatusRequest = Schema.decodeUnknownEffect(RenameOperationStatusRequestSchema, {
  onExcessProperty: 'error',
});
const decodeOperationStatus = Schema.decodeUnknownEffect(RenameOperationStatusResultSchema, {
  onExcessProperty: 'error',
});
const decodeOperationReport = Schema.decodeUnknownEffect(RenameOperationReportResultSchema, {
  onExcessProperty: 'error',
});
const decodeResumePrepareRequest = Schema.decodeUnknownEffect(RenameResumePrepareRequestSchema, {
  onExcessProperty: 'error',
});
const decodeResumePrepareResult = Schema.decodeUnknownEffect(RenameResumePrepareResultSchema, {
  onExcessProperty: 'error',
});
const decodeResumeExecuteRequest = Schema.decodeUnknownEffect(RenameResumeExecuteRequestSchema, {
  onExcessProperty: 'error',
});
const decodeResumeResult = Schema.decodeUnknownEffect(RenameResumeResultSchema, {
  onExcessProperty: 'error',
});
const RENAME_HISTORY_PAGE_SIZE = 25;
const RENAME_HISTORY_MAX_PAGES = 4;

type ActionableRenameOperation = RenameOperationSummary & {
  readonly availableAction: 'undo' | 'resume' | 'reviewRoot';
};

interface RenameUndoPreviewExpectation {
  readonly expectedEntryCount: number;
  readonly completedPreview?: RenamePreviewResult;
}

interface RenameServiceE2EAdapter {
  readonly preview: (payload: RenamePreviewRequest) => Promise<unknown>;
  readonly undoPreview: (payload: RenameUndoPreviewRequest) => Promise<unknown>;
  readonly execute: (preview: RenamePreviewResult) => Promise<unknown>;
  readonly listOperations?: (payload: RenameOperationsListRequest) => Promise<unknown>;
  readonly operationStatus?: (payload: RenameOperationStatusRequest) => Promise<unknown>;
  readonly operationReport?: (payload: RenameOperationStatusRequest) => Promise<unknown>;
  readonly resumePrepare?: (payload: RenameResumePrepareRequest) => Promise<unknown>;
  readonly resumeExecute?: (payload: RenameResumeExecuteRequest) => Promise<unknown>;
}

let e2eAdapter: RenameServiceE2EAdapter | null = null;

type RenameExecutionErrorCode =
  | 'expiredPreview'
  | 'indeterminate'
  | 'manualAttention'
  | 'stalePreview'
  | 'unavailable';

export class RenameExecutionServiceError extends Error {
  readonly code: RenameExecutionErrorCode;
  readonly retryable: boolean;

  constructor(code: RenameExecutionErrorCode, message: string, cause?: unknown) {
    super(message, cause === undefined ? undefined : { cause });
    this.name = 'RenameExecutionServiceError';
    this.code = code;
    this.retryable = code === 'indeterminate' || code === 'unavailable';
  }
}

type RenameOperationQueryErrorCode = 'invalidRequest' | 'unavailable';

export class RenameOperationQueryServiceError extends Error {
  readonly code: RenameOperationQueryErrorCode;

  constructor(code: RenameOperationQueryErrorCode, message: string, cause?: unknown) {
    super(message, cause === undefined ? undefined : { cause });
    this.name = 'RenameOperationQueryServiceError';
    this.code = code;
  }
}

function normalizeExecutionFailure(cause: unknown): RenameExecutionServiceError {
  if (cause instanceof RenameExecutionServiceError) return cause;
  if (
    isUnknownRecord(cause) &&
    isRenameExecutionErrorCode(cause['code']) &&
    typeof cause['message'] === 'string'
  ) {
    return new RenameExecutionServiceError(cause['code'], cause['message'], cause);
  }
  return new RenameExecutionServiceError(
    'indeterminate',
    'La réponse du renommage a été perdue. La reprise avec le même aperçu reste disponible.',
    cause,
  );
}

function normalizeOperationQueryFailure(cause: unknown): RenameOperationQueryServiceError {
  if (cause instanceof RenameOperationQueryServiceError) return cause;
  if (
    isUnknownRecord(cause) &&
    (cause['code'] === 'invalidRequest' || cause['code'] === 'unavailable') &&
    typeof cause['message'] === 'string'
  ) {
    return new RenameOperationQueryServiceError(cause['code'], cause['message'], cause);
  }
  return new RenameOperationQueryServiceError(
    'unavailable',
    'L’historique de renommage est temporairement indisponible.',
    cause,
  );
}

function isUnknownRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function sameUuid(left: string, right: string): boolean {
  return left.toLowerCase() === right.toLowerCase();
}

function indexByLocation<T extends { readonly assetId: string; readonly locationKey: string }>(
  entries: ReadonlyArray<T>,
): ReadonlyMap<string, T> | null {
  const indexed = new Map<string, T>();
  for (const entry of entries) {
    const locationKey = entry.locationKey.toLowerCase();
    if (indexed.has(locationKey)) return null;
    indexed.set(locationKey, entry);
  }
  return indexed;
}

function isActionableRenameOperation(
  operation: RenameOperationSummary,
): operation is ActionableRenameOperation {
  return (
    operation.availableAction === 'undo' ||
    operation.availableAction === 'resume' ||
    operation.availableAction === 'reviewRoot'
  );
}

type RenameResumeErrorCode =
  | 'indeterminate'
  | 'manualAttention'
  | 'resumeUnavailable'
  | 'staleResume'
  | 'unavailable';

export class RenameResumeServiceError extends Error {
  readonly code: RenameResumeErrorCode;
  readonly retryable: boolean;

  constructor(code: RenameResumeErrorCode, message: string, cause?: unknown) {
    super(message, cause === undefined ? undefined : { cause });
    this.name = 'RenameResumeServiceError';
    this.code = code;
    this.retryable = code === 'indeterminate' || code === 'unavailable';
  }
}

function normalizeResumeFailure(cause: unknown): RenameResumeServiceError {
  if (cause instanceof RenameResumeServiceError) return cause;
  if (
    isUnknownRecord(cause) &&
    (cause['code'] === 'indeterminate' ||
      cause['code'] === 'manualAttention' ||
      cause['code'] === 'resumeUnavailable' ||
      cause['code'] === 'staleResume' ||
      cause['code'] === 'unavailable') &&
    typeof cause['message'] === 'string'
  ) {
    return new RenameResumeServiceError(cause['code'], cause['message'], cause);
  }
  return new RenameResumeServiceError(
    'indeterminate',
    'La réponse de la reprise a été interrompue. La même confirmation peut être renvoyée.',
    cause,
  );
}

export function isRetryableRenameResumeError(cause: unknown): boolean {
  const code = renameResumeErrorCode(cause);
  return code === 'indeterminate' || code === 'unavailable';
}

export function isInvalidatingRenameResumeError(cause: unknown): boolean {
  const code = renameResumeErrorCode(cause);
  return code === 'manualAttention' || code === 'resumeUnavailable' || code === 'staleResume';
}

function renameResumeErrorCode(cause: unknown): RenameResumeErrorCode | null {
  if (cause instanceof RenameResumeServiceError) return cause.code;
  if (!isUnknownRecord(cause)) return null;
  const code = cause['code'];
  return code === 'indeterminate' ||
    code === 'manualAttention' ||
    code === 'resumeUnavailable' ||
    code === 'staleResume' ||
    code === 'unavailable'
    ? code
    : null;
}

function isRenameExecutionErrorCode(value: unknown): value is RenameExecutionErrorCode {
  return (
    value === 'expiredPreview' ||
    value === 'indeterminate' ||
    value === 'manualAttention' ||
    value === 'stalePreview' ||
    value === 'unavailable'
  );
}

export function isRetryableRenameExecutionError(cause: unknown): boolean {
  if (cause instanceof RenameExecutionServiceError) return cause.retryable;
  return isUnknownRecord(cause) && (cause['code'] === 'indeterminate' || cause['code'] === 'unavailable');
}

export function installRenameServiceE2EAdapter(adapter: RenameServiceE2EAdapter | null): void {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  ) {
    throw new Error('The rename test adapter is only available in an E2E build.');
  }
  e2eAdapter = adapter;
}

export function listRenameOperations(payload: RenameOperationsListRequest) {
  if (!hasTauriRuntime() && !e2eAdapter?.listOperations) {
    return Effect.fail(
      new RenameOperationQueryServiceError(
        'unavailable',
        'L’historique de renommage nécessite l’application Tauri.',
      ),
    );
  }
  return decodeOperationsListRequest(payload).pipe(
    Effect.mapError(
      (cause) =>
        new RenameOperationQueryServiceError(
          'invalidRequest',
          'La demande d’historique de renommage est invalide.',
          cause,
        ),
    ),
    Effect.flatMap((request) =>
      Effect.tryPromise({
        try: () =>
          e2eAdapter?.listOperations
            ? e2eAdapter.listOperations(request)
            : invoke<unknown>(RENAME_COMMANDS.operationsList, { payload: request }),
        catch: normalizeOperationQueryFailure,
      }),
    ),
    Effect.flatMap(decodeOperationsPage),
    Effect.flatMap((page) =>
      page.operations.every((operation) => sameUuid(operation.rootId, payload.rootId))
        ? Effect.succeed(page)
        : Effect.fail(
            new RenameOperationQueryServiceError(
              'unavailable',
              'La réponse de l’historique de renommage est incohérente.',
            ),
          ),
    ),
    Effect.mapError(normalizeOperationQueryFailure),
    Effect.map((page): RenameOperationsPage => page),
  );
}

export function findLatestActionableRenameOperation(rootId: string) {
  return Effect.gen(function* () {
    let cursor: string | undefined;
    const seenCursors = new Set<string>();
    for (let pageIndex = 0; pageIndex < RENAME_HISTORY_MAX_PAGES; pageIndex += 1) {
      const page = yield* listRenameOperations(
        cursor
          ? { rootId, limit: RENAME_HISTORY_PAGE_SIZE, cursor }
          : { rootId, limit: RENAME_HISTORY_PAGE_SIZE },
      );
      for (const operation of page.operations) {
        if (isActionableRenameOperation(operation)) return operation;
        if (
          operation.state !== 'completed' &&
          operation.state !== 'rolledBack' &&
          operation.state !== 'cancelled'
        ) {
          return null;
        }
      }
      if (!page.nextCursor) return null;
      if (seenCursors.has(page.nextCursor)) {
        return yield* Effect.fail(
          new RenameOperationQueryServiceError(
            'unavailable',
            'La pagination de l’historique de renommage est incohérente.',
          ),
        );
      }
      seenCursors.add(page.nextCursor);
      cursor = page.nextCursor;
    }
    return null;
  });
}

export function prepareRenameResume(payload: RenameResumePrepareRequest) {
  if (!hasTauriRuntime() && !e2eAdapter?.resumePrepare) {
    return Effect.fail(
      new RenameResumeServiceError('unavailable', 'La reprise nécessite l’application Tauri.'),
    );
  }
  return decodeResumePrepareRequest(payload).pipe(
    Effect.mapError(
      (cause) => new RenameResumeServiceError('staleResume', 'La demande de reprise est invalide.', cause),
    ),
    Effect.flatMap((request) =>
      Effect.tryPromise({
        try: () =>
          e2eAdapter?.resumePrepare
            ? e2eAdapter.resumePrepare(request)
            : invoke<unknown>(RENAME_COMMANDS.resumePrepare, { payload: request }),
        catch: normalizeResumeFailure,
      }),
    ),
    Effect.flatMap(decodeResumePrepareResult),
    Effect.mapError(normalizeResumeFailure),
    Effect.map((result): RenameResumePrepareResult => result),
  );
}

export function executeRenameResume(payload: RenameResumeExecuteRequest, expectedEntryCount: number) {
  if (!hasTauriRuntime() && !e2eAdapter?.resumeExecute) {
    return Effect.fail(
      new RenameResumeServiceError('unavailable', 'La reprise nécessite l’application Tauri.'),
    );
  }
  return decodeResumeExecuteRequest(payload).pipe(
    Effect.mapError(
      (cause) =>
        new RenameResumeServiceError('staleResume', 'La confirmation de reprise est invalide.', cause),
    ),
    Effect.flatMap((request) => {
      const execute = () =>
        e2eAdapter?.resumeExecute
          ? e2eAdapter.resumeExecute(request)
          : invoke<unknown>(RENAME_COMMANDS.resumeExecute, { payload: request });
      return Effect.tryPromise({
        try: async () => {
          try {
            return await execute();
          } catch (cause: unknown) {
            if (!normalizeResumeFailure(cause).retryable) throw cause;
            return execute();
          }
        },
        catch: normalizeResumeFailure,
      });
    }),
    Effect.flatMap(decodeResumeResult),
    Effect.flatMap((result) =>
      sameUuid(result.rootId, payload.rootId) &&
      sameUuid(result.operationId, payload.operationId) &&
      result.entryCount === expectedEntryCount
        ? Effect.succeed(result)
        : Effect.fail(
            new RenameResumeServiceError(
              'indeterminate',
              'Le résultat de la reprise ne correspond pas à l’opération confirmée.',
            ),
          ),
    ),
    Effect.mapError(normalizeResumeFailure),
    Effect.map((result): RenameResumeResult => result),
  );
}

export function getRenameOperationStatus(payload: RenameOperationStatusRequest) {
  if (!hasTauriRuntime() && !e2eAdapter?.operationStatus) {
    return Effect.fail(
      new RenameOperationQueryServiceError(
        'unavailable',
        'Le statut de renommage nécessite l’application Tauri.',
      ),
    );
  }
  return decodeOperationStatusRequest(payload).pipe(
    Effect.mapError(
      (cause) =>
        new RenameOperationQueryServiceError(
          'invalidRequest',
          'La demande de statut de renommage est invalide.',
          cause,
        ),
    ),
    Effect.flatMap((request) =>
      Effect.tryPromise({
        try: () =>
          e2eAdapter?.operationStatus
            ? e2eAdapter.operationStatus(request)
            : invoke<unknown>(RENAME_COMMANDS.operationStatus, { payload: request }),
        catch: normalizeOperationQueryFailure,
      }),
    ),
    Effect.flatMap(decodeOperationStatus),
    Effect.flatMap((status) =>
      status === null ||
      (sameUuid(status.rootId, payload.rootId) && sameUuid(status.operationId, payload.operationId))
        ? Effect.succeed(status)
        : Effect.fail(
            new RenameOperationQueryServiceError(
              'unavailable',
              'La réponse du statut de renommage est incohérente.',
            ),
          ),
    ),
    Effect.mapError(normalizeOperationQueryFailure),
    Effect.map((status): RenameOperationStatusResult => status),
  );
}

export function getRenameOperationReport(payload: RenameOperationStatusRequest) {
  if (!hasTauriRuntime() && !e2eAdapter?.operationReport) {
    return Effect.fail(
      new RenameOperationQueryServiceError(
        'unavailable',
        'Le rapport de renommage nécessite l’application Tauri.',
      ),
    );
  }
  return decodeOperationStatusRequest(payload).pipe(
    Effect.mapError(
      (cause) =>
        new RenameOperationQueryServiceError(
          'invalidRequest',
          'La demande de rapport de renommage est invalide.',
          cause,
        ),
    ),
    Effect.flatMap((request) =>
      Effect.tryPromise({
        try: () =>
          e2eAdapter?.operationReport
            ? e2eAdapter.operationReport(request)
            : invoke<unknown>(RENAME_COMMANDS.operationReport, { payload: request }),
        catch: normalizeOperationQueryFailure,
      }),
    ),
    Effect.flatMap(decodeOperationReport),
    Effect.flatMap((report) =>
      report === null ||
      (sameUuid(report.rootId, payload.rootId) && sameUuid(report.operationId, payload.operationId))
        ? Effect.succeed(report)
        : Effect.fail(
            new RenameOperationQueryServiceError(
              'unavailable',
              'La réponse du rapport de renommage est incohérente.',
            ),
          ),
    ),
    Effect.mapError(normalizeOperationQueryFailure),
    Effect.map((report): RenameOperationReportResult => report),
  );
}

export function prepareRenamePreview(payload: RenamePreviewRequest) {
  if (!hasTauriRuntime() && !e2eAdapter) {
    return Effect.fail(new Error('L’aperçu de renommage nécessite l’application Tauri.'));
  }
  if (payload.selections.length === 0 || payload.selections.length > 10_000) {
    return Effect.fail(new Error('Sélectionnez entre 1 et 10 000 images à renommer.'));
  }
  if (new TextEncoder().encode(payload.template).byteLength > 4_096) {
    return Effect.fail(new Error('Le modèle de renommage dépasse la limite autorisée.'));
  }
  const requestedSelections = indexByLocation(payload.selections);
  if (requestedSelections === null) {
    return Effect.fail(new Error('La sélection de renommage contient un emplacement en double.'));
  }
  return Effect.tryPromise({
    try: () =>
      e2eAdapter ? e2eAdapter.preview(payload) : invoke<unknown>(RENAME_COMMANDS.preview, { payload }),
    catch: (cause) => new Error('L’aperçu ne peut pas être préparé sur les fichiers actuels.', { cause }),
  }).pipe(
    Effect.flatMap(decodePreview),
    Effect.flatMap((preview) => {
      const returnedSelections = indexByLocation(preview.entries);
      if (
        preview.entryCount !== preview.entries.length ||
        preview.entries.length !== requestedSelections.size ||
        returnedSelections === null ||
        [...requestedSelections].some(([locationKey, selection]) => {
          const returned = returnedSelections.get(locationKey);
          return !returned || !sameUuid(returned.assetId, selection.assetId);
        })
      ) {
        return Effect.fail(new Error('Les fichiers de l’aperçu ne correspondent pas à la sélection.'));
      }
      return Effect.succeed<RenamePreviewResult>(preview);
    }),
  );
}

export function prepareRenameUndoPreview(
  payload: RenameUndoPreviewRequest,
  expectation: RenameUndoPreviewExpectation,
) {
  if (!hasTauriRuntime() && !e2eAdapter) {
    return Effect.fail(new Error('Le rétablissement des noms nécessite l’application Tauri.'));
  }
  const { completedPreview, expectedEntryCount } = expectation;
  if (!Number.isInteger(expectedEntryCount) || expectedEntryCount < 1 || expectedEntryCount > 10_000) {
    return Effect.fail(new Error('Le nombre de noms à rétablir est hors limites.'));
  }
  if (completedPreview && !sameUuid(payload.completedOperationId, completedPreview.previewId)) {
    return Effect.fail(new Error('L’opération terminée ne correspond pas à l’aperçu affiché.'));
  }
  if (completedPreview && completedPreview.entryCount !== expectedEntryCount) {
    return Effect.fail(new Error('Le nombre de noms ne correspond pas à l’aperçu terminé.'));
  }
  const completedEntries = completedPreview ? indexByLocation(completedPreview.entries) : null;
  if (completedPreview && completedEntries === null) {
    return Effect.fail(new Error('L’aperçu terminé contient un emplacement en double.'));
  }
  return Effect.tryPromise({
    try: () =>
      e2eAdapter
        ? e2eAdapter.undoPreview(payload)
        : invoke<unknown>(RENAME_COMMANDS.undoPreview, { payload }),
    catch: (cause) =>
      new Error('L’aperçu de rétablissement ne peut pas être préparé sur les fichiers actuels.', {
        cause,
      }),
  }).pipe(
    Effect.flatMap(decodePreview),
    Effect.flatMap((preview) => {
      const returnedSelections = indexByLocation(preview.entries);
      if (
        preview.entryCount !== preview.entries.length ||
        preview.entryCount !== expectedEntryCount ||
        returnedSelections === null ||
        (completedEntries !== null &&
          [...completedEntries].some(([locationKey, completed]) => {
            const returned = returnedSelections.get(locationKey);
            return (
              !returned ||
              !sameUuid(returned.assetId, completed.assetId) ||
              completed.sourceName !== returned.targetName ||
              completed.targetName !== returned.sourceName
            );
          }))
      ) {
        return Effect.fail(
          new Error('Les fichiers de l’aperçu de rétablissement ne correspondent pas au renommage terminé.'),
        );
      }
      return Effect.succeed<RenamePreviewResult>(preview);
    }),
  );
}

export function executeRenamePreview(preview: RenamePreviewResult) {
  if (!hasTauriRuntime() && !e2eAdapter) {
    return Effect.fail(new Error('Le renommage nécessite l’application Tauri.'));
  }
  const executeOnce = async (): Promise<unknown> => {
    try {
      return await (e2eAdapter
        ? e2eAdapter.execute(preview)
        : invoke<unknown>(RENAME_COMMANDS.execute, {
            payload: { previewId: preview.previewId, planHash: preview.planHash },
          }));
    } catch (cause: unknown) {
      throw normalizeExecutionFailure(cause);
    }
  };
  return Effect.tryPromise({
    try: async () => {
      try {
        return await executeOnce();
      } catch (cause: unknown) {
        const failure = normalizeExecutionFailure(cause);
        if (!failure.retryable) throw failure;
        return executeOnce();
      }
    },
    catch: normalizeExecutionFailure,
  }).pipe(
    Effect.flatMap(decodeExecution),
    Effect.flatMap((result) => {
      if (!sameUuid(result.operationId, preview.previewId) || result.renamedCount > preview.entryCount) {
        return Effect.fail(new Error('Le résultat du renommage ne correspond pas à l’aperçu confirmé.'));
      }
      return Effect.succeed<RenameExecutionResult>(result);
    }),
  );
}
