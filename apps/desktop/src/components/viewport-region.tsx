import type {
  BrowseAsset,
  LayoutMode,
  NormalizedCrop,
  ThemeMode,
  ViewportAccessibilitySnapshot,
  ViewportScenePayload,
  ViewportSyncResult,
} from '@atlas/contracts';
import { atlasTokens } from '@atlas/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
} from 'react';

import { useViewportInput } from '../hooks/use-viewport-input';
import {
  pickViewportAsset,
  readViewportAccessibility,
  setViewportScene,
  syncViewport,
} from '../services/viewport-service';
import type { AssetSelectionMode } from '../stores/use-library-store';

const SYNTHETIC_INSTANCES = 50_000;

interface ViewportRegionProps {
  readonly layoutMode: LayoutMode;
  readonly theme: ThemeMode;
  readonly assets: ReadonlyArray<BrowseAsset>;
  readonly totalAssets: number;
  readonly windowOffset: number;
  readonly windowLimit: number;
  readonly selectedAssetIds: ReadonlyArray<string>;
  readonly activeAssetId: string | null;
  readonly cropPreview: {
    readonly assetId: string;
    readonly crop: NormalizedCrop | null;
    readonly straightenDegrees: number;
    readonly lockedAspectRatio: number | null;
  } | null;
  readonly onAssetSelect: (assetId: string | null, mode?: AssetSelectionMode) => void;
  readonly onAssetActivate: (assetId: string) => void;
  readonly onOpenFolder: () => void;
  readonly onCropPreviewChange: (assetId: string, crop: NormalizedCrop) => void;
  readonly onRendererStateChange: (result: ViewportSyncResult) => void;
}

const styles = stylex.create({
  root: {
    position: 'relative',
    minWidth: 0,
    minHeight: 0,
    overflow: 'hidden',
    backgroundColor: 'transparent',
    touchAction: 'none',
    userSelect: 'none',
  },
  interactionSurface: {
    position: 'absolute',
    inset: 0,
  },
  fallback: {
    position: 'absolute',
    inset: 0,
    display: 'grid',
    gridTemplateColumns: 'repeat(8, minmax(72px, 1fr))',
    gap: 12,
    padding: 24,
    overflow: 'hidden',
    pointerEvents: 'none',
  },
  fallbackCard: {
    minHeight: 88,
    border: '1px solid rgb(255 255 255 / 8%)',
    borderRadius: 5,
    backgroundColor: 'rgb(255 255 255 / 4%)',
  },
  fallbackLight: {
    borderColor: 'rgb(0 0 0 / 8%)',
    backgroundColor: 'rgb(0 0 0 / 4%)',
  },
  notice: {
    position: 'absolute',
    left: 18,
    bottom: 16,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '7px 10px',
    borderRadius: 7,
    backgroundColor: 'rgb(17 17 16 / 88%)',
    color: '#b7b6ae',
    fontSize: 11,
    letterSpacing: '0.01em',
    pointerEvents: 'none',
  },
  emptyState: {
    position: 'absolute',
    inset: 0,
    display: 'grid',
    placeItems: 'center',
    padding: 32,
    backgroundColor: atlasTokens.canvas,
  },
  emptyContent: {
    width: 'min(420px, 100%)',
    display: 'grid',
    justifyItems: 'center',
    gap: 12,
    textAlign: 'center',
  },
  emptyMark: {
    color: atlasTokens.accent,
    fontSize: 34,
    fontWeight: 650,
    lineHeight: 1,
  },
  emptyTitle: {
    margin: 0,
    color: atlasTokens.text,
    fontSize: 18,
    fontWeight: 650,
  },
  emptyDescription: {
    maxWidth: 360,
    margin: 0,
    color: atlasTokens.textMuted,
    fontSize: 12,
    lineHeight: 1.55,
  },
  emptyAction: {
    minHeight: 44,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 8,
    marginTop: 4,
    padding: '0 16px',
    border: `1px solid ${atlasTokens.accent}`,
    borderRadius: 7,
    backgroundColor: atlasTokens.accent,
    color: atlasTokens.accentText,
    cursor: 'pointer',
    fontSize: 12,
    fontWeight: 650,
    ':hover': {
      backgroundColor: atlasTokens.accentStrong,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 2,
    },
  },
  dot: {
    width: 6,
    height: 6,
    borderRadius: 999,
    backgroundColor: '#e8d879',
  },
  accessibilityTree: {
    position: 'absolute',
    width: 1,
    height: 1,
    padding: 0,
    margin: -1,
    overflow: 'hidden',
    clip: 'rect(0 0 0 0)',
    clipPath: 'inset(50%)',
    whiteSpace: 'nowrap',
    border: 0,
  },
});

