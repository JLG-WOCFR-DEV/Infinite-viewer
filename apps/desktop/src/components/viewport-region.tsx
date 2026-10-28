import { VIEWPORT_EVENTS } from '@infinite-viewer/contracts';
import type {
  BrowseClassificationFilter,
  CanvasPositionBatchUpdate,
  CanvasRect,
  LayoutMode,
  NormalizedCrop,
  ThemeMode,
  ViewportAccessibilitySnapshot,
  ViewportCatalogContext,
  ViewportBoardContext,
  ViewportBoardSelectionPayload,
  ViewportSourceQueryContext,
  ViewportSyncResult,
  ViewportColorReadout,
} from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent as ReactMouseEvent,
  type RefObject,
} from 'react';

import { browseItemId, type BrowseDisplayAsset } from '../browse-display-asset';
import { buildViewportScene } from '../viewport-scene-model';
import {
  formatPhotoQualityLabel,
  formatPhotoZoomAria,
  formatZoomPercent,
  PHOTO_PREVIEW_QUALITY_HINT,
  useFocusZoomPercent,
} from '../hooks/use-focus-zoom-percent';
import { useViewportInput } from '../hooks/use-viewport-input';
import { createViewportSyncRunner } from '../hooks/viewport-sync-runner';
import { resolveDoubleClickInspect } from '../keyboard-shortcuts';
import type { PhotoBackground } from '../photo-background-model';
import type { WheelAction } from '../wheel-action-model';
import {
  buildPhotoFilmstrip,
  currentThumbnailPlatform,
  PHOTO_FILMSTRIP_RADIUS,
} from '../photo-filmstrip-model';
import {
  pickViewportAsset,
  readViewportColor,
  setViewportPixelGrid,
  readViewportAccessibility,
  setViewportScene,
  revealViewportBoardOverview,
  syncViewport,
} from '../services/viewport-service';
import type { AssetSelectionMode } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';
import { readPhotoColor } from '../services/photo-edit-service';
import { PhotoPlaybackControls } from './photo-playback-controls';
import { PhotoContextMenu } from './photo-context-menu';
import { PhotoColorReadout } from './photo-color-readout';
import { FocusNavigateControls } from './focus-navigate-controls';
import { PhotoFilmstrip } from './photo-filmstrip';
import { photoChromeStyles } from './photo-chrome.stylex';
import {
  describeActiveBrowseFilter,
  resolveEmptyViewportKind,
  type EmptyViewportKind,
} from './viewport-empty-state';

const SYNTHETIC_INSTANCES = 50_000;

