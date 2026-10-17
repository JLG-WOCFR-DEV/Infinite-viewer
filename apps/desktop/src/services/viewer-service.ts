import type { ViewerSessionPage, ViewerSessionRetirement } from '@infinite-viewer/contracts';
import {
  VIEWER_COMMANDS,
  VIEWER_EVENTS,
  ViewerSessionPageSchema,
  ViewerSessionRetirementSchema,
} from '@infinite-viewer/contracts';
import { Effect, Schema } from 'effect';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

export async function retireViewerSession(
  expectedOpenRevision?: number,
): Promise<ViewerSessionRetirement | null> {
  if (!hasTauriRuntime()) return null;
  return Effect.runPromise(
    Effect.gen(function* () {
      if (expectedOpenRevision !== undefined)
        yield* Schema.decodeUnknown(
          Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER)),
        )(expectedOpenRevision);
      const payload = yield* Effect.tryPromise({
        try: () => invoke<unknown>(VIEWER_COMMANDS.retire, { expectedOpenRevision }),
        catch: (cause) => new Error(String(cause)),
      });
      return yield* Schema.decodeUnknown(ViewerSessionRetirementSchema)(payload);
    }),
  );
}

function decodePage(payload: unknown): ViewerSessionPage {
  return Schema.decodeUnknownSync(ViewerSessionPageSchema)(payload);
}

export async function chooseViewerImage(): Promise<ViewerSessionPage | null> {
  if (!hasTauriRuntime()) return null;
  const payload = await invoke<unknown>(VIEWER_COMMANDS.chooseImage);
  if (payload === null) return null;
  return decodePage(payload);
}

export async function readViewerSnapshot(): Promise<ViewerSessionPage | null> {
  if (!hasTauriRuntime()) return null;
  const payload = await invoke<unknown>(VIEWER_COMMANDS.snapshot);
  if (payload === null) return null;
  return decodePage(payload);
}

export async function consumePendingViewerOpen(): Promise<ViewerSessionPage | null> {
  if (!hasTauriRuntime()) return null;
  const payload = await invoke<unknown>(VIEWER_COMMANDS.consumePending);
  if (payload === null) return null;
  return decodePage(payload);
}

export async function navigateViewer(
  command: 'previous' | 'next' | 'first' | 'last',
  contentRevision: number,
): Promise<ViewerSessionPage> {
  const payload = await invoke<unknown>(VIEWER_COMMANDS.navigate, { command, contentRevision });
  return decodePage(payload);
}

export async function setViewerWrap(wrap: boolean): Promise<ViewerSessionPage | null> {
  if (!hasTauriRuntime()) return null;
  const payload = await invoke<unknown>(VIEWER_COMMANDS.setWrap, { wrap });
  if (payload === null) return null;
  return decodePage(payload);
}

export async function subscribeViewerSession(onPage: (page: ViewerSessionPage) => void): Promise<() => void> {
  if (!hasTauriRuntime()) return () => undefined;
  return listen<unknown>(VIEWER_EVENTS.snapshot, (event) => {
    Effect.runSync(
      Schema.decodeUnknown(ViewerSessionPageSchema)(event.payload).pipe(
        Effect.match({
          onFailure: () => console.warn('Invalid viewer publication ignored'),
          onSuccess: onPage,
        }),
      ),
    );
  });
}