function buildPayload(element: HTMLElement, layoutMode: LayoutMode, theme: ThemeMode, instanceCount: number) {
  const rect = element.getBoundingClientRect();

  return {
    windowWidth: Math.max(window.innerWidth, 1),
    windowHeight: Math.max(window.innerHeight, 1),
    viewport: {
      x: rect.x,
      y: rect.y,
      width: Math.max(rect.width, 1),
      height: Math.max(rect.height, 1),
    },
    dpiScale: Math.max(window.devicePixelRatio, 0.25),
    layoutMode,
    theme,
    instanceCount: Math.max(instanceCount, 1),
  } as const;
}

function buildScenePayload(
  assets: ReadonlyArray<BrowseAsset>,
  selectedAssetIds: ReadonlyArray<string>,
  activeAssetId: string | null,
  cropPreview: {
    readonly assetId: string;
    readonly crop: NormalizedCrop | null;
    readonly straightenDegrees: number;
    readonly lockedAspectRatio: number | null;
  } | null,
  totalAssets: number,
  windowOffset: number,
  windowLimit: number,
): ViewportScenePayload {
  const selected = new Set(selectedAssetIds);
  return {
    totalAssets,
    windowOffset,
    windowLimit,
    assets: assets.map((asset) => {
      const cropEditing = cropPreview?.assetId === asset.assetId;
      const crop = cropEditing ? cropPreview.crop : asset.crop;
      const straightenDegrees = cropEditing ? cropPreview.straightenDegrees : asset.straightenDegrees;
      return {
        assetId: asset.assetId,
        layoutIndex: asset.layoutIndex,
        aspectRatio: asset.width && asset.height ? Math.max(asset.width / asset.height, 0.1) : 4 / 3,
        quarterTurns: asset.quarterTurns,
        straightenDegrees,
        cropRect: crop ? ([crop.x, crop.y, crop.width, crop.height] as const) : ([0, 0, 1, 1] as const),
        cropEditing,
        cropAspectRatio: cropEditing ? cropPreview.lockedAspectRatio : null,
        selected: selected.has(asset.assetId),
        active: asset.assetId === activeAssetId,
        accessibilityLabel: asset.fileName,
      };
    }),
  };
}

const EMPTY_ACCESSIBILITY_SNAPSHOT: ViewportAccessibilitySnapshot = {
  nodes: [],
  sceneRevision: 0,
  totalAssets: 0,
};

function accessibilityNodeId(assetId: string): string {
  return `atlas-visible-asset-${assetId}`;
}

