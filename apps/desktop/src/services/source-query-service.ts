import {
  LIBRARY_COMMANDS,
  ChosenSourcesSchema,
  SourceQuerySchema,
  SourceQueryPageSchema,
  SourceQueryMembershipSchema,
  SourceQueryPageRequestSchema,
  SourceQueryItemsRequestSchema,
  SourceQueryItemsSchema,
  SourceFolderBatchSchema,
  SourceRemovalSchema,
  SourceFolderIntakeSchema,
  SourceIntakeNoticeSchema,
  SourceQuerySearchRequestSchema,
  SourceQuerySearchPageSchema,
  SourceQuerySelectionRequestSchema,
  SourceQuerySelectionSchema,
  type SourceQueryPageRequest,
  type SourceQueryItemsRequest,
  type SourceQuerySearchRequest,
  type SourceQuerySelectionRequest,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { Effect, Either, Schema } from 'effect';
import { sourceQueryReadFailure } from '../source-query-error';
import { isE2EMode } from '../e2e-mode';

interface SourceQueryE2EAdapter {
  readonly invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
}
let e2eAdapter: SourceQueryE2EAdapter | null = null;
let e2eFolderSelection: string | null | undefined;
export function setSourceFolderSelectionForE2E(grantId: string | null): void {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('The source picker override requires an E2E build.');
  e2eFolderSelection = Schema.decodeUnknownSync(Schema.NullOr(Schema.UUID))(grantId);
}
export function installSourceQueryE2EAdapter(adapter: SourceQueryE2EAdapter | null): void {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('The source query adapter requires an E2E build.');
  e2eAdapter = adapter;
}

/** Native wins even in an E2E build; browser fixtures use the same decoded service boundaries. */
export function invokeSourceQueryCommand(command: string, args: Record<string, unknown>): Promise<unknown> {
  const native = typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
  if (native) return invoke<unknown>(command, args);
  if (e2eAdapter) return e2eAdapter.invoke(command, args);
  return Promise.reject(new Error('Les sources nécessitent l’application native.'));
}

function call<A, I>(command: string, args: Record<string, unknown>, schema: Schema.Schema<A, I>) {
  return Effect.gen(function* () {
    const payload = yield* Effect.tryPromise({
      try: () => invokeSourceQueryCommand(command, args),
      catch: (cause) => {
        return command === LIBRARY_COMMANDS.readSourceQuery && typeof args['queryId'] === 'string'
          ? sourceQueryReadFailure(args['queryId'], cause)
          : new Error('La requête des sources n’a pas pu aboutir.', { cause });
      },
    });
    return yield* Schema.decodeUnknown(schema)(payload);
  });
}

/** Keep typed I/O failures intact at the domain Promise boundary. */
export async function runSourceQueryEffect<A, E>(effect: Effect.Effect<A, E>): Promise<A> {
  const result = await Effect.runPromise(Effect.either(effect));
  if (Either.isLeft(result)) throw result.left;
  return result.right;
}

function sameIds(actual: ReadonlyArray<string>, expected: ReadonlyArray<string>): boolean {
  return (
    actual.length === expected.length &&
    actual.every((id, index) => id.toLowerCase() === expected[index]!.toLowerCase())
  );
}

export function reconcileSourceQuerySelection(request: SourceQuerySelectionRequest) {
  return Effect.gen(function* () {
    const payload = yield* Schema.decodeUnknown(SourceQuerySelectionRequestSchema)(request);
    const result = yield* call(
      LIBRARY_COMMANDS.reconcileSourceQuerySelection,
      { payload },
      SourceQuerySelectionSchema,
    );
    if (
      result.queryId.toLowerCase() !== payload.queryId.toLowerCase() ||
      result.revision !== payload.expectedRevision
    )
      return yield* Effect.fail(new Error('La sélection a changé de contexte.'));
    return result;
  });
}

export function searchSourceQuery(request: SourceQuerySearchRequest) {
  return Effect.gen(function* () {
    const payload = yield* Schema.decodeUnknown(SourceQuerySearchRequestSchema)(request);
    const page = yield* call(LIBRARY_COMMANDS.searchSourceQuery, { payload }, SourceQuerySearchPageSchema);
    if (
      page.queryId.toLowerCase() !== payload.queryId.toLowerCase() ||
      page.revision !== payload.expectedRevision ||
      page.query !== payload.query.trim() ||
      page.offset !== payload.offset ||
      page.items.length > payload.limit
    )
      return yield* Effect.fail(new Error('La recherche a changé de contexte.'));
    return page;
  });
}

export function listChosenSources() {
  return call(LIBRARY_COMMANDS.listChosenSources, {}, ChosenSourcesSchema);
}

export function removeChosenSource(rootId: string) {
  return Effect.gen(function* () {
    const id = yield* Schema.decodeUnknown(Schema.UUID)(rootId);
    const result = yield* call(LIBRARY_COMMANDS.removeChosenSource, { rootId: id }, SourceRemovalSchema);
    if (result.rootId.toLowerCase() !== id.toLowerCase()) {
      return yield* Effect.fail(new Error('Le retrait concerne un autre dossier.'));
    }
    return result;
  });
}

export function chooseSourceFolders() {
  return Effect.suspend(() => {
    if (e2eFolderSelection !== undefined) {
      const selection = e2eFolderSelection;
      e2eFolderSelection = undefined;
      if (selection === null) return Effect.succeed(null);
      return Effect.gen(function* () {
        const native = typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
        const revision = native
          ? yield* call(
              LIBRARY_COMMANDS.captureSourceIntent,
              {},
              Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER)),
            )
          : 0;
        return yield* Schema.decodeUnknown(SourceFolderIntakeSchema)({
          batchGrantId: selection,
          viewerOpenRevision: revision,
        });
      });
    }
    return call(LIBRARY_COMMANDS.chooseFolders, {}, Schema.NullOr(SourceFolderIntakeSchema));
  });
}

