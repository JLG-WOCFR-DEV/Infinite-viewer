import type {
  BrowseAsset,
  SourceQuery,
  SourceQueryItemsRequest,
  SourceQueryPage,
  SourceQueryPageRequest,
  SourceQueryReturnView,
  SourceQuerySelectionRequest,
  SourceQuerySelection,
  ViewportGridSnapshot,
  ViewportSourceQueryContext,
} from '@infinite-viewer/contracts';
import { sourceQueryDisplayAssets, type BrowseDisplayAsset } from './browse-display-asset';
import {
  SourceQuerySession,
  type SourceQueryReader,
  type SourceQuerySessionSnapshot,
  type SourceQueryView,
} from './source-query-session';
import {
  applyLocationSelection,
  applyLocationSet,
  moveLocationSelection,
  moveLocationSelectionToBoundary,
  moveActiveLocationWithinSelection,
  moveActiveLocationToSelectionBoundary,
  selectAllAssets,
  type AssetSelectionMode,
  type AssetSelectionResult,
} from './stores/library-selection';
import { createFocusPageRequest } from './hooks/use-focus-navigation';
import type { SourceQueryResume } from './source-query-resume';

export interface SourceQueryWorkspacePorts extends SourceQueryReader {
  readonly selection: (request: SourceQuerySelectionRequest) => Promise<SourceQuerySelection>;
  readonly create: (sourceIds: ReadonlyArray<string>) => Promise<SourceQuery>;
  readonly members: (
    queryId: string,
    revision: number,
    sourceIds: ReadonlyArray<string>,
  ) => Promise<SourceQuery>;
  readonly items: (request: SourceQueryItemsRequest) => Promise<ReadonlyArray<BrowseAsset>>;
}
export interface SourceQueryWorkspaceSnapshot {
  readonly session: SourceQuerySessionSnapshot;
  readonly assets: ReadonlyArray<BrowseDisplayAsset>;
  readonly page: SourceQueryPage | null;
  readonly context: ViewportSourceQueryContext | null;
  readonly sceneReady: boolean;
  readonly selection: AssetSelectionResult;
  readonly orderedItemIds: ReadonlyArray<string>;
  readonly opening: boolean;
  readonly requested: boolean;
  readonly error: string | null;
  readonly returnView: SourceQueryReturnView | null;
}
const EMPTY_SELECTION: AssetSelectionResult = {
  selectedLocationKey: null,
  selectedLocationKeys: [],
  selectionAnchorLocationKey: null,
};

