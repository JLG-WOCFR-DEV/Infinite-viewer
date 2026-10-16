import type { SourceQueryResume } from '@infinite-viewer/contracts';
export { SourceQueryResumeSchema, type SourceQueryResume } from '@infinite-viewer/contracts';
import type { SourceQueryWorkspaceSnapshot } from './source-query-workspace';

export const SOURCE_QUERY_RESUME_KEY = 'infinite-viewer.source-query-resume.v1';

/** A reference to native catalogue identity, never paths, assets, image data or camera state. */
export function sourceQueryResume(
  snapshot: SourceQueryWorkspaceSnapshot,
  layout: string,
): SourceQueryResume | undefined {
  if (!snapshot.requested || snapshot.opening || snapshot.session.loading || snapshot.error) return undefined;
  const { context, page } = snapshot;
  if (!context || !page) return undefined;
  const activeItemId = snapshot.selection.selectedLocationKey;
  const resident = snapshot.assets.find((asset) => asset.displayItemId === activeItemId)?.layoutIndex;
  const ordered = activeItemId && resident === undefined ? snapshot.orderedItemIds.indexOf(activeItemId) : -1;
  return {
    version: 1,
    queryId: context.queryId,
    filter: context.filter,
    sort: context.sort,
    activeItemId,
    activeIndex: resident ?? (ordered >= 0 ? ordered : null),
    pageOffset: page.offset,
    windowLimit: Math.max(page.items.length, 1),
    selectedItemIds: snapshot.selection.selectedLocationKeys,
    selectionAnchorItemId: snapshot.selection.selectionAnchorLocationKey,
    layout: layout === 'focus' && activeItemId ? 'focus' : 'grid',
    ...(snapshot.returnView ? { returnView: snapshot.returnView } : {}),
  };
}
