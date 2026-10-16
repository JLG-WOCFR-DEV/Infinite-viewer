import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';
import type { PhotoSelectionPayload } from '@infinite-viewer/contracts';

const PlaybackSchema = Schema.NullOr(
  Schema.Struct({
    frame: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
    frames: Schema.Number.pipe(Schema.int(), Schema.positive()),
    playing: Schema.Boolean,
    speed: Schema.Literal(0.25, 0.5, 1, 2, 4),
    width: Schema.Number.pipe(Schema.int(), Schema.positive()),
    height: Schema.Number.pipe(Schema.int(), Schema.positive()),
  }),
);
export type PhotoPlayback = typeof PlaybackSchema.Type;
export type PlaybackAction = 'snapshot' | 'play' | 'pause' | 'seek' | 'speed' | 'stop';

async function request(command: string, args: Record<string, unknown>): Promise<PhotoPlayback> {
  if (!window.__TAURI_INTERNALS__) return null;
  return Effect.runPromise(
    Effect.tryPromise({
      try: () => invoke<unknown>(command, args),
      catch: (cause) => new Error(String(cause)),
    }).pipe(Effect.flatMap(Schema.decodeUnknown(PlaybackSchema))),
  );
}
export function startPhotoPlayback(payload: PhotoSelectionPayload): Promise<PhotoPlayback> {
  return request('photo_playback_start', { payload });
}
export function controlPhotoPlayback(
  action: PlaybackAction,
  value: number | null = null,
): Promise<PhotoPlayback> {
  return request('photo_playback_action', { action, value });
}