/** Owns catalogue snapshots and bounded paging; selection is chrome state, never camera or layout state. */
export class SourceQueryWorkspace {
  readonly session: SourceQuerySession;
  private generation = 0;
  private bookmarkDisposition: 'preserve' | 'restore' | 'write' | 'clear' = 'preserve';
  private navigationGeneration = 0;
  private navigationIntent = 0;
  private refreshGeneration = 0;
  private refreshWork: Promise<void> | null = null;
  private resumeFailure: { readonly intent: string; readonly message: string } | null = null;
  private selectionIntent = 0;
  private viewIntent = 0;
  private navigationTarget: number | null = null;
  private pendingNavigation: number | null = null;
  private resetting = false;
  private readonly listeners = new Set<() => void>();
  private snapshot: SourceQueryWorkspaceSnapshot;
  constructor(private readonly ports: SourceQueryWorkspacePorts) {
    this.session = new SourceQuerySession(ports);
    this.snapshot = {
      session: this.session.getSnapshot(),
      assets: [],
      page: null,
      context: null,
      sceneReady: false,
      selection: EMPTY_SELECTION,
      orderedItemIds: [],
      opening: false,
      requested: false,
      error: null,
      returnView: null,
    };
    this.session.subscribe(() => {
      if (this.resetting) return;
      const session = this.session.getSnapshot();
      const accepted =
        !session.loading && !session.error && session.query && session.page
          ? {
              page: session.page,
              context: { queryId: session.query.queryId, revision: session.page.revision, ...session.view },
              sceneReady:
                JSON.stringify(this.snapshot.context) ===
                  JSON.stringify({
                    queryId: session.query.queryId,
                    revision: session.page.revision,
                    ...session.view,
                  }) && this.snapshot.sceneReady,
              assets: sourceQueryDisplayAssets(session.page.items),
            }
          : {};
      this.publish({ ...this.snapshot, ...accepted, session, error: session.error });
      if (
        session.page &&
        !session.loading &&
        !session.error &&
        session.page.offset === 0 &&
        session.page.items.length === session.page.total
      ) {
        this.reconcileOrder(session.page.items.map((item) => item.itemId));
      }
    });
  }
  readonly getSnapshot = (): SourceQueryWorkspaceSnapshot => this.snapshot;
  /** Automatic startup cannot replace a bookmark until it succeeds or proves it obsolete. */
  readonly getBookmarkDisposition = (): 'preserve' | 'restore' | 'write' | 'clear' =>
    this.bookmarkDisposition;
  /** Monotonic user intent; catalogue refreshes and identical native selection echoes do not invalidate it. */
  readonly getRenameIntentKey = (includeSelection = true): string =>
    `${this.generation}:${this.viewIntent}:${includeSelection ? this.selectionIntent : 'history'}`;
  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };
  private reset(
    requested: boolean,
    disposition: 'preserve' | 'restore' | 'write' | 'clear' = requested ? 'write' : 'clear',
  ): number {
    this.bookmarkDisposition = disposition;
    const generation = ++this.generation;
    this.invalidateNavigation();
    this.refreshWork = null;
    this.navigationTarget = null;
    this.pendingNavigation = null;
    this.resetting = true;
    this.session.close();
    this.resetting = false;
    this.publish({
      ...this.snapshot,
      session: this.session.getSnapshot(),
      assets: [],
      page: null,
      context: null,
      sceneReady: false,
      opening: requested,
      requested,
      error: null,
      returnView: null,
      selection: EMPTY_SELECTION,
      orderedItemIds: [],
    });
    return generation;
  }
  close(): void {
    this.reset(false);
  }
  dispose(): void {
    this.listeners.clear();
    this.close();
  }
  async open(sourceIds: ReadonlyArray<string>): Promise<void> {
    const generation = this.reset(true);
    try {
      const query = await this.ports.create(sourceIds);
      if (generation !== this.generation) return;
      await this.session.open(query.queryId);
      if (generation !== this.generation) return;
      this.publish({ ...this.snapshot, opening: false });
    } catch (cause: unknown) {
      if (generation === this.generation)
        this.publish({
          ...this.snapshot,
          opening: false,
          error: cause instanceof Error ? cause.message : String(cause),
        });
    }
  }
  private invalidateNavigation(): number {
    this.navigationIntent += 1;
    return ++this.navigationGeneration;
  }
  /** Context and user view/navigation intent; background refreshes do not supersede startup. */
  readonly getResumeIntentKey = (): string => this.resumeIntentKey();
  private resumeIntentKey(): string {
    return `${this.generation}:${this.navigationIntent}:${this.selectionIntent}:${this.viewIntent}`;
  }
  async resume(bookmark: SourceQueryResume): Promise<boolean> {
    const generation = this.reset(true, 'preserve');
    const intent = this.resumeIntentKey();
    try {
      // Watch events may supersede an I/O response, but cannot change the user's saved intent.
      for (let attempt = 0; attempt < 3; attempt += 1) {
        // oxlint-disable-next-line eslint/no-await-in-loop -- At most three sequential reconciliations, each under a fresh catalogue revision.
        const outcome = await this.reconcileResume(bookmark, intent);
        if (intent !== this.resumeIntentKey()) return false;
        if (outcome !== 'retry') return outcome === 'restored';
      }
      throw new Error('La sélection a changé pendant la reprise.');
    } catch (cause: unknown) {
      if (intent === this.resumeIntentKey()) {
        const message = cause instanceof Error ? cause.message : String(cause);
        // Keep the saved bookmark recoverable until an explicit user choice replaces it.
        this.resumeFailure = { intent, message };
        this.publish({ ...this.snapshot, error: message });
      }
      return false;
    } finally {
      if (generation === this.generation && this.snapshot.opening)
        this.publish({ ...this.snapshot, opening: false });
    }
  }
  private async reconcileResume(
    bookmark: SourceQueryResume,
    intent: string,
  ): Promise<'restored' | 'retry' | 'cancelled'> {
    const current = () => intent === this.resumeIntentKey();
    if (!current()) return 'cancelled';
    if (this.refreshWork) await this.refreshWork;
    if (!current()) return 'cancelled';
    if (this.refreshWork) return 'retry';
    const refresh = this.refreshGeneration;
    try {
      await this.session.open(bookmark.queryId, { filter: bookmark.filter, sort: bookmark.sort });
      if (!current()) return 'cancelled';
      if (refresh !== this.refreshGeneration) return 'retry';
      const { query, page, view, error } = this.session.getSnapshot();
      if (!query || !page || error) {
        if (this.session.getMissingQueryId()?.toLowerCase() === bookmark.queryId.toLowerCase()) {
          // A saved reference to a deleted/different catalogue must not reserve the active source context.
          this.reset(false);
          return 'cancelled';
        }
        throw new Error(error ?? 'La vue ne peut pas être restaurée.');
      }
      const restored = await this.ports.selection({
        queryId: query.queryId,
        expectedRevision: page.revision,
        ...view,
        selectedItemIds: bookmark.selectedItemIds ?? (bookmark.activeItemId ? [bookmark.activeItemId] : []),
        activeItemId: bookmark.activeItemId,
        selectionAnchorItemId: bookmark.selectionAnchorItemId ?? bookmark.activeItemId,
        fallbackIndex: bookmark.activeIndex,
      });
      if (!current()) return 'cancelled';
      if (refresh !== this.refreshGeneration) return 'retry';
      await this.loadResumeWindow(bookmark, restored, page);
      if (!current()) return 'cancelled';
      if (refresh !== this.refreshGeneration) return 'retry';
      if (this.snapshot.session.error) throw new Error(this.snapshot.session.error);
      if (this.snapshot.session.page?.revision !== restored.revision) return 'retry';
      this.resumeFailure = null;
      this.bookmarkDisposition = 'restore';
      this.publish({
        ...this.snapshot,
        opening: false,
        error: null,
        returnView: bookmark.returnView ?? null,
        selection: {
          selectedLocationKeys: restored.selectedItemIds,
          selectedLocationKey: restored.activeItemId,
          selectionAnchorLocationKey: restored.selectionAnchorItemId,
        },
      });
      return 'restored';
    } catch (cause: unknown) {
      if (!current()) return 'cancelled';
      if (refresh !== this.refreshGeneration) return 'retry';
      throw cause;
    }
  }
  private async loadResumeWindow(
    bookmark: SourceQueryResume,
    restored: SourceQuerySelection,
    page: SourceQueryPage,
  ): Promise<void> {
    let window: Pick<SourceQueryPageRequest, 'offset' | 'limit'>;
    if (bookmark.layout === 'focus' && restored.activeIndex !== null) {
      window = createFocusPageRequest(restored.total, restored.activeIndex);
    } else {
      const limit = bookmark.windowLimit ?? 512;
      let offset = Math.min(bookmark.pageOffset, Math.max(restored.total - limit, 0));
      if (
        restored.activeIndex !== null &&
        (restored.activeIndex < offset || restored.activeIndex >= offset + limit)
      )
        offset = Math.min(
          Math.max(restored.activeIndex - Math.floor(limit / 2), 0),
          Math.max(restored.total - limit, 0),
        );
      if (offset === page.offset && limit === page.items.length) return;
      window = { offset, limit };
    }
    const navigation = this.navigationGeneration;
    this.pendingNavigation = navigation;
    try {
      await this.load(window);
    } finally {
      if (this.pendingNavigation === navigation) this.pendingNavigation = null;
    }
  }
  async refreshSources(sourceIds: ReadonlyArray<string>): Promise<void> {
    const queryId = this.snapshot.session.queryId;
    if (!queryId) return;
    const generation = this.generation;
    try {
      const query = await this.ports.read(queryId);
      if (generation !== this.generation) return;
      if (
        sourceIds.length > 0 &&
        (sourceIds.length !== query.sourceIds.length ||
          sourceIds.some((id, index) => id.toLowerCase() !== query.sourceIds[index]?.toLowerCase()))
      ) {
        await this.ports.members(queryId, query.revision, sourceIds);
        if (generation !== this.generation) return;
      } else if (this.snapshot.page?.revision === query.revision && !this.snapshot.session.error) return;
      await this.refresh();
    } catch (cause: unknown) {
      if (generation === this.generation)
        this.publish({ ...this.snapshot, error: cause instanceof Error ? cause.message : String(cause) });
    }
  }
  readonly getFileActionScopeKey = (): string =>
    `${this.generation}:${this.snapshot.session.queryId ?? 'idle'}`;
  beginFileAction(
    isCurrent: () => boolean = () => true,
  ): (focus: boolean) => Promise<'refreshed' | 'empty' | 'superseded'> {
    const scope = this.getFileActionScopeKey();
    return async (focus) => {
      if (!isCurrent() || scope !== this.getFileActionScopeKey() || !this.snapshot.session.queryId)
        return 'superseded';
      const selection = this.snapshot.selection;
      const active = selection.selectedLocationKey;
      const ordinal = active ? this.snapshot.orderedItemIds.indexOf(active) : -1;
      const fallback =
        ordinal >= 0
          ? ordinal
          : (this.snapshot.assets.find((asset) => asset.displayItemId === active)?.layoutIndex ?? null);
      const navigation = this.invalidateNavigation();
      this.pendingNavigation = navigation;
      const current = () =>
        isCurrent() && scope === this.getFileActionScopeKey() && navigation === this.navigationGeneration;
      try {
        await this.session.refresh();
        if (!current()) return 'superseded';
        const { query, page, view, error } = this.session.getSnapshot();
        if (!query || !page || error) throw new Error(error ?? 'La vue ne peut pas être actualisée.');
        const restored = await this.ports.selection({
          queryId: query.queryId,
          expectedRevision: page.revision,
          ...view,
          selectedItemIds: selection.selectedLocationKeys,
          activeItemId: active,
          selectionAnchorItemId: selection.selectionAnchorLocationKey,
          fallbackIndex: fallback,
        });
        if (!current()) return 'superseded';
        if (
          focus &&
          restored.activeIndex !== null &&
          !page.items.some((item) => item.itemId === restored.activeItemId)
        ) {
          const window = createFocusPageRequest(restored.total, restored.activeIndex);
          await this.load(window);
        }
        if (!current()) return 'superseded';
        if (this.snapshot.session.error || this.snapshot.session.page?.revision !== restored.revision)
          throw new Error(this.snapshot.session.error ?? 'La sélection a changé pendant l’actualisation.');
        this.publish({
          ...this.snapshot,
          selection: {
            selectedLocationKeys: restored.selectedItemIds,
            selectedLocationKey: restored.activeItemId,
            selectionAnchorLocationKey: restored.selectionAnchorItemId,
          },
        });
        return focus && restored.activeItemId === null ? 'empty' : 'refreshed';
      } catch (cause: unknown) {
        if (current())
          this.publish({ ...this.snapshot, error: cause instanceof Error ? cause.message : String(cause) });
        throw cause;
      } finally {
        if (this.pendingNavigation === navigation) this.pendingNavigation = null;
      }
    };
  }
  async refresh(): Promise<void> {
    this.navigationGeneration += 1;
    this.refreshGeneration += 1;
    this.pendingNavigation = null;
    const work = this.session.refresh();
    this.refreshWork = work;
    try {
      await work;
    } finally {
      if (this.refreshWork === work) this.refreshWork = null;
    }
  }
  async setView(view: SourceQueryView): Promise<void> {
    if (JSON.stringify(view) !== JSON.stringify(this.snapshot.session.view)) {
      this.viewIntent += 1;
      this.bookmarkDisposition = 'write';
    }
    this.invalidateNavigation();
    this.navigationTarget = null;
    this.pendingNavigation = null;
    this.publish({ ...this.snapshot, orderedItemIds: [], returnView: null });
    await this.session.setView(view);
  }
  private beginSelection(): void {
    this.invalidateNavigation();
    if (this.pendingNavigation !== null) {
      this.pendingNavigation = null;
      this.session.cancelLoad();
    }
  }
  readonly select = (itemId: string | null, mode: AssetSelectionMode = 'replace'): void => {
    this.beginSelection();
    this.publishUserSelection({
      ...this.snapshot,
      selection: applyLocationSelection(this.selectionState(), itemId, mode),
    });
    if (mode !== 'activate') this.navigationTarget = null;
  };
  readonly selectSet = (ids: ReadonlyArray<string>, mode: 'replace' | 'add' = 'replace'): void => {
    this.beginSelection();
    this.publishUserSelection({
      ...this.snapshot,
      selection: applyLocationSet(this.selectionState(), ids, mode),
    });
  };
  readonly moveSelection = (delta: number, extend = false): void => {
    this.beginSelection();
    this.publishUserSelection({
      ...this.snapshot,
      selection: moveLocationSelection(this.selectionState(), delta, extend),
    });
  };
  readonly moveBoundary = (boundary: 'first' | 'last', extend = false): void => {
    this.beginSelection();
    this.publishUserSelection({
      ...this.snapshot,
      selection: moveLocationSelectionToBoundary(this.selectionState(), boundary, extend),
    });
  };
  readonly moveActive = (delta: number): void => {
    this.beginSelection();
    this.publishUserSelection({
      ...this.snapshot,
      selection: moveActiveLocationWithinSelection(this.selectionState(), delta),
    });
  };
  readonly moveActiveBoundary = (boundary: 'first' | 'last'): void => {
    this.beginSelection();
    this.publishUserSelection({
      ...this.snapshot,
      selection: moveActiveLocationToSelectionBoundary(this.selectionState(), boundary),
    });
  };
  readonly selectAll = (): void => {
    this.beginSelection();
    this.publishUserSelection({ ...this.snapshot, selection: selectAllAssets(this.selectionState()) });
  };
  acceptOrder(native: ViewportGridSnapshot): boolean {
    const page = this.snapshot.session.page;
    if (!page || native.total !== page.total || native.items.length !== page.total) return false;
    const indices = new Map(native.items.map((item) => [item.locationKey, item.layoutIndex]));
    if (page.items.some((item) => indices.get(item.itemId) !== item.asset.layoutIndex)) return false;
    const orderedItemIds = native.items
      .toSorted((a, b) => a.layoutIndex - b.layoutIndex)
      .map((item) => item.locationKey);
    this.reconcileOrder(orderedItemIds);
    return true;
  }
  acceptScene(context: ViewportSourceQueryContext): void {
    if (!this.snapshot.sceneReady && JSON.stringify(context) === JSON.stringify(this.snapshot.context))
      this.publish({ ...this.snapshot, sceneReady: true });
  }
  private reconcileOrder(orderedItemIds: ReadonlyArray<string>): void {
    const known = new Set(orderedItemIds);
    const current = this.snapshot.selection;
    let selectedLocationKeys = current.selectedLocationKeys.filter((id) => known.has(id));
    const fallback =
      current.selectedLocationKey && selectedLocationKeys.length === 0
        ? (orderedItemIds[
            Math.min(
              Math.max(this.snapshot.orderedItemIds.indexOf(current.selectedLocationKey), 0),
              orderedItemIds.length - 1,
            )
          ] ?? null)
        : null;
    if (fallback) selectedLocationKeys = [fallback];
    const selectedLocationKey =
      current.selectedLocationKey && known.has(current.selectedLocationKey)
        ? current.selectedLocationKey
        : (selectedLocationKeys[0] ?? null);
    this.publish({
      ...this.snapshot,
      orderedItemIds,
      selection: {
        selectedLocationKeys,
        selectedLocationKey,
        selectionAnchorLocationKey:
          current.selectionAnchorLocationKey && known.has(current.selectionAnchorLocationKey)
            ? current.selectionAnchorLocationKey
            : selectedLocationKey,
      },
    });
  }
  private viewReference(): SourceQueryReturnView {
    const activeItemId = this.snapshot.selection.selectedLocationKey;
    const resident = this.snapshot.assets.find((asset) => asset.displayItemId === activeItemId)?.layoutIndex;
    const ordered = activeItemId ? this.snapshot.orderedItemIds.indexOf(activeItemId) : -1;
    return {
      ...this.snapshot.session.view,
      activeItemId,
      activeIndex: resident ?? (ordered >= 0 ? ordered : null),
      pageOffset: this.snapshot.page?.offset ?? 0,
      windowLimit: Math.max(this.snapshot.page?.items.length ?? 512, 1),
      selectedItemIds: this.snapshot.selection.selectedLocationKeys,
      selectionAnchorItemId: this.snapshot.selection.selectionAnchorLocationKey,
    };
  }

  async activateSearchResult(input: {
    readonly itemId: string;
    readonly context: ViewportSourceQueryContext;
    readonly view: SourceQueryView;
    readonly wholeSources: boolean;
    readonly contextTotal: number;
    readonly isCurrent: () => boolean;
  }): Promise<boolean> {
    const before = this.snapshot;
    const query = before.session.query;
    if (
      !query ||
      !before.context ||
      before.session.loading ||
      before.error ||
      JSON.stringify(before.context) !== JSON.stringify(input.context)
    )
      return false;
    this.viewIntent += 1;
    const generation = this.generation;
    const navigation = this.invalidateNavigation();
    const current = () =>
      generation === this.generation &&
      navigation === this.navigationGeneration &&
      JSON.stringify(this.snapshot.context) === JSON.stringify(input.context) &&
      input.isCurrent();
    const items = await this.ports.items({
      queryId: query.queryId,
      expectedRevision: input.context.revision,
      ...input.view,
      itemIds: [input.itemId],
    });
    if (!current() || !items[0]) return false;
    // Resolve identity before loading the native bounded Photo window; never select an obsolete ordinal.
    const index = items[0].layoutIndex;
    if (index >= input.contextTotal) return false;
    const searchWindow = createFocusPageRequest(input.contextTotal, index);
    const page = await this.ports.page({
      queryId: query.queryId,
      expectedRevision: input.context.revision,
      ...input.view,
      ...searchWindow,
    });
    if (!current() || !page.items.some((item) => item.itemId === input.itemId)) return false;
    const returnView = input.wholeSources ? (before.returnView ?? this.viewReference()) : before.returnView;
    this.publish({ ...this.snapshot, orderedItemIds: [], returnView });
    this.session.acceptWindow(query, page, input.view);
    this.select(input.itemId);
    this.navigationTarget = index;
    return true;
  }

  async restoreSearchView(isCurrent: () => boolean): Promise<boolean> {
    this.viewIntent += 1;
    const reference = this.snapshot.returnView;
    const before = this.snapshot;
    if (!reference || !before.session.queryId) return false;
    const generation = this.generation;
    const navigation = this.invalidateNavigation();
    const current = () =>
      generation === this.generation &&
      navigation === this.navigationGeneration &&
      this.snapshot.returnView === reference &&
      isCurrent();
    try {
      const query = await this.ports.read(before.session.queryId);
      if (!current()) return false;
      const view = { filter: reference.filter, sort: reference.sort };
      let index = reference.activeIndex;
      let resolvedActive = false;
      if (reference.activeItemId) {
        try {
          const targets = await this.ports.items({
            queryId: query.queryId,
            expectedRevision: query.revision,
            ...view,
            itemIds: [reference.activeItemId],
          });
          index = targets[0]?.layoutIndex ?? index;
          resolvedActive = targets.length > 0;
        } catch {
          /* A removed target falls back to its saved ordinal in the original view. */
        }
        if (!current()) return false;
      }
      const window = { offset: reference.pageOffset, limit: reference.windowLimit ?? 512 };
      let page = await this.ports.page({
        queryId: query.queryId,
        expectedRevision: query.revision,
        ...view,
        ...window,
      });
      if (!current()) return false;
      if (page.total > 0 && page.offset >= page.total) {
        page = await this.ports.page({
          queryId: query.queryId,
          expectedRevision: query.revision,
          ...view,
          offset: Math.max(page.total - window.limit, 0),
          limit: window.limit,
        });
        if (!current()) return false;
      }
      const active = resolvedActive
        ? reference.activeItemId
        : (page.items.find((item) => item.itemId === reference.activeItemId)?.itemId ??
          (reference.activeItemId
            ? (page.items[Math.min(Math.max((index ?? 0) - page.offset, 0), page.items.length - 1)]?.itemId ??
              null)
            : null));
      this.publish({ ...this.snapshot, orderedItemIds: [], returnView: null });
      this.session.acceptWindow(query, page, view);
      const completeOrder = page.offset === 0 && page.items.length === page.total;
      const known = new Set(page.items.map((item) => item.itemId));
      const restoredIds = completeOrder
        ? reference.selectedItemIds.filter((id) => known.has(id))
        : reference.selectedItemIds;
      const restoredActive = active && restoredIds.includes(active) ? active : (restoredIds[0] ?? active);
      this.publish({
        ...this.snapshot,
        selection: {
          selectedLocationKey: restoredActive,
          selectedLocationKeys: restoredIds.length ? restoredIds : restoredActive ? [restoredActive] : [],
          selectionAnchorLocationKey: reference.selectionAnchorItemId ?? restoredActive,
        },
      });
      // A complete restored window already knows which saved identities still exist.
      // Reconcile after applying the bookmark so removed selections cannot be reintroduced.
      if (page.offset === 0 && page.items.length === page.total)
        this.reconcileOrder(page.items.map((item) => item.itemId));
      this.navigationTarget = null;
      return true;
    } catch (cause: unknown) {
      if (current())
        this.publish({
          ...this.snapshot,
          error: cause instanceof Error ? cause.message : String(cause),
        });
      return false;
    }
  }

  async navigateTo(index: number, wrap = false, mode: AssetSelectionMode = 'replace'): Promise<void> {
    const { page, queryId } = this.snapshot.session;
    if (!page || !queryId || page.total === 0 || this.snapshot.session.error) return;
    this.selectionIntent += 1;
    const target = wrap
      ? ((index % page.total) + page.total) % page.total
      : Math.min(Math.max(index, 0), page.total - 1);
    const generation = this.generation;
    const navigation = this.invalidateNavigation();
    this.navigationTarget = target;
    const loaded =
      this.snapshot.session.page === this.snapshot.page
        ? this.snapshot.assets.find((asset) => asset.layoutIndex === target)
        : undefined;
    if (loaded) {
      if (this.pendingNavigation !== null) {
        this.pendingNavigation = null;
        this.session.cancelLoad();
      }
      this.select(loaded.displayItemId ?? null, mode);
      this.navigationTarget = target;
      return;
    }
    const request = createFocusPageRequest(page.total, target);
    this.pendingNavigation = navigation;
    await this.session.load(request.offset, request.limit);
    if (this.pendingNavigation === navigation) this.pendingNavigation = null;
    if (generation !== this.generation || navigation !== this.navigationGeneration) return;
    const item = this.snapshot.session.page?.items.find((entry) => entry.asset.layoutIndex === target);
    if (item) {
      this.select(item.itemId, mode);
      this.navigationTarget = target;
    }
  }
  async navigate(delta: number, wrap = false): Promise<void> {
    const selected = this.snapshot.assets.find(
      (asset) => asset.displayItemId === this.snapshot.selection.selectedLocationKey,
    );
    const index = this.navigationTarget ?? selected?.layoutIndex ?? 0;
    await this.navigateTo(index + delta, wrap);
  }
  async resolveLocations(ids: ReadonlyArray<string>): Promise<ReadonlyArray<BrowseAsset>> {
    const { query, page, view } = this.snapshot.session;
    if (!query || !page || ids.length === 0) return [];
    const generation = this.generation;
    const result: BrowseAsset[] = [];
    for (let offset = 0; offset < ids.length; offset += 5000) {
      const request: SourceQueryItemsRequest = {
        queryId: query.queryId,
        expectedRevision: page.revision,
        ...view,
        itemIds: ids.slice(offset, offset + 5000),
      };
      // oxlint-disable-next-line eslint/no-await-in-loop -- Resolve bounded chunks under one catalogue revision before any mutation.
      const assets = await this.ports.items(request);
      if (
        generation !== this.generation ||
        this.snapshot.session.page?.revision !== page.revision ||
        this.snapshot.session.view !== view
      )
        throw new Error('La sélection a changé de contexte.');
      result.push(...assets);
    }
    return result;
  }
  async resolveSelection(ids: ReadonlyArray<string>): Promise<ReadonlyArray<BrowseAsset>> {
    const locations = await this.resolveLocations(ids);
    return [...new Map(locations.map((asset) => [asset.assetId, asset])).values()];
  }
  async load(request: Pick<SourceQueryPageRequest, 'offset' | 'limit'>): Promise<void> {
    await this.session.load(request.offset, request.limit);
  }
  private selectionState() {
    return {
      ...this.snapshot.selection,
      assets: this.snapshot.assets,
      orderedLocationKeys: this.snapshot.orderedItemIds,
    };
  }
  private publishUserSelection(snapshot: SourceQueryWorkspaceSnapshot): void {
    const before = this.snapshot.selection;
    const after = snapshot.selection;
    if (
      before.selectedLocationKey !== after.selectedLocationKey ||
      before.selectionAnchorLocationKey !== after.selectionAnchorLocationKey ||
      before.selectedLocationKeys.length !== after.selectedLocationKeys.length ||
      before.selectedLocationKeys.some((id, index) => id !== after.selectedLocationKeys[index])
    ) {
      this.selectionIntent += 1;
      this.bookmarkDisposition = 'write';
    }
    this.publish(snapshot);
  }
  private publish(snapshot: SourceQueryWorkspaceSnapshot): void {
    const failure = this.resumeFailure;
    if (failure) {
      if (failure.intent === this.resumeIntentKey()) snapshot = { ...snapshot, error: failure.message };
      else {
        this.resumeFailure = null;
        if (snapshot.error === failure.message) snapshot = { ...snapshot, error: snapshot.session.error };
      }
    }
    this.snapshot = snapshot;
    for (const listener of this.listeners) listener();
  }
}