interface ViewportRegionProps {
  readonly boardContext?: ViewportBoardContext | null;
  readonly boardNodeCount?: number;
  readonly onBoardSceneReady?: (context: ViewportBoardContext) => void | Promise<void>;
  readonly onBoardSelect?: (action: ViewportBoardSelectionPayload['action']) => void | Promise<void>;
  readonly onBoardSceneError?: () => void;
  readonly onBoardGestureCommit?: (result: import('@infinite-viewer/contracts').BoardGestureResult) => void;
  readonly onBoardGestureBusy?: () => void;
  readonly onBoardGestureBegin?: () => () => void;
  readonly onBoardGestureError?: (
    retry: (() => Promise<void>) | null,
    cancel: () => Promise<void>,
    cause?: unknown,
  ) => void;
  readonly catalogContext: ViewportCatalogContext | null;
  readonly sourceQueryContext?: ViewportSourceQueryContext | null;
  readonly onSourceQueryReady?: (context: ViewportSourceQueryContext) => void;
  readonly layoutMode: LayoutMode;
  readonly theme: ThemeMode;
  readonly photoBackground: PhotoBackground;
  readonly assets: ReadonlyArray<BrowseDisplayAsset>;
  readonly totalAssets: number;
  readonly windowOffset: number;
  readonly windowLimit: number;
  readonly selectedItemIds: ReadonlyArray<string>;
  readonly activeItemId: string | null;
  readonly cropPreview: {
    readonly assetId: string;
    readonly crop: NormalizedCrop | null;
    readonly straightenDegrees: number;
    readonly lockedAspectRatio: number | null;
  } | null;
  readonly zoomSensitivity: number;
  readonly wheelAction: WheelAction;
  readonly onItemSelect: (itemId: string | null, mode?: AssetSelectionMode) => void;
  readonly onItemActivate: (itemId: string) => void;
  /** Photo only: double-click toggles Ajuster ↔ 100 % anchored on the cursor. */
  readonly focusInspect?: 'fit' | 'fill' | 'actual';
  readonly onFocusInspect?:
    | ((mode: 'fit' | 'fill' | 'actual', anchor?: readonly [number, number]) => void)
    | undefined;
  readonly onOpenFolder: () => void;
  readonly onOpenImage?: (() => void) | undefined;
  readonly onOpenSamples: () => void;
  readonly catalogTotal: number;
  readonly collectionId: string | null;
  readonly collectionName: string | null;
  readonly filter: BrowseClassificationFilter;
  readonly onClearFilters: () => void;
  readonly onShowAllImages: () => void;
  readonly dropHover: boolean;
  readonly canPrevious: boolean;
  readonly canNext: boolean;
  readonly navigatePreviousLabel: string;
  readonly navigateNextLabel: string;
  readonly onNavigateFocus: (delta: -1 | 1) => void;
  readonly navigationScope: 'library' | 'selection';
  readonly photoCounter: { readonly index: number; readonly total: number } | null;
  readonly photoFilmstripVisible: boolean;
  readonly autoHidePhotoControls: boolean;
  readonly onCropPreviewChange: (assetId: string, crop: NormalizedCrop) => void;
  readonly onCanvasPositionChange: (
    update: CanvasPositionBatchUpdate,
    anchorLocationKey: string,
    previous: ReadonlyArray<{
      readonly locationKey: string;
      readonly rect: CanvasRect | null;
    }>,
  ) => void;
  readonly onCanvasSelectionSet: (itemIds: ReadonlyArray<string>) => void;
  readonly onRendererStateChange: (result: ViewportSyncResult) => void;
}

const styles = stylex.create({
  boardEmpty: {
    position: 'absolute',
    top: '50%',
    left: '50%',
    transform: 'translate(-50%, -50%)',
    maxWidth: 380,
    width: 'calc(100% - 48px)',
    textAlign: 'center',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeBody,
    lineHeight: 1.6,
  },
  workspace: {
    position: 'relative',
    display: 'grid',
    gridTemplateRows: 'minmax(0, 1fr) auto',
    minWidth: 0,
    minHeight: 0,
    overflow: 'hidden',
  },
  photoFooter: {
    display: 'grid',
    gap: 8,
    minWidth: 0,
    padding: '8px 16px 12px',
    backgroundColor: viewerTokens.chrome,
    zIndex: 12,
  },
  immersiveFooter: {
    position: 'absolute',
    left: 16,
    right: 16,
    bottom: 16,
    padding: 0,
    backgroundColor: 'transparent',
    pointerEvents: 'none',
  },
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
  colorPicker: { cursor: 'crosshair' },
  notice: {
    position: 'absolute',
    left: 18,
    bottom: 16,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    letterSpacing: '0.01em',
    pointerEvents: 'none',
  },
  emptyState: {
    position: 'absolute',
    inset: 0,
    display: 'grid',
    placeItems: 'center',
    padding: 32,
    backgroundColor: viewerTokens.canvas,
  },
  emptyContent: {
    width: 'min(420px, 100%)',
    display: 'grid',
    justifyItems: 'center',
    gap: 12,
    textAlign: 'center',
  },
  emptyMark: {
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeDisplay,
    fontWeight: 650,
    lineHeight: 1,
  },
  emptyTitle: {
    margin: 0,
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeTitle,
    fontWeight: 650,
  },
  emptyDescription: {
    maxWidth: 360,
    margin: 0,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeBody,
    lineHeight: 1.55,
  },
  emptyAction: {
    minHeight: 44,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 8,
    marginTop: 4,
    padding: '0 16px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    cursor: 'pointer',
    fontSize: viewerTokens.fontSizeBody,
    fontWeight: 650,
    ':hover': {
      backgroundColor: viewerTokens.surfaceSelected,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 2,
    },
  },
  emptyActions: {
    display: 'flex',
    flexWrap: 'wrap',
    justifyContent: 'center',
    gap: 8,
    marginTop: 4,
  },
  emptyActionAccent: {
    backgroundColor: viewerTokens.surfaceRaised,
    color: viewerTokens.text,
    ':hover': {
      backgroundColor: viewerTokens.surfaceSelected,
    },
  },
  emptyDropTarget: {
    outline: `2px solid ${viewerTokens.accent}`,
    outlineOffset: -8,
  },
  dot: {
    width: 6,
    height: 6,
    borderRadius: 999,
    backgroundColor: viewerTokens.textMuted,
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
  canvasMarquee: {
    position: 'absolute',
    pointerEvents: 'none',
    border: `1px solid ${viewerTokens.accent}`,
    backgroundColor: 'transparent',
  },
});

function buildPayload(
  element: HTMLElement,
  layoutMode: LayoutMode,
  theme: ThemeMode,
  photoBackground: PhotoBackground,
  instanceCount: number,
) {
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
    photoBackground,
    instanceCount: Math.max(instanceCount, 1),
    reducedMotion: window.matchMedia('(prefers-reduced-motion: reduce)').matches,
  } as const;
}

