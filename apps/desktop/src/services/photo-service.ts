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
  if (!hasTauriRuntime()) return { trashed: false, canUndo: false };
  return invoke<PhotoTrashResult>(PHOTO_COMMANDS.moveToTrash, { payload });
}

export async function undoLastTrash(): Promise<PhotoUndoTrashResult> {
  if (!hasTauriRuntime()) return { restored: false };
  return invoke<PhotoUndoTrashResult>(PHOTO_COMMANDS.undoTrash);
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

interface PhotoServiceE2EAdapter {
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