export function consumeSourceIntake() {
  return call(LIBRARY_COMMANDS.consumeSourceIntake, {}, Schema.NullOr(SourceIntakeNoticeSchema));
}

export function prepareSourceFolders(batchGrantId: string) {
  return Effect.gen(function* () {
    const id = yield* Schema.decodeUnknown(Schema.UUID)(batchGrantId);
    const batch = yield* call(
      LIBRARY_COMMANDS.prepareSourceFolders,
      { batchGrantId: id },
      SourceFolderBatchSchema,
    );
    if (batch.batchGrantId.toLowerCase() !== id.toLowerCase()) {
      return yield* Effect.fail(new Error('La réponse concerne un autre choix de dossiers.'));
    }
    return batch;
  });
}

export function discardFolderGrant(folderGrantId: string) {
  return Effect.gen(function* () {
    const id = yield* Schema.decodeUnknown(Schema.UUID)(folderGrantId);
    return yield* call(LIBRARY_COMMANDS.discardFolderGrant, { folderGrantId: id }, Schema.Boolean);
  });
}

export function chooseCatalogSources(sourceIds: ReadonlyArray<string>) {
  return Effect.gen(function* () {
    const ids = yield* Schema.decodeUnknown(SourceQueryMembershipSchema)(sourceIds);
    const sources = yield* call(
      LIBRARY_COMMANDS.chooseCatalogSources,
      { sourceIds: ids },
      ChosenSourcesSchema,
    );
    if (!ids.every((id) => sources.some((source) => source.rootId.toLowerCase() === id.toLowerCase()))) {
      return yield* Effect.fail(new Error('La réponse ne contient pas toutes les sources choisies.'));
    }
    return sources;
  });
}

export function createSourceQuery(sourceIds: ReadonlyArray<string>) {
  return Effect.gen(function* () {
    const ids = yield* Schema.decodeUnknown(SourceQueryMembershipSchema)(sourceIds);
    const query = yield* call(LIBRARY_COMMANDS.createSourceQuery, { sourceIds: ids }, SourceQuerySchema);
    if (!sameIds(query.sourceIds, ids)) {
      return yield* Effect.fail(new Error('Le regroupement reçu ne correspond pas aux sources choisies.'));
    }
    return query;
  });
}

export function readSourceQuery(queryId: string) {
  return Effect.gen(function* () {
    const id = yield* Schema.decodeUnknown(Schema.UUID)(queryId);
    const query = yield* call(LIBRARY_COMMANDS.readSourceQuery, { queryId: id }, SourceQuerySchema);
    if (query.queryId.toLowerCase() !== id.toLowerCase()) {
      return yield* Effect.fail(new Error('La réponse concerne un autre regroupement.'));
    }
    return query;
  });
}

export function setSourceQueryMembers(
  queryId: string,
  expectedRevision: number,
  sourceIds: ReadonlyArray<string>,
) {
  return Effect.gen(function* () {
    const id = yield* Schema.decodeUnknown(Schema.UUID)(queryId);
    const ids = yield* Schema.decodeUnknown(SourceQueryMembershipSchema)(sourceIds);
    const revision = yield* Schema.decodeUnknown(
      Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER)),
    )(expectedRevision);
    const query = yield* call(
      LIBRARY_COMMANDS.setSourceQueryMembers,
      { queryId: id, expectedRevision: revision, sourceIds: ids },
      SourceQuerySchema,
    );
    if (
      query.queryId.toLowerCase() !== id.toLowerCase() ||
      !sameIds(query.sourceIds, ids) ||
      query.revision < revision
    ) {
      return yield* Effect.fail(new Error('La réponse ne correspond pas au regroupement demandé.'));
    }
    return query;
  });
}

export function browseSourceQuery(request: SourceQueryPageRequest) {
  return Effect.gen(function* () {
    const validated = yield* Schema.decodeUnknown(SourceQueryPageRequestSchema)(request);
    const page = yield* call(
      LIBRARY_COMMANDS.browseSourceQuery,
      { payload: validated },
      SourceQueryPageSchema,
    );
    if (
      page.queryId.toLowerCase() !== validated.queryId.toLowerCase() ||
      page.revision !== validated.expectedRevision ||
      page.offset !== validated.offset ||
      page.items.length > validated.limit
    ) {
      return yield* Effect.fail(new Error('Cette page ne correspond pas au regroupement ou à sa révision.'));
    }
    return page;
  });
}

export function readSourceQueryItems(request: SourceQueryItemsRequest) {
  return Effect.gen(function* () {
    const validated = yield* Schema.decodeUnknown(SourceQueryItemsRequestSchema)(request);
    const response = yield* call(
      LIBRARY_COMMANDS.readSourceQueryItems,
      { payload: validated },
      SourceQueryItemsSchema,
    );
    if (
      response.queryId.toLowerCase() !== validated.queryId.toLowerCase() ||
      response.revision !== validated.expectedRevision ||
      !sameIds(
        response.items.map((item) => item.itemId),
        validated.itemIds,
      )
    ) {
      return yield* Effect.fail(
        new Error('Cette sélection ne correspond pas au regroupement ou à sa révision.'),
      );
    }
    return response;
  });
}