const EMPTY_ACCESSIBILITY_SNAPSHOT: ViewportAccessibilitySnapshot = {
  nodes: [],
  sceneRevision: 0,
  totalAssets: 0,
};

function accessibilityNodeId(itemId: string): string {
  return `atlas-visible-item-${itemId}`;
}

interface EmptyViewportProps {
  readonly rootRef: RefObject<HTMLDivElement | null>;
  readonly dropHover: boolean;
  readonly kind: EmptyViewportKind;
  readonly collectionName: string | null;
  readonly filterSummary: string;
  readonly onOpenFolder: () => void;
  readonly onOpenImage?: (() => void) | undefined;
  readonly onOpenSamples: () => void;
  readonly onClearFilters: () => void;
  readonly onShowAllImages: () => void;
}

function emptyViewportCopy(kind: EmptyViewportKind, collectionName: string | null, filterSummary: string) {
  switch (kind) {
    case 'empty-folder':
      return {
        title: 'Ce dossier est vide',
        description:
          'Aucune image reconnue ici. Les originaux n’ont pas été déplacés. Ouvrez un autre dossier ou un récent.',
      };
    case 'empty-collection':
      return {
        title: collectionName ? `« ${collectionName} » est vide` : 'Cette collection est vide',
        description: 'Ajoutez des images depuis le catalogue, ou revenez à toutes les images.',
      };
    case 'empty-sources':
      return {
        title: 'Aucune image dans ces dossiers',
        description: 'Ajoutez un dossier contenant des images pour compléter ce regroupement.',
      };
    case 'no-results':
      return {
        title: 'Aucun résultat',
        description: filterSummary
          ? `Filtre actif : ${filterSummary}. Effacez les filtres pour revoir le dossier.`
          : 'Aucun fichier ne correspond au filtre actif.',
      };
    default:
      return {
        title: 'Un espace pour vos images',
        description:
          'Déposez des dossiers d’images, ou ouvrez une image. Vos originaux restent à leur place.',
      };
  }
}

