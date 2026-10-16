import { Schema } from 'effect';

import { BrowseAssetSchema, BrowseClassificationFilterSchema, BrowseSortSchema } from './browse';
import { SourceScanDepthSchema, SourceScanGrantSchema } from './source-scan';

const SafeCount = Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER));
export const SourceFolderIntakeSchema = Schema.Struct({
  batchGrantId: Schema.UUID,
  viewerOpenRevision: SafeCount,
});
export type SourceFolderIntake = typeof SourceFolderIntakeSchema.Type;
export const SourceIntakeNoticeSchema = Schema.Union(
  Schema.Struct({ kind: Schema.Literal('folders'), intake: SourceFolderIntakeSchema }),
  Schema.Struct({ kind: Schema.Literal('rejected'), code: Schema.String }),
);
export type SourceIntakeNotice = typeof SourceIntakeNoticeSchema.Type;
const SourceIds = Schema.Array(Schema.UUID).pipe(
  Schema.maxItems(24),
  Schema.filter((ids) => new Set(ids.map((id) => id.toLowerCase())).size === ids.length),
);
export const SourceQueryMembershipSchema = SourceIds.pipe(Schema.minItems(1));

export const ChosenSourceSchema = Schema.Struct({
  rootId: Schema.UUID,
  name: Schema.String.pipe(
    Schema.filter(
      (name) => name.trim().length > 0 && Array.from(name.trim()).length <= 80 && !/\p{Cc}/u.test(name),
    ),
  ),
  position: SafeCount,
  chosenAtMs: Schema.Number.pipe(
    Schema.int(),
    Schema.between(-Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER),
  ),
  depth: SourceScanDepthSchema,
  available: Schema.Boolean,
});
export type ChosenSource = typeof ChosenSourceSchema.Type;

export const ChosenSourcesSchema = Schema.Array(ChosenSourceSchema).pipe(
  Schema.maxItems(24),
  Schema.filter(
    (sources) =>
      new Set(sources.map((source) => source.rootId.toLowerCase())).size === sources.length &&
      sources.every((source, index) => index === 0 || source.position > sources[index - 1]!.position),
  ),
);

export const SourceFolderBatchSchema = Schema.Struct({
  batchGrantId: Schema.UUID,
  sourceIds: SourceQueryMembershipSchema,
  chosenSources: ChosenSourcesSchema,
  scanGrants: Schema.Array(SourceScanGrantSchema).pipe(Schema.minItems(1), Schema.maxItems(24)),
}).pipe(
  Schema.filter(
    (batch) =>
      batch.sourceIds.length === batch.scanGrants.length &&
      new Set(batch.scanGrants.map((grant) => grant.folderGrantId.toLowerCase())).size ===
        batch.scanGrants.length &&
      batch.scanGrants.every(
        (grant, index) =>
          grant.rootId.toLowerCase() === batch.sourceIds[index]!.toLowerCase() &&
          grant.folderGrantId.toLowerCase() !== batch.batchGrantId.toLowerCase() &&
          batch.chosenSources.some(
            (source) =>
              source.rootId.toLowerCase() === grant.rootId.toLowerCase() && source.depth === grant.depth,
          ),
      ),
  ),
);
export type SourceFolderBatch = typeof SourceFolderBatchSchema.Type;

export const SourceRemovalSchema = Schema.Struct({
  rootId: Schema.UUID,
  removed: Schema.Boolean,
  watchStopped: Schema.Boolean,
  cancelledScanCount: Schema.Number.pipe(Schema.int(), Schema.between(0, 48)),
  discardedGrantCount: Schema.Number.pipe(Schema.int(), Schema.between(0, 1_024)),
  chosenSources: ChosenSourcesSchema,
}).pipe(
  Schema.filter(
    (result) =>
      result.chosenSources.every((source) => source.rootId.toLowerCase() !== result.rootId.toLowerCase()) &&
      (result.removed ||
        (!result.watchStopped && result.cancelledScanCount === 0 && result.discardedGrantCount === 0)),
  ),
);
export type SourceRemoval = typeof SourceRemovalSchema.Type;

export const SourceQuerySchema = Schema.Struct({
  queryId: Schema.UUID,
  revision: SafeCount,
  sourceIds: SourceIds,
}).pipe(
  Schema.filter((query) => query.sourceIds.every((id) => id.toLowerCase() !== query.queryId.toLowerCase())),
);
export type SourceQuery = typeof SourceQuerySchema.Type;

