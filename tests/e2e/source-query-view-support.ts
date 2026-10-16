import { BrowseAssetSchema, SourceQuerySchema } from '@infinite-viewer/contracts';
import { Schema } from 'effect';

export const decodeSourceQueryView = Schema.decodeUnknownSync(
  Schema.Struct({
    query: SourceQuerySchema,
    assets: Schema.Array(Schema.Struct({ ...BrowseAssetSchema.fields, displayItemId: Schema.UUID })),
  }),
);