function EmptyViewport({
  rootRef,
  dropHover,
  kind,
  collectionName,
  filterSummary,
  onOpenFolder,
  onOpenImage,
  onOpenSamples,
  onClearFilters,
  onShowAllImages,
}: EmptyViewportProps) {
  const copy = emptyViewportCopy(kind, collectionName, filterSummary);
  return (
    <main
      data-testid="atlas-viewport"
      data-empty-kind={kind}
      data-drop-hover={dropHover ? 'true' : 'false'}
      ref={rootRef}
      {...stylex.props(styles.root)}
      aria-label="Viewport Infinite Viewer"
    >
      <div
        data-testid="atlas-library-drop-target"
        data-drop-hover={dropHover ? 'true' : 'false'}
        {...stylex.props(styles.emptyState, dropHover && styles.emptyDropTarget)}
      >
        <div {...stylex.props(styles.emptyContent)}>
          <span {...stylex.props(styles.emptyMark)} aria-hidden="true">
            ∞
          </span>
          <h1 {...stylex.props(styles.emptyTitle)}>{copy.title}</h1>
          <p {...stylex.props(styles.emptyDescription)}>{copy.description}</p>
          <div {...stylex.props(styles.emptyActions)}>
            {kind === 'home' && onOpenImage ? (
              <button
                type="button"
                data-testid="atlas-empty-open-image"
                {...stylex.props(styles.emptyAction, styles.emptyActionAccent)}
                onClick={onOpenImage}
              >
                Ouvrir une image
              </button>
            ) : null}
            {kind === 'home' || kind === 'empty-folder' || kind === 'empty-sources' ? (
              <button
                type="button"
                data-testid="atlas-empty-open-folder"
                {...stylex.props(
                  styles.emptyAction,
                  kind === 'home' && !onOpenImage && styles.emptyActionAccent,
                )}
                onClick={onOpenFolder}
              >
                Ajouter un dossier
              </button>
            ) : null}
            {kind === 'home' ? (
              <button
                type="button"
                data-testid="atlas-empty-open-samples"
                {...stylex.props(styles.emptyAction)}
                onClick={onOpenSamples}
              >
                Ouvrir les exemples
              </button>
            ) : null}
            {kind === 'no-results' ? (
              <button
                type="button"
                data-testid="atlas-empty-clear-filters"
                {...stylex.props(styles.emptyAction, styles.emptyActionAccent)}
                onClick={onClearFilters}
              >
                Effacer les filtres
              </button>
            ) : null}
            {kind === 'empty-collection' ? (
              <button
                type="button"
                data-testid="atlas-empty-all-images"
                {...stylex.props(styles.emptyAction, styles.emptyActionAccent)}
                onClick={onShowAllImages}
              >
                Toutes les images
              </button>
            ) : null}
          </div>
        </div>
      </div>
    </main>
  );
}

