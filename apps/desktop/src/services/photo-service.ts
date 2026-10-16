import type {
  BrowseAsset,
  PhotoFullscreenState,
  PhotoInspectInfo,
  PhotoSelectionPayload,
  PhotoTrashResult,
  PhotoUndoTrashResult,
} from '@infinite-viewer/contracts';
import { PHOTO_COMMANDS } from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { Effect, Schema } from 'effect';
import {
  PhotoSelectionPayloadSchema,
  PhotoTrashResultSchema,
  PhotoUndoTrashResultSchema,
} from '@infinite-viewer/contracts';

import { isE2EMode } from '../e2e-mode';

export function photoSelectionPayload(
  asset: Pick<BrowseAsset, 'assetId' | 'locationKey'> | null | undefined,
): PhotoSelectionPayload | null {
  if (!asset) return null;
  return { assetId: asset.assetId, locationKey: asset.locationKey };
}

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

export async function toggleNativeFullscreen(): Promise<PhotoFullscreenState> {
  if (!hasTauriRuntime()) return { fullscreen: false };
  return invoke<PhotoFullscreenState>(PHOTO_COMMANDS.toggleFullscreen);
}

export async function revealInFileManager(payload: PhotoSelectionPayload): Promise<void> {
  if (!hasTauriRuntime()) return;
  await invoke(PHOTO_COMMANDS.revealInFileManager, { payload });
}

export async function copySelectionPath(payload: PhotoSelectionPayload): Promise<void> {
  if (!hasTauriRuntime()) return;
  await invoke(PHOTO_COMMANDS.copyPath, { payload });
}

export async function openSelectionDefault(payload: PhotoSelectionPayload): Promise<void> {
  if (!hasTauriRuntime()) return;
  await invoke(PHOTO_COMMANDS.openDefault, { payload });
}

export async function openSelectionWith(payload: PhotoSelectionPayload): Promise<void> {
  if (!hasTauriRuntime()) return;
  await invoke(PHOTO_COMMANDS.openWith, { payload });
}

export async function moveSelectionToTrash(payload: PhotoSelectionPayload): Promise<PhotoTrashResult> {
  return Effect.runPromise(
    Effect.gen(function* () {
      const selection = yield* Schema.decodeUnknown(PhotoSelectionPayloadSchema)(payload);
      const raw = yield* Effect.tryPromise({
        try: () =>
          hasTauriRuntime()
            ? invoke<unknown>(PHOTO_COMMANDS.moveToTrash, { payload: selection })
            : (e2eAdapter?.moveToTrash?.(selection) ?? Promise.resolve({ trashed: false, canUndo: false })),
        catch: (cause) => new Error('La mise à la corbeille a échoué.', { cause }),
      });
      return yield* Schema.decodeUnknown(PhotoTrashResultSchema)(raw);
    }),
  );
}

export async function undoLastTrash(): Promise<PhotoUndoTrashResult> {
  return Effect.runPromise(
    Effect.gen(function* () {
      const raw = yield* Effect.tryPromise({
        try: () =>
          hasTauriRuntime()
            ? invoke<unknown>(PHOTO_COMMANDS.undoTrash)
            : (e2eAdapter?.undoTrash?.() ?? Promise.resolve({ restored: false })),
        catch: (cause) => new Error('La restauration a échoué.', { cause }),
      });
      return yield* Schema.decodeUnknown(PhotoUndoTrashResultSchema)(raw);
    }),
  );
}

export const EMPTY_PHOTO_INSPECT_INFO: PhotoInspectInfo = {
  fileSizeBytes: 0,
  modifiedAtMs: null,
  takenAt: null,
  camera: null,
  lens: null,
  focalLength: null,
  aperture: null,
  shutter: null,
  iso: null,
  colorProfile: null,
  histogram: null,
};

export type PhotoFileAction =
  | 'copyImage'
  | 'copyName'
  | 'copyFile'
  | 'copyPath'
  | 'revealInFileManager'
  | 'openDefault'
  | 'openWith';

export async function runPhotoFileAction(
  action: PhotoFileAction,
  payload: PhotoSelectionPayload,
): Promise<void> {
  await Effect.runPromise(
    Schema.decodeUnknown(PhotoSelectionPayloadSchema)(payload).pipe(
      Effect.flatMap((selection) =>
        Effect.tryPromise({
          try: async () => {
            if (hasTauriRuntime()) {
              await invoke(PHOTO_COMMANDS[action], { payload: selection });
              return;
            }
            if (e2eAdapter?.fileAction) return e2eAdapter.fileAction(action, selection);
            throw new Error('File actions require the desktop application');
          },
          catch: (cause) => (cause instanceof Error ? cause : new Error('L’action fichier a échoué')),
        }),
      ),
    ),
  );
}

interface PhotoServiceE2EAdapter {
  readonly moveToTrash?: (payload: PhotoSelectionPayload) => Promise<unknown>;
  readonly undoTrash?: () => Promise<unknown>;
  readonly fileAction?: (action: PhotoFileAction, payload: PhotoSelectionPayload) => Promise<void>;
  readonly inspectSelection?: (payload: PhotoSelectionPayload) => Promise<PhotoInspectInfo>;
}

let e2eAdapter: PhotoServiceE2EAdapter | null = null;

export function installPhotoServiceE2EAdapter(adapter: PhotoServiceE2EAdapter | null): void {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  ) {
    throw new Error('The photo test adapter is only available in an E2E build.');
  }
  e2eAdapter = adapter;
}

export async function inspectSelection(payload: PhotoSelectionPayload): Promise<PhotoInspectInfo> {
  if (e2eAdapter?.inspectSelection) return e2eAdapter.inspectSelection(payload);
  if (!hasTauriRuntime()) return EMPTY_PHOTO_INSPECT_INFO;
  return invoke<PhotoInspectInfo>(PHOTO_COMMANDS.inspectInfo, { payload });
}