export const SourceQueryItemSchema = Schema.Struct({
  itemId: Schema.UUID,
  asset: Schema.Struct({ ...BrowseAssetSchema.fields, assetId: Schema.UUID, rootId: Schema.UUID }),
});
export type SourceQueryItem = typeof SourceQueryItemSchema.Type;

export const SourceQueryPageSchema = Schema.Struct({
  queryId: Schema.UUID,
  revision: SafeCount,
  offset: SafeCount,
  total: SafeCount,
  catalogTotal: SafeCount,
  items: Schema.Array(SourceQueryItemSchema).pipe(Schema.maxItems(5_000)),
}).pipe(
  Schema.filter(
    (page) =>
      page.total <= page.catalogTotal &&
      (page.items.length === 0 || page.offset + page.items.length <= page.total) &&
      new Set(page.items.map((item) => item.itemId.toLowerCase())).size === page.items.length &&
      new Set(page.items.map((item) => item.asset.locationKey.toLowerCase())).size === page.items.length &&
      page.items.every(
        (item, index) =>
          item.asset.layoutIndex === page.offset + index &&
          item.asset.rootId.toLowerCase() !== page.queryId.toLowerCase() &&
          item.asset.canvasRect === null,
      ),
  ),
);
export type SourceQueryPage = typeof SourceQueryPageSchema.Type;

export const SourceQueryPageRequestSchema = Schema.Struct({
  queryId: Schema.UUID,
  expectedRevision: SafeCount,
  filter: BrowseClassificationFilterSchema,
  sort: BrowseSortSchema,
  offset: SafeCount,
  limit: Schema.Number.pipe(Schema.int(), Schema.between(1, 5_000)),
});
export type SourceQueryPageRequest = typeof SourceQueryPageRequestSchema.Type;

export const SourceQuerySearchRequestSchema = Schema.Struct({
  ...SourceQueryPageRequestSchema.fields,
  query: Schema.String.pipe(
    Schema.minLength(2),
    Schema.maxLength(512),
    Schema.filter((value) => value.trim().length >= 2 && new TextEncoder().encode(value).length <= 512),
  ),
  limit: Schema.Number.pipe(Schema.int(), Schema.between(1, 100)),
});
export type SourceQuerySearchRequest = typeof SourceQuerySearchRequestSchema.Type;

export const SourceQuerySearchPageSchema = Schema.Struct({
  queryId: Schema.UUID,
  revision: SafeCount,
  query: Schema.String,
  offset: SafeCount,
  total: SafeCount,
  contextTotal: SafeCount,
  catalogTotal: SafeCount,
  items: Schema.Array(SourceQueryItemSchema).pipe(Schema.maxItems(100)),
}).pipe(
  Schema.filter(
    (page) =>
      page.total <= page.contextTotal &&
      page.contextTotal <= page.catalogTotal &&
      (page.items.length === 0 || page.offset + page.items.length <= page.total) &&
      new Set(page.items.map((item) => item.itemId.toLowerCase())).size === page.items.length &&
      new Set(page.items.map((item) => item.asset.locationKey.toLowerCase())).size === page.items.length &&
      new Set(page.items.map((item) => item.asset.layoutIndex)).size === page.items.length &&
      page.items.every(
        (item) =>
          item.asset.layoutIndex < page.contextTotal &&
          item.asset.rootId.toLowerCase() !== page.queryId.toLowerCase() &&
          item.asset.canvasRect === null,
      ),
  ),
);
export type SourceQuerySearchPage = typeof SourceQuerySearchPageSchema.Type;

export const SourceQueryItemIdsSchema = Schema.Array(Schema.UUID).pipe(
  Schema.minItems(1),
  Schema.maxItems(5_000),
  Schema.filter((ids) => new Set(ids.map((id) => id.toLowerCase())).size === ids.length),
);

export const SourceQueryItemsRequestSchema = Schema.Struct({
  queryId: Schema.UUID,
  expectedRevision: SafeCount,
  filter: BrowseClassificationFilterSchema,
  sort: BrowseSortSchema,
  itemIds: SourceQueryItemIdsSchema,
});
export type SourceQueryItemsRequest = typeof SourceQueryItemsRequestSchema.Type;

