import {
  MAX_BOARD_SOURCE_SELECTION,
  type BoardSourceSelection,
  type ViewportSourceQueryContext,
} from '@infinite-viewer/contracts';

export type BoardSourceScope = {
  readonly ready: boolean;
  readonly ids: ReadonlyArray<string>;
} & (
  | { readonly kind: 'library'; readonly rootId: string | null }
  | { readonly kind: 'query'; readonly context: ViewportSourceQueryContext | null }
);
export function canAppendBoardSource(scope: BoardSourceScope): boolean {
  return (
    scope.ready &&
    scope.ids.length > 0 &&
    scope.ids.length <= MAX_BOARD_SOURCE_SELECTION &&
    (scope.kind === 'library' ? scope.rootId !== null : scope.context !== null)
  );
}
/** Capture source identity and order at the click; native code resolves off-page images. */
export function captureBoardSourceSelection(scope: BoardSourceScope): BoardSourceSelection | null {
  if (!canAppendBoardSource(scope)) return null;
  if (scope.kind === 'library') {
    return scope.rootId ? { kind: 'library', rootId: scope.rootId, locationIds: [...scope.ids] } : null;
  }
  const context = scope.context;
  return context
    ? {
        kind: 'query',
        queryId: context.queryId,
        expectedRevision: context.revision,
        filter: { ...context.filter },
        sort: { ...context.sort },
        itemIds: [...scope.ids],
      }
    : null;
}
