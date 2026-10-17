import {
  ApplicationCloseSnapshotSchema,
  APPLICATION_CLOSE_EVENT,
  type ApplicationCloseSnapshot,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Effect, Either, Schema } from 'effect';
import { isE2EMode } from '../e2e-mode';

interface CloseAdapter {
  read: () => Promise<unknown>;
  decide: (requestId: string, approved: boolean) => Promise<void>;
  retry: (target: 'window' | 'application') => Promise<void>;
  subscribe: (receive: (notice: ApplicationCloseSnapshot) => void) => Promise<() => void>;
}
let adapter: CloseAdapter | null = null;
export function installApplicationCloseE2EAdapter(value: CloseAdapter) {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('Close fixtures require an E2E build.');
  if (window.__TAURI_INTERNALS__ === undefined) adapter = value;
}

export const applicationCloseAvailable = () =>
  (typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined) || adapter !== null;
export const readApplicationClose = () =>
  Effect.runPromise(
    Effect.tryPromise(() => (adapter ? adapter.read() : invoke<unknown>('app_close_read'))).pipe(
      Effect.flatMap(Schema.decodeUnknown(ApplicationCloseSnapshotSchema)),
    ),
  );
export const decideApplicationClose = (requestId: string, approved: boolean) =>
  Effect.runPromise(
    Effect.tryPromise(() =>
      adapter
        ? adapter.decide(requestId, approved)
        : invoke<void>('app_close_decide', { requestId, approved }),
    ),
  );
export const retryApplicationClose = (target: 'window' | 'application') =>
  Effect.runPromise(
    Effect.tryPromise(() => (adapter ? adapter.retry(target) : invoke<void>('app_close_retry', { target }))),
  );
export const subscribeApplicationClose = (receive: (snapshot: ApplicationCloseSnapshot) => void) =>
  Effect.runPromise(
    Effect.tryPromise(() =>
      adapter
        ? adapter.subscribe(receive)
        : listen<unknown>(APPLICATION_CLOSE_EVENT, ({ payload }) => {
            const decoded = Schema.decodeUnknownEither(ApplicationCloseSnapshotSchema)(payload);
            if (Either.isRight(decoded)) receive(decoded.right);
          }),
    ),
  );