export function ViewportRegion({
  boardContext = null,
  boardNodeCount = 0,
  onBoardSceneReady,
  onBoardSelect,
  onBoardSceneError,
  onBoardGestureCommit,
  onBoardGestureBusy,
  onBoardGestureBegin,
  onBoardGestureError,
  catalogContext,
  sourceQueryContext = null,
  onSourceQueryReady,
  layoutMode,
  theme,
  photoBackground,
  assets,
  totalAssets,
  windowOffset,
  windowLimit,
  selectedItemIds,
  activeItemId,
  cropPreview,
  zoomSensitivity,
  wheelAction,
  onItemSelect,
  onItemActivate,
  focusInspect = 'fit',
  onFocusInspect,
  onOpenFolder,
  onOpenImage,
  onOpenSamples,
  catalogTotal,
  collectionId,
  collectionName,
  filter,
  onClearFilters,
  onShowAllImages,
  dropHover,
  canPrevious,
  canNext,
  navigatePreviousLabel,
  navigateNextLabel,
  onNavigateFocus,
  photoCounter,
  navigationScope,
  photoFilmstripVisible,
  autoHidePhotoControls,
  onCropPreviewChange,
  onCanvasPositionChange,
  onCanvasSelectionSet,
  onRendererStateChange,
}: ViewportRegionProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const managedSceneRef = useRef(false);
  const [nativeReady, setNativeReady] = useState(false);
  const photoZen = useUiStore((state) => state.photoZen);
  const photoImmersive = useUiStore(
    (state) => state.photoZen || state.inspectImmersive || state.slideshowPlaying,
  );
  const slideshowPlaying = useUiStore((state) => state.slideshowPlaying);
  const pixelGrid = useUiStore((state) => state.pixelGrid);
  const colorPicker = useUiStore((state) => state.colorPicker);
  const toggleColorPicker = useUiStore((state) => state.toggleColorPicker);
  const [colorReadout, setColorReadout] = useState<ViewportColorReadout | null>(null);
  const [colorStatus, setColorStatus] = useState<string | null>(null);
  useEffect(() => {
    if (!nativeReady) return;
    void setViewportPixelGrid(layoutMode === 'focus' && pixelGrid).catch((error: unknown) =>
      console.error('Pixel grid failed', error),
    );
  }, [layoutMode, nativeReady, pixelGrid]);
  const photoAsset = assets.find((entry) => browseItemId(entry) === activeItemId);
  const photoAssetId = photoAsset?.assetId;
  const photoLocationKey = photoAsset?.locationKey;
  // Host readiness can belong to the previous image. Playback also requires the
  // scene containing this selection and its dimensions to have been accepted.
  const photoSceneToken = useMemo(
    () => ({
      layoutMode,
      activeItemId,
      assetId: photoAssetId,
      locationKey: photoLocationKey,
      width: photoAsset?.width,
      height: photoAsset?.height,
    }),
    [layoutMode, activeItemId, photoAssetId, photoLocationKey, photoAsset?.width, photoAsset?.height],
  );
  const [acceptedPhotoSceneToken, setAcceptedPhotoSceneToken] = useState<typeof photoSceneToken | null>(null);
  useEffect(() => {
    if (sourceQueryContext || !nativeReady || layoutMode !== 'focus' || !photoAssetId || !photoLocationKey)
      return;
    void readPhotoColor({ assetId: photoAssetId, locationKey: photoLocationKey }).catch((error: unknown) =>
      console.error('Photo settings failed', error),
    );
  }, [photoAssetId, photoLocationKey, layoutMode, nativeReady, sourceQueryContext]);
  const [canvasMarquee, setCanvasMarquee] = useState<readonly [number, number, number, number] | null>(null);
  const [polledAccessibility, setAccessibility] = useState<ViewportAccessibilitySnapshot>(
    EMPTY_ACCESSIBILITY_SNAPSHOT,
  );
  const accessibility =
    !nativeReady || (assets.length === 0 && !boardContext)
      ? EMPTY_ACCESSIBILITY_SNAPSHOT
      : polledAccessibility;
  const { consumeSuppressedClick } = useViewportInput({
    targetRef: rootRef,
    boardContext,
    onBoardGestureCommit,
    onBoardGestureBusy,
    onBoardGestureBegin,
    onBoardGestureError,
    enabled: nativeReady && totalAssets > 0,
    cropEditing: cropPreview !== null,
    colorPicking: layoutMode === 'focus' && colorPicker,
    zoomSensitivity,
    wheelAction,
    layoutMode,
    onCropChange: (update) => onCropPreviewChange(update.assetId, update.crop),
    onCanvasPositionChange: (commit) => {
      const assetsByLocation = new Map(assets.map((asset) => [asset.locationKey, asset] as const));
      const anchor = assetsByLocation.get(commit.anchorItemId);
      const rootId = anchor?.rootId ?? assets[0]?.rootId;
      if (!rootId) return;
      const positions = commit.positions.map((position) => ({
        locationKey: position.itemId,
        rect: position.rect,
      }));
      const previous = commit.positions.map((position) => ({
        locationKey: position.itemId,
        rect: position.previousRect ?? assetsByLocation.get(position.itemId)?.canvasRect ?? null,
      }));
      onCanvasPositionChange({ rootId, positions }, commit.anchorItemId, previous);
    },
    onCanvasSelectionChange: (commit) => {
      onCanvasSelectionSet(commit.itemIds);
    },
    onCanvasMarqueeChange: setCanvasMarquee,
    onRendererStateChange,
  });

  const handleClick = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      if (consumeSuppressedClick()) return;
      const rect = event.currentTarget.getBoundingClientRect();
      const selectionMode: AssetSelectionMode =
        layoutMode === 'compare'
          ? 'activate'
          : event.shiftKey
            ? 'range'
            : event.metaKey || event.ctrlKey
              ? 'toggle'
              : 'replace';
      const payload = {
        x: Math.max(event.clientX - rect.left, 0),
        y: Math.max(event.clientY - rect.top, 0),
      };
      if (boardContext) {
        void onBoardSelect?.({
          type: 'point',
          ...payload,
          toggle: event.metaKey || event.ctrlKey || event.shiftKey,
        });
        return;
      }
      if (layoutMode === 'focus' && colorPicker) {
        setColorStatus('Lecture de la couleur…');
        void readViewportColor(payload)
          .then((sample) => {
            setColorReadout(sample);
            setColorStatus(null);
          })
          .catch(() => {
            setColorStatus(
              nativeReady
                ? 'Aucune couleur à cet endroit. Cliquez dans l’image chargée.'
                : 'La pipette est disponible dans l’application desktop.',
            );
          });
        return;
      }
      // Photo has one active image. Its letterbox is an inspection/pan surface, not
      // an empty grid cell: clearing selection here also remounts the context-menu
      // trigger between the two clicks of a zoom gesture.
      if (layoutMode === 'focus') return;
      void pickViewportAsset(payload)
        .then((result) => onItemSelect(result.itemId, result.itemId ? selectionMode : 'replace'))
        .catch((error: unknown) => console.error('Viewport picking failed', error));
    },
    [boardContext, onBoardSelect, colorPicker, nativeReady, consumeSuppressedClick, layoutMode, onItemSelect],
  );

  const zoom = useFocusZoomPercent(layoutMode === 'focus');
  const zoomLabel = zoom.percent === null ? '' : formatZoomPercent(zoom.percent);
  const zoomQualityLabel = zoomLabel === '' ? '' : formatPhotoQualityLabel(zoom.previewLimited);
  const selectedLayoutIndex =
    assets.find((asset) => browseItemId(asset) === activeItemId)?.layoutIndex ?? null;
  const filmstripItems = useMemo(() => {
    if (layoutMode !== 'focus' || !photoFilmstripVisible) return [];
    const platform = currentThumbnailPlatform(
      typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined,
      typeof navigator === 'undefined' ? '' : navigator.platform,
    );
    return buildPhotoFilmstrip(assets, selectedLayoutIndex, PHOTO_FILMSTRIP_RADIUS, platform);
  }, [assets, layoutMode, photoFilmstripVisible, selectedLayoutIndex]);

  const handleDoubleClick = useCallback(
    (event: ReactMouseEvent<HTMLElement>) => {
      if (consumeSuppressedClick() || (layoutMode === 'focus' && colorPicker)) return;
      const rect = event.currentTarget.getBoundingClientRect();
      if (boardContext) {
        void revealViewportBoardOverview({
          boardContext,
          x: Math.max(event.clientX - rect.left, 0),
          y: Math.max(event.clientY - rect.top, 0),
        }).catch(() => onBoardSceneError?.());
        return;
      }
      if (layoutMode === 'focus' && onFocusInspect) {
        // Photo already shows one image: double-click inspects the pointed detail at 100 %
        // and a second double-click fits again, like Preview and Lightroom's loupe.
        onFocusInspect(resolveDoubleClickInspect(focusInspect), [
          Math.max(event.clientX - rect.left, 0),
          Math.max(event.clientY - rect.top, 0),
        ]);
        return;
      }
      void pickViewportAsset({
        x: Math.max(event.clientX - rect.left, 0),
        y: Math.max(event.clientY - rect.top, 0),
      })
        .then((result) => {
          if (!result.itemId) return;
          onItemSelect(result.itemId, layoutMode === 'compare' ? 'activate' : 'replace');
          onItemActivate(result.itemId);
        })
        .catch((error: unknown) => console.error('Viewport activation failed', error));
    },
    [
      boardContext,
      onBoardSceneError,
      colorPicker,
      consumeSuppressedClick,
      focusInspect,
      layoutMode,
      onFocusInspect,
      onItemActivate,
      onItemSelect,
    ],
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
    let unlistenForResume: (() => void) | null = null;

    const synchronization = createViewportSyncRunner({
      sync: () =>
        syncViewport(
          buildPayload(
            element,
            layoutMode,
            theme,
            photoBackground,
            totalAssets > 0 ? totalAssets : SYNTHETIC_INSTANCES,
          ),
        ),
      setScene: async (result) => {
        const ownsContent =
          assets.length > 0 ||
          catalogContext !== null ||
          sourceQueryContext !== null ||
          boardContext !== null;
        if (!result.ready || (!ownsContent && !managedSceneRef.current)) return result;
        // Retire this component's previous scope once; an untouched home view owns no native scene.
        managedSceneRef.current = ownsContent;
        return setViewportScene(
          buildViewportScene({
            catalogContext,
            boardContext,
            sourceQueryContext,
            assets,
            selectedItemIds,
            activeItemId,
            cropPreview,
            totalAssets,
            windowOffset,
            windowLimit,
          }),
        );
      },
      onResult: (rendered) => {
        retryDelayMs = 100;
        setNativeReady(rendered.ready);
        setAcceptedPhotoSceneToken(rendered.ready ? photoSceneToken : null);
        onRendererStateChange(rendered);
        if (sourceQueryContext && rendered.ready) onSourceQueryReady?.(sourceQueryContext);
        if (boardContext && rendered.ready) void onBoardSceneReady?.(boardContext);
        // Query resources are addressable only after this current scene has been accepted.
        if (
          sourceQueryContext &&
          rendered.ready &&
          layoutMode === 'focus' &&
          photoAssetId &&
          photoLocationKey
        ) {
          void readPhotoColor({ assetId: photoAssetId, locationKey: photoLocationKey }).catch(
            (error: unknown) => console.error('Photo settings failed', error),
          );
        }
      },
      onError: (error) => {
        setNativeReady(false);
        console.error('Viewport synchronization failed', error);
        if (boardContext) onBoardSceneError?.();
        retryTimeout = window.setTimeout(() => {
          retryTimeout = null;
          animationFrame = requestAnimationFrame(performSync);
        }, retryDelayMs);
        retryDelayMs = Math.min(retryDelayMs * 2, 5_000);
      },
    });
    const performSync = () => {
      animationFrame = null;
      void synchronization.run();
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

    const scheduleResumeSync = () => {
      if (retryTimeout !== null) {
        window.clearTimeout(retryTimeout);
        retryTimeout = null;
      }
      if (animationFrame !== null) {
        cancelAnimationFrame(animationFrame);
      }
      // An occluded WebView can suspend animation frames. Resume recovery must
      // still reach the native renderer so it can recreate a lost GPU device.
      performSync();
    };

    const observer = new ResizeObserver(scheduleSync);
    observer.observe(element);
    window.addEventListener('resize', scheduleSync);
    window.addEventListener('focus', scheduleSync);
    if (window.__TAURI_INTERNALS__ !== undefined) {
      void import('@tauri-apps/api/event')
        .then(({ listen }) => listen(VIEWPORT_EVENTS.resume, scheduleResumeSync))
        .then((unlisten) => {
          if (cancelled) unlisten();
          else unlistenForResume = unlisten;
        })
        .catch((error: unknown) => {
          if (!cancelled) console.error('Viewport resume listener failed', error);
        });
    }
    performSync();

    return () => {
      cancelled = true;
      synchronization.dispose();
      observer.disconnect();
      window.removeEventListener('resize', scheduleSync);
      window.removeEventListener('focus', scheduleSync);
      unlistenForResume?.();
      if (animationFrame !== null) {
        cancelAnimationFrame(animationFrame);
      }
      if (retryTimeout !== null) {
        window.clearTimeout(retryTimeout);
      }
    };
  }, [
    activeItemId,
    assets,
    catalogContext,
    boardContext,
    onBoardSceneError,
    onBoardSceneReady,
    sourceQueryContext,
    onSourceQueryReady,
    photoAssetId,
    photoLocationKey,
    photoSceneToken,
    cropPreview,
    layoutMode,
    onRendererStateChange,
    photoBackground,
    selectedItemIds,
    theme,
    totalAssets,
    windowLimit,
    windowOffset,
  ]);

  useEffect(() => {
    if (!nativeReady || (assets.length === 0 && !boardContext)) {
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
  }, [assets.length, boardContext, nativeReady]);

  const focusedAccessibilityNode = accessibility.nodes.find((node) => node.focused);

  const emptyKind = resolveEmptyViewportKind({
    rootId: catalogContext?.rootId ?? null,
    sourceQueryId: sourceQueryContext?.queryId ?? null,
    catalogTotal,
    filteredTotal: totalAssets,
    collectionId,
    filter,
  });
  if (emptyKind && !boardContext) {
    return (
      <EmptyViewport
        rootRef={rootRef}
        dropHover={dropHover}
        kind={emptyKind}
        collectionName={collectionName}
        filterSummary={describeActiveBrowseFilter(filter)}
        onOpenFolder={onOpenFolder}
        onOpenImage={onOpenImage}
        onOpenSamples={onOpenSamples}
        onClearFilters={onClearFilters}
        onShowAllImages={onShowAllImages}
      />
    );
  }

  return (
    <div data-testid="photo-workspace" {...stylex.props(styles.workspace)}>
      <main
        data-testid="atlas-viewport"
        data-drop-hover={dropHover ? 'true' : 'false'}
        {...stylex.props(styles.root)}
        aria-label="Viewport Infinite Viewer"
      >
        {layoutMode === 'focus' && photoAsset ? (
          <PhotoPlaybackControls
            key={activeItemId}
            asset={photoAsset}
            ready={
              nativeReady &&
              acceptedPhotoSceneToken === photoSceneToken &&
              photoAsset.width !== null &&
              photoAsset.height !== null
            }
            pausedForInspection={colorPicker || cropPreview !== null}
            visible={!photoZen}
          />
        ) : null}
        <PhotoContextMenu
          asset={
            layoutMode === 'focus'
              ? (assets.find((asset) => browseItemId(asset) === activeItemId) ?? null)
              : null
          }
        >
          {/* oxlint-disable-next-line jsx-a11y/click-events-have-key-events -- useApplicationShortcuts owns keyboard input; browser and native keyboard-ownership E2E cover this listbox. */}
          <div
            ref={rootRef}
            {...stylex.props(
              styles.interactionSurface,
              layoutMode === 'focus' && colorPicker && styles.colorPicker,
            )}
            role="listbox"
            aria-label={
              boardContext
                ? 'Images du moodboard'
                : layoutMode === 'compare'
                  ? 'Images comparées'
                  : 'Images de la bibliothèque'
            }
            aria-multiselectable="true"
            aria-activedescendant={
              focusedAccessibilityNode ? accessibilityNodeId(focusedAccessibilityNode.itemId) : undefined
            }
            onClick={handleClick}
            onDoubleClick={handleDoubleClick}
            tabIndex={0}
          >
            {boardContext && boardNodeCount === 0 ? (
              <div role="status" {...stylex.props(styles.boardEmpty)}>
                <h2>Moodboard vide</h2>
                <p>Revenez à la bibliothèque et ajoutez des images avec le bouton + du moodboard.</p>
              </div>
            ) : null}
            <div {...stylex.props(styles.accessibilityTree)}>
              {accessibility.nodes.length === 0 ? (
                <div role="option" aria-disabled="true" aria-selected="false">
                  Chargement des images
                </div>
              ) : (
                accessibility.nodes.map((node) => (
                  <div
                    key={node.itemId}
                    id={accessibilityNodeId(node.itemId)}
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
              <div data-testid="viewport-native-status" {...stylex.props(styles.notice)}>
                <span {...stylex.props(styles.dot)} />
                Aperçu navigateur · la surface wgpu apparaît dans Tauri
              </div>
            ) : null}
            {canvasMarquee && canvasMarquee[2] > 0 && canvasMarquee[3] > 0 ? (
              <div
                data-testid="canvas-marquee"
                {...stylex.props(styles.canvasMarquee)}
                style={{
                  left: canvasMarquee[0],
                  top: canvasMarquee[1],
                  width: canvasMarquee[2],
                  height: canvasMarquee[3],
                }}
              />
            ) : null}
          </div>
        </PhotoContextMenu>
        {layoutMode === 'focus' ? (
          <PhotoColorReadout
            active={colorPicker}
            sample={colorReadout?.itemId === activeItemId ? colorReadout : null}
            status={colorStatus}
            pixelGrid={pixelGrid}
            previewLimited={zoom.previewLimited}
            onClose={toggleColorPicker}
          />
        ) : null}
      </main>
      {layoutMode === 'focus' ? (
        <div
          data-testid="photo-controls"
          {...stylex.props(
            styles.photoFooter,
            photoImmersive && styles.immersiveFooter,
            (autoHidePhotoControls || slideshowPlaying) && photoChromeStyles.fade,
          )}
        >
          <FocusNavigateControls
            canPrevious={canPrevious}
            canNext={canNext}
            previousLabel={navigatePreviousLabel}
            nextLabel={navigateNextLabel}
            onNavigate={onNavigateFocus}
            counter={photoCounter}
            zoomLabel={zoomLabel}
            zoomQualityLabel={zoomQualityLabel}
            zoomAriaLabel={formatPhotoZoomAria(zoomLabel, zoom.previewLimited)}
            zoomQualityHint={PHOTO_PREVIEW_QUALITY_HINT}
            navigationScope={navigationScope}
          />
          <PhotoFilmstrip
            items={filmstripItems}
            onSelect={(locationKey) => onItemSelect(locationKey)}
            onReturnToViewport={() => rootRef.current?.focus({ preventScroll: true })}
          />
        </div>
      ) : null}
    </div>
  );
}
