import type { BrowseAsset, RenameExecutionResult, RenamePreviewResult, ScanIssue } from '@atlas/contracts';

import { installLibraryServiceE2EAdapter } from './services/library-service';
import { installRenameServiceE2EAdapter } from './services/rename-service';
import { useLibraryStore } from './stores/use-library-store';

interface E2ELibraryPayload {
  readonly rootId: string;
  readonly rootPath: string;
  readonly total: number;
  readonly offset: number;
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly issues?: ReadonlyArray<ScanIssue>;
}

interface E2ERenameScenario {
  readonly preview: RenamePreviewResult;
  readonly execution: RenameExecutionResult;
  readonly executionDelayMs?: number;
  readonly undo?: {
    readonly preview: RenamePreviewResult;
    readonly execution: RenameExecutionResult;
    readonly executionDelayMs?: number;
  };
}

interface InfiniteViewerE2EBridge {
  readonly hydrateLibrary: (payload: E2ELibraryPayload) => void;
  readonly installRenameScenario: (scenario: E2ERenameScenario | null) => void;
  readonly selectLocation: (locationKey: string) => void;
}

declare global {
  interface Window {
    infiniteViewerE2E?: InfiniteViewerE2EBridge;
  }
}

export function installE2EBridge(): void {
  let catalogRootId: string | null = null;
  let catalogAssets: ReadonlyArray<BrowseAsset> = [];
  const sortedCatalogAssets = () =>
    catalogAssets
      .toSorted((left, right) => {
        if (left.relativePath !== right.relativePath) return left.relativePath < right.relativePath ? -1 : 1;
        return left.locationKey.localeCompare(right.locationKey);
      })
      .map((asset, layoutIndex) => ({ ...asset, layoutIndex }));

  installLibraryServiceE2EAdapter({
    browsePage: async (rootId, offset, limit) => {
      const assets = rootId === catalogRootId ? sortedCatalogAssets() : [];
      return { rootId, offset, total: assets.length, assets: assets.slice(offset, offset + limit) };
    },
    browseLocations: async (rootId, locationKeys) => {
      const requested = new Set(locationKeys);
      const assets = rootId === catalogRootId ? sortedCatalogAssets() : [];
      return {
        rootId,
        total: assets.length,
        assets: assets.filter((asset) => requested.has(asset.locationKey)),
      };
    },
  });

  window.infiniteViewerE2E = {
    hydrateLibrary: (payload) => {
      catalogRootId = payload.rootId;
      catalogAssets = payload.assets.map((asset) => ({ ...asset }));
      useLibraryStore.getState().setLibrary({
        ...payload,
        issues: payload.issues ?? [],
      });
    },
    installRenameScenario: (scenario) => {
      installRenameServiceE2EAdapter(
        scenario
          ? {
              preview: async () => scenario.preview,
              undoPreview: async () => {
                if (!scenario.undo) throw new Error('No Undo preview is installed for this E2E scenario.');
                return scenario.undo.preview;
              },
              execute: async (preview) => {
                const executionScenario =
                  preview.previewId === scenario.preview.previewId
                    ? { result: scenario.execution, delayMs: scenario.executionDelayMs }
                    : preview.previewId === scenario.undo?.preview.previewId
                      ? { result: scenario.undo.execution, delayMs: scenario.undo.executionDelayMs }
                      : null;
                if (!executionScenario) {
                  throw new Error(`No execution is installed for preview ${preview.previewId}.`);
                }
                if (executionScenario.delayMs && executionScenario.delayMs > 0) {
                  await new Promise((resolve) => window.setTimeout(resolve, executionScenario.delayMs));
                }
                const targets = new Map(
                  preview.entries.map((entry) => [entry.locationKey, entry.targetName]),
                );
                catalogAssets = catalogAssets.map((asset) => {
                  const targetName = targets.get(asset.locationKey);
                  if (!targetName) return asset;
                  const separatorIndex = Math.max(
                    asset.relativePath.lastIndexOf('/'),
                    asset.relativePath.lastIndexOf('\\'),
                  );
                  const prefix = separatorIndex < 0 ? '' : asset.relativePath.slice(0, separatorIndex + 1);
                  return { ...asset, relativePath: `${prefix}${targetName}`, fileName: targetName };
                });
                return executionScenario.result;
              },
            }
          : null,
      );
    },
    selectLocation: (locationKey) => useLibraryStore.getState().selectLocation(locationKey, 'replace'),
  };
}