export const SourceQueryItemsSchema = Schema.Struct({
  queryId: Schema.UUID,
  revision: SafeCount,
  items: Schema.Array(SourceQueryItemSchema).pipe(Schema.minItems(1), Schema.maxItems(5_000)),
}).pipe(
  Schema.filter(
    (response) =>
      new Set(response.items.map((item) => item.itemId.toLowerCase())).size === response.items.length &&
      new Set(response.items.map((item) => item.asset.locationKey.toLowerCase())).size ===
        response.items.length &&
      new Set(response.items.map((item) => item.asset.layoutIndex)).size === response.items.length &&
      response.items.every(
        (item) =>
          item.asset.layoutIndex !== null &&
          item.asset.rootId.toLowerCase() !== response.queryId.toLowerCase() &&
          item.asset.canvasRect === null,
      ),
  ),
);
export type SourceQueryItems = typeof SourceQueryItemsSchema.Type;

const SourceSelectionIds = Schema.Array(Schema.UUID).pipe(
  Schema.maxItems(50_000),
  Schema.filter((ids) => new Set(ids.map((id) => id.toLowerCase())).size === ids.length),
);
export const SourceQuerySelectionRequestSchema = Schema.Struct({
  queryId: Schema.UUID,
  expectedRevision: SafeCount,
  filter: BrowseClassificationFilterSchema,
  sort: BrowseSortSchema,
  selectedItemIds: SourceSelectionIds,
  activeItemId: Schema.NullOr(Schema.UUID),
  selectionAnchorItemId: Schema.NullOr(Schema.UUID),
  fallbackIndex: Schema.NullOr(SafeCount),
});
export type SourceQuerySelectionRequest = typeof SourceQuerySelectionRequestSchema.Type;
export const SourceQuerySelectionSchema = Schema.Struct({
  queryId: Schema.UUID,
  revision: SafeCount,
  total: SafeCount,
  selectedItemIds: SourceSelectionIds,
  activeItemId: Schema.NullOr(Schema.UUID),
  activeIndex: Schema.NullOr(SafeCount),
  selectionAnchorItemId: Schema.NullOr(Schema.UUID),
}).pipe(
  Schema.filter(
    (value) =>
      value.selectedItemIds.length <= value.total &&
      (value.activeItemId === null) === (value.activeIndex === null) &&
      (value.selectedItemIds.length === 0) === (value.activeItemId === null) &&
      (value.activeIndex === null || value.activeIndex < value.total) &&
      (value.activeItemId === null ||
        value.selectedItemIds.some((id) => id.toLowerCase() === value.activeItemId!.toLowerCase())),
  ),
);
export type SourceQuerySelection = typeof SourceQuerySelectionSchema.Type;

export const SourceQueryReturnViewSchema = Schema.Struct({
  filter: BrowseClassificationFilterSchema,
  sort: BrowseSortSchema,
  activeItemId: Schema.NullOr(Schema.UUID),
  activeIndex: Schema.NullOr(SafeCount),
  pageOffset: SafeCount,
  windowLimit: Schema.optional(Schema.Number.pipe(Schema.int(), Schema.between(1, 5_000))),
  selectedItemIds: Schema.Array(Schema.UUID).pipe(
    Schema.maxItems(50_000),
    Schema.filter((ids) => new Set(ids.map((id) => id.toLowerCase())).size === ids.length),
  ),
  selectionAnchorItemId: Schema.NullOr(Schema.UUID),
});
export type SourceQueryReturnView = typeof SourceQueryReturnViewSchema.Type;

export const SourceQueryResumeSchema = Schema.Struct({
  version: Schema.Literal(1),
  queryId: Schema.UUID,
  filter: BrowseClassificationFilterSchema,
  sort: BrowseSortSchema,
  activeItemId: Schema.NullOr(Schema.UUID),
  activeIndex: Schema.NullOr(SafeCount),
  pageOffset: SafeCount,
  layout: Schema.Literal('grid', 'focus'),
  windowLimit: Schema.optional(Schema.Number.pipe(Schema.int(), Schema.between(1, 5_000))),
  selectedItemIds: Schema.optional(SourceSelectionIds),
  selectionAnchorItemId: Schema.optional(Schema.NullOr(Schema.UUID)),
  returnView: Schema.optional(SourceQueryReturnViewSchema),
});
export type SourceQueryResume = typeof SourceQueryResumeSchema.Type;
