import { Schema } from 'effect';
import { ScanFolderResultSchema } from './browse';

export const SourceScanDepthSchema = Schema.Literal('direct', 'recursive');
export type SourceScanDepth = typeof SourceScanDepthSchema.Type;

export const SourceScanSettingsSchema = Schema.Struct({
  rootId: Schema.UUID,
  depth: SourceScanDepthSchema,
});
export type SourceScanSettings = typeof SourceScanSettingsSchema.Type;

export const SourceScanGrantSchema = Schema.Struct({
  rootId: Schema.UUID,
  depth: SourceScanDepthSchema,
  folderGrantId: Schema.UUID,
});
export type SourceScanGrant = typeof SourceScanGrantSchema.Type;

export const SourceScanRequestSchema = Schema.Struct({
  rootId: Schema.UUID,
  scanId: Schema.UUID,
  folderGrantId: Schema.UUID,
});
export type SourceScanRequest = typeof SourceScanRequestSchema.Type;

export const SourceScanResultSchema = Schema.Struct({
  generationId: Schema.UUID,
  result: Schema.Struct({ ...ScanFolderResultSchema.fields, rootId: Schema.UUID }),
});
export type SourceScanResult = typeof SourceScanResultSchema.Type;

export const SourceScanStateSchema = Schema.Struct({
  rootId: Schema.NullOr(Schema.UUID),
  scanId: Schema.UUID,
  generationId: Schema.UUID,
  state: Schema.Literal('queued', 'running', 'cancelling'),
});
export type SourceScanState = typeof SourceScanStateSchema.Type;

export const SourceScanStatesSchema = Schema.Array(SourceScanStateSchema).pipe(
  Schema.maxItems(48),
  Schema.filter((requests) => {
    const roots = new Map<string, number>();
    for (const request of requests) {
      if (request.rootId !== null) {
        const id = request.rootId.toLowerCase();
        roots.set(id, (roots.get(id) ?? 0) + 1);
      }
    }
    return (
      new Set(requests.map((request) => request.scanId.toLowerCase())).size === requests.length &&
      new Set(requests.map((request) => request.generationId.toLowerCase())).size === requests.length &&
      Array.from(roots.values()).every((count) => count <= 2)
    );
  }),
);

export const SourceScanCancellationSchema = Schema.Struct({
  rootId: Schema.UUID,
  requests: SourceScanStatesSchema.pipe(Schema.maxItems(2)),
  discardedGrantCount: Schema.Number.pipe(Schema.int(), Schema.between(0, 1024)),
}).pipe(
  Schema.filter((cancellation) =>
    cancellation.requests.every(
      (request) =>
        request.rootId?.toLowerCase() === cancellation.rootId.toLowerCase() && request.state === 'cancelling',
    ),
  ),
);
export type SourceScanCancellation = typeof SourceScanCancellationSchema.Type;
