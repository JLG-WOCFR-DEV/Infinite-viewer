import {
  DEFAULT_BROWSE_SORT,
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  type BrowseClassificationFilter,
  type BrowseSort,
  type SourceQuery,
  type SourceQueryPage,
  type SourceQueryPageRequest,
  type ViewportSourceQueryContext,
} from '@infinite-viewer/contracts';

import { SourceQueryNotFoundError } from './source-query-error';

export interface SourceQueryReader {
  readonly read: (queryId: string) => Promise<SourceQuery>;
  readonly page: (request: SourceQueryPageRequest) => Promise<SourceQueryPage>;
}

export interface SourceQueryView {
  readonly filter: BrowseClassificationFilter;
  readonly sort: BrowseSort;
}

export interface SourceQuerySessionSnapshot {
  readonly queryId: string | null;
  readonly query: SourceQuery | null;
  readonly page: SourceQueryPage | null;
  readonly view: SourceQueryView;
  readonly loading: boolean;
  readonly error: string | null;
}

const DEFAULT_VIEW: SourceQueryView = {
  filter: EMPTY_BROWSE_CLASSIFICATION_FILTER,
  sort: DEFAULT_BROWSE_SORT,
};

/** Domain snapshots stay outside Zustand; UI selection and chrome remain separate. */
export class SourceQuerySession {
  private generation = 0;
  private missingQueryId: string | null = null;
  private windowLimit = 512;
  private readonly listeners = new Set<() => void>();
  private snapshot: SourceQuerySessionSnapshot = {
    queryId: null,
    query: null,
    page: null,
    view: DEFAULT_VIEW,
    loading: false,
    error: null,
  };

  constructor(private readonly reader: SourceQueryReader) {}

  readonly getMissingQueryId = (): string | null => this.missingQueryId;
  readonly getSnapshot = (): SourceQuerySessionSnapshot => this.snapshot;
  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  close(): void {
    this.missingQueryId = null;
    this.generation += 1;
    this.windowLimit = 512;
    this.publish({ queryId: null, query: null, page: null, view: DEFAULT_VIEW, loading: false, error: null });
  }

  async open(queryId: string, view: SourceQueryView = DEFAULT_VIEW, limit = 512): Promise<void> {
    this.generation += 1;
    this.publish({ queryId, query: null, page: null, view, loading: false, error: null });
    await this.load(0, limit);
  }

  /** Adopt a validated native window under its exact header and view. */
  acceptWindow(query: SourceQuery, page: SourceQueryPage, view: SourceQueryView): void {
    if (query.queryId !== page.queryId || query.revision !== page.revision)
      throw new Error('La page concerne une autre révision.');
    this.generation += 1;
    this.missingQueryId = null;
    this.windowLimit = Math.max(page.items.length, 1);
    this.publish({ queryId: query.queryId, query, page, view, loading: false, error: null });
  }

  async refresh(): Promise<void> {
    const page = this.snapshot.page;
    await this.load(page?.offset ?? 0, this.windowLimit);
  }

  cancelLoad(): void {
    this.generation += 1;
    this.publish({ ...this.snapshot, loading: false });
  }

  async setView(view: SourceQueryView): Promise<void> {
    this.generation += 1;
    this.publish({ ...this.snapshot, view, page: null, error: null });
    await this.load(0, this.windowLimit);
  }

  async load(offset: number, limit: number): Promise<void> {
    const { queryId, view } = this.snapshot;
    if (queryId === null) return;
    this.windowLimit = limit;
    this.missingQueryId = null;
    const generation = ++this.generation;
    this.publish({ ...this.snapshot, loading: true, error: null });
    try {
      const query = await this.reader.read(queryId);
      if (generation !== this.generation) return;
      let page = await this.reader.page({
        queryId,
        expectedRevision: query.revision,
        ...view,
        offset,
        limit,
      });
      if (generation !== this.generation) return;
      if (page.total > 0 && offset >= page.total) {
        page = await this.reader.page({
          queryId,
          expectedRevision: query.revision,
          ...view,
          offset: Math.max(page.total - limit, 0),
          limit,
        });
        if (generation !== this.generation) return;
      }
      this.publish({ queryId, query, page, view, loading: false, error: null });
    } catch (cause: unknown) {
      if (generation !== this.generation) return;
      this.missingQueryId =
        cause instanceof SourceQueryNotFoundError && cause.queryId.toLowerCase() === queryId.toLowerCase()
          ? queryId
          : null;
      // A rejected revision is surfaced; a mutation/watch event can request a fresh snapshot.
      this.publish({
        ...this.snapshot,
        loading: false,
        error: cause instanceof Error ? cause.message : String(cause),
      });
    }
  }

  private publish(snapshot: SourceQuerySessionSnapshot): void {
    this.snapshot = snapshot;
    for (const listener of this.listeners) listener();
  }
}

export function sourceQueryViewportContext(
  snapshot: SourceQuerySessionSnapshot,
): ViewportSourceQueryContext | null {
  if (!snapshot.query || !snapshot.page || snapshot.loading || snapshot.error) return null;
  return { queryId: snapshot.query.queryId, revision: snapshot.page.revision, ...snapshot.view };
}
