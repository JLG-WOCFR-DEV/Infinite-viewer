import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';
import type { PhotoSelectionPayload } from '@infinite-viewer/contracts';

const ColorSchema = Schema.Tuple(
  Schema.Number.pipe(Schema.int(), Schema.between(-4000, 4000)),
  Schema.Number.pipe(Schema.int(), Schema.between(0, 2000)),
  Schema.Number.pipe(Schema.int(), Schema.between(0, 2000)),
);
export type PhotoColor = typeof ColorSchema.Type;
export const NEUTRAL_PHOTO_COLOR: PhotoColor = [0, 1000, 1000];
const ExportSchema = Schema.NullOr(
  Schema.Struct({
    width: Schema.Number.pipe(Schema.int(), Schema.positive()),
    height: Schema.Number.pipe(Schema.int(), Schema.positive()),
    fileName: Schema.String,
  }),
);
export type PhotoExportResult = typeof ExportSchema.Type;

async function request(command: string, args: Record<string, unknown>): Promise<unknown> {
  if (!window.__TAURI_INTERNALS__) throw new Error('Cette action nécessite l’application desktop');
  return Effect.runPromise(
    Effect.tryPromise({
      try: () => invoke<unknown>(command, args),
      catch: (cause) => new Error(String(cause)),
    }),
  );
}
export async function readPhotoColor(payload: PhotoSelectionPayload): Promise<PhotoColor> {
  if (!window.__TAURI_INTERNALS__) return NEUTRAL_PHOTO_COLOR;
  return Schema.decodeUnknownPromise(ColorSchema)(await request('photo_edit_read', { payload }));
}
export async function previewPhotoColor(payload: PhotoSelectionPayload, color: PhotoColor): Promise<void> {
  await Schema.decodeUnknownPromise(ColorSchema)(color);
  await request('photo_edit_preview', { payload, color });
}
export async function savePhotoColor(payload: PhotoSelectionPayload, color: PhotoColor): Promise<void> {
  await Schema.decodeUnknownPromise(ColorSchema)(color);
  await request('photo_edit_save', { payload, color });
}
export async function exportPhotoCopy(payload: PhotoSelectionPayload): Promise<PhotoExportResult> {
  return Schema.decodeUnknownPromise(ExportSchema)(await request('photo_export_copy', { payload }));
}