export function ViewportRegion({
  layoutMode,
  theme,
  assets,
  totalAssets,
  windowOffset,
  windowLimit,
  selectedAssetIds,
  activeAssetId,
  cropPreview,
  onAssetSelect,
  onAssetActivate,
  onOpenFolder,
  onCropPreviewChange,
  onRendererStateChange,
}: ViewportRegionProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const [nativeReady, setNativeReady] = useState(false);
  const [accessibility, setAccessibility] = useState<ViewportAccessibilitySnapshot>(
    EMPTY_ACCESSIBILITY_SNAPSHOT,
  );
  const { consumeSuppressedClick } = useViewportInput({
    targetRef: rootRef,
    enabled: nativeReady && totalAssets > 0,
    cropEditing: cropPreview !== null,
    onCropChange: (update) => onCropPreviewChange(update.assetId, update.crop),
    onRendererStateChange,
  });

  const handleClick = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      if (consumeSuppressedClick()) return;
      const rect = event.currentTarget.getBoundingClientRect();
      const selectionMode: AssetSelectionMode = event.shiftKey
        ? 'range'
        : event.metaKey || event.ctrlKey
          ? 'toggle'
          : 'replace';
      const payload = {
        x: Math.max(event.clientX - rect.left, 0),
        y: Math.max(event.clientY - rect.top, 0),
      };
      void pickViewportAsset(payload)
        .then((result) => onAssetSelect(result.assetId, result.assetId ? selectionMode : 'replace'))
        .catch((error: unknown) => console.error('Viewport picking failed', error));
    },
    [consumeSuppressedClick, onAssetSelect],
  );

  const handleDoubleClick = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      if (consumeSuppressedClick()) return;
      const rect = event.currentTarget.getBoundingClientRect();
      void pickViewportAsset({
        x: Math.max(event.clientX - rect.left, 0),
        y: Math.max(event.clientY - rect.top, 0),
      })
        .then((result) => {
          if (!result.assetId) return;
          onAssetSelect(result.assetId, 'replace');
          onAssetActivate(result.assetId);
        })
        .catch((error: unknown) => console.error('Viewport activation failed', error));
    },
    [consumeSuppressedClick, onAssetActivate, onAssetSelect],
  );

  useEffect(() => {
    const element = rootRef.current;
    if (!element) {
      return undefined;
    }

    let cancelled = false;
    let animationFrame: number | null = null;
    let retryTimeout: number | null = null;
    let retryDelayMs = 100;

    const performSync = () => {
      animationFrame = null;
      const payload = buildPayload(
        element,
        layoutMode,
        theme,
        totalAssets > 0 ? totalAssets : SYNTHETIC_INSTANCES,
      );
      void syncViewport(payload)
        .then(async (result) => {
          const rendered =
            result.ready && assets.length > 0
              ? await setViewportScene(
                  buildScenePayload(
                    assets,
                    selectedAssetIds,
                    activeAssetId,
                    cropPreview,
                    totalAssets,
                    windowOffset,
                    windowLimit,
                  ),
                )
              : result;
          if (!cancelled) {
            retryDelayMs = 100;
            setNativeReady(rendered.ready);
            onRendererStateChange(rendered);
          }
        })
        .catch((error: unknown) => {
          if (!cancelled) {
            setNativeReady(false);
            console.error('Viewport synchronization failed', error);
            retryTimeout = window.setTimeout(() => {
              retryTimeout = null;
              animationFrame = requestAnimationFrame(performSync);
            }, retryDelayMs);
            retryDelayMs = Math.min(retryDelayMs * 2, 5_000);
          }
        });
    };

    const scheduleSync = () => {
      if (retryTimeout !== null) {
        window.clearTimeout(retryTimeout);
        retryTimeout = null;
      }
      if (animationFrame !== null) {
        cancelAnimationFrame(animationFrame);
      }
      animationFrame = requestAnimationFrame(performSync);
    };

    const observer = new ResizeObserver(scheduleSync);
    observer.observe(element);
    window.addEventListener('resize', scheduleSync);
    scheduleSync();

    return () => {
      cancelled = true;
      observer.disconnect();
      window.removeEventListener('resize', scheduleSync);
      if (animationFrame !== null) {
        cancelAnimationFrame(animationFrame);
      }
      if (retryTimeout !== null) {
        window.clearTimeout(retryTimeout);
      }
    };
  }, [
    activeAssetId,
    assets,
    cropPreview,
    layoutMode,
    onRendererStateChange,
    selectedAssetIds,
    theme,
    totalAssets,
    windowLimit,
    windowOffset,
  ]);

  useEffect(() => {
    if (!nativeReady || assets.length === 0) {
      setAccessibility(EMPTY_ACCESSIBILITY_SNAPSHOT);
      return undefined;
    }
    let disposed = false;
    let polling = false;
    const poll = async () => {
      if (disposed || polling) return;
      polling = true;
      try {
        const snapshot = await readViewportAccessibility();
        if (!disposed) setAccessibility(snapshot);
      } catch (error: unknown) {
        console.error('Viewport accessibility polling failed', error);
      } finally {
        polling = false;
      }
    };
    void poll();
    const interval = window.setInterval(() => void poll(), 350);
    return () => {
      disposed = true;
      window.clearInterval(interval);
    };
  }, [assets.length, nativeReady]);

  const focusedAccessibilityNode = accessibility.nodes.find((node) => node.focused);

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLElement>) => {
      if (event.key !== 'Enter' || !activeAssetId) return;
      event.preventDefault();
      event.stopPropagation();
      onAssetActivate(activeAssetId);
    },
    [activeAssetId, onAssetActivate],
  );

  if (totalAssets === 0) {
    return (
      <main
        data-testid="atlas-viewport"
        ref={rootRef}
        {...stylex.props(styles.root)}
        aria-label="Viewport Infinite Viewer"
      >
        <div {...stylex.props(styles.emptyState)}>
          <div {...stylex.props(styles.emptyContent)}>
            <span {...stylex.props(styles.emptyMark)} aria-hidden="true">
              ∞
            </span>
            <h1 {...stylex.props(styles.emptyTitle)}>Votre bibliothèque, sans friction</h1>
            <p {...stylex.props(styles.emptyDescription)}>
              Ajoutez un dossier pour indexer vos images localement. Les originaux restent à leur place.
            </p>
            <button type="button" {...stylex.props(styles.emptyAction)} onClick={onOpenFolder}>
              Ajouter un dossier
            </button>
          </div>
        </div>
      </main>
    );
  }

  return (
    <main data-testid="atlas-viewport" {...stylex.props(styles.root)} aria-label="Viewport Infinite Viewer">
      <div
        ref={rootRef}
        {...stylex.props(styles.interactionSurface)}
        role="listbox"
        aria-label="Images de la bibliothèque"
        aria-multiselectable="true"
        aria-activedescendant={
          focusedAccessibilityNode ? accessibilityNodeId(focusedAccessibilityNode.assetId) : undefined
        }
        onClick={handleClick}
        onDoubleClick={handleDoubleClick}
        onKeyDown={handleKeyDown}
        tabIndex={0}
      >
        <div {...stylex.props(styles.accessibilityTree)}>
          {accessibility.nodes.length === 0 ? (
            <div role="option" aria-disabled="true" aria-selected="false">
              Chargement des images
            </div>
          ) : (
            accessibility.nodes.map((node) => (
              <div
                key={node.assetId}
                id={accessibilityNodeId(node.assetId)}
                role="option"
                aria-selected={node.selected}
                aria-posinset={node.positionInSet}
                aria-setsize={node.setSize}
                aria-label={`${node.label}, ${node.positionInSet.toLocaleString('fr-FR')} sur ${node.setSize.toLocaleString('fr-FR')}`}
              >
                {node.label}
              </div>
            ))
          )}
        </div>
        {!nativeReady ? (
          <>
            <div {...stylex.props(styles.fallback)} aria-hidden="true">
              {Array.from({ length: Math.min(Math.max(assets.length, 48), 96) }, (_, index) => (
                <div
                  key={`placeholder-${index.toString()}`}
                  {...stylex.props(styles.fallbackCard, theme === 'light' && styles.fallbackLight)}
                />
              ))}
            </div>
            <div {...stylex.props(styles.notice)}>
              <span {...stylex.props(styles.dot)} />
              Aperçu navigateur · la surface wgpu apparaît dans Tauri
            </div>
          </>
        ) : null}
      </div>
    </main>
  );
}
