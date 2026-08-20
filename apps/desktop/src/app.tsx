import {
  EMPTY_BROWSE_CLASSIFICATION_FILTER,
  LIBRARY_EVENTS,
  type AssetClassification,
  type AssetLabel,
  type BrowseAsset,
  type BrowseClassificationFilter,
  type BrowsePage,
  type LayoutMode,
  type NormalizedCrop,
  type RenameExecutionResult,
  type RenameOperationSummary,
  type RenamePreviewResult,
  type RenameResumeResult,
  type RotationDirection,
  type ViewportSyncResult,
  type WorkerFailureCode,
} from '@atlas/contracts';
import { AtlasTooltipProvider, IconButton } from '@atlas/ui';
import { atlasLightTheme, atlasTokens } from '@atlas/ui/tokens.stylex';
import { Dialog } from '@base-ui/react/dialog';
import * as stylex from '@stylexjs/stylex';
import { Effect } from 'effect';
import {
  AlertTriangle,
  ChevronLeft,
  ChevronRight,
  Columns3,
  Command,
  FilePenLine,
  FolderOpen,
  Grid3X3,
  Heart,
  Image,
  Info,
  LoaderCircle,
  Maximize2,
  Minimize2,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  PanelRightClose,
  PanelRightOpen,
  RefreshCcw,
  RotateCcw,
  RotateCw,
  SlidersHorizontal,
  Star,
  Sun,
  Terminal,
} from 'lucide-react';
import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState, type ReactNode } from 'react';

import { DiagnosticConsole } from './components/diagnostic-console';
import { InspectorNote } from './components/inspector-note';
import { RenamePanel } from './components/rename-panel';
import { ViewportRegion } from './components/viewport-region';
import type { DiagnosticRuntimeSnapshot } from './diagnostics/diagnostic-report';
import { BROWSE_WINDOW_PAGE_SIZE } from './hooks/browse-window-scheduling';
import { useBrowsePageWindow } from './hooks/use-browse-page-window';
import { useMediaPreviewPipeline } from './hooks/use-media-preview-pipeline';
import { MIN_LIBRARY_SEARCH_LENGTH, useLibrarySearch } from './hooks/use-library-search';
import {
  classificationShortcutFromKey,
  targetBlocksApplicationShortcut,
  targetIsViewport,
} from './keyboard-shortcuts';
import { formatScanSummary } from './scan-summary';
import {
  calculateCenteredCropPreview,
  browseClassificationFilterIsActive,
  fitCropPreviewInsideRotation,
  chooseLibraryFolder,
  openSampleLibrary,
  readBrowsePage,
  readBrowseLocations,
  rotateLibraryAssets,
  scanLibraryFolder,
  setLibraryAssetGeometry,
  updateAssetClassifications,
} from './services/library-service';
import { restartMediaWorker } from './services/media-worker-service';
import { findLatestActionableRenameOperation } from './services/rename-service';
import { resetViewportCamera, revealViewportItem } from './services/viewport-service';
import { recordDiagnostic, useDiagnosticLogStore } from './stores/use-diagnostic-log-store';
import { useLibraryStore } from './stores/use-library-store';
import { useMediaWorkerStore } from './stores/use-media-worker-store';
import { useUiStore } from './stores/use-ui-store';

const WEBVIEW_READY_MS = performance.now();

const ASSET_LABELS: ReadonlyArray<{ readonly value: AssetLabel; readonly label: string }> = [
  { value: 'yellow', label: 'Jaune' },
  { value: 'red', label: 'Rouge' },
  { value: 'blue', label: 'Bleu' },
  { value: 'green', label: 'Vert' },
];

const CROP_PRESETS: ReadonlyArray<{
  readonly label: string;
  readonly aspectRatio: number | null;
}> = [
  { label: 'Original', aspectRatio: null },
  { label: '1:1', aspectRatio: 1 },
  { label: '4:5', aspectRatio: 4 / 5 },
  { label: '3:2', aspectRatio: 3 / 2 },
  { label: '16:9', aspectRatio: 16 / 9 },
];

interface CropDraft {
  readonly assetId: string;
  readonly aspectRatio: number | null;
  readonly lockedAspectRatio: number | null;
  readonly crop: NormalizedCrop | null;
  readonly straightenDegrees: number;
}

interface RenameSession {
  readonly rootId: string;
  readonly selections: ReadonlyArray<{ readonly assetId: string; readonly locationKey: string }>;
  readonly historyOperation?: RenameOperationSummary & {
    readonly availableAction: 'undo' | 'resume' | 'reviewRoot';
  };
}

interface PaletteCommand {
  readonly id: string;
  readonly label: string;
  readonly group: string;
  readonly meta: string;
  readonly icon: ReactNode;
  readonly disabled?: boolean;
  readonly run: () => void;
}

function mediaFailureLabel(code: WorkerFailureCode): string {
  switch (code) {
    case 'queueFull':
      return 'File média saturée.';
    case 'sourceMissing':
      return 'Fichier introuvable. Réindexez le dossier.';
    case 'sourceDenied':
      return 'Accès au fichier refusé.';
    case 'sourceChanged':
      return 'Fichier modifié. Réindexez le dossier.';
    case 'sourceIdentityUnavailable':
      return 'Identité native indisponible. Réindexez le dossier.';
    case 'sourceNotRegular':
      return 'Source non prise en charge.';
    case 'sourceLimitExceeded':
      return 'Image trop volumineuse.';
    case 'unsupportedFormat':
      return 'Format non pris en charge.';
    case 'decodeFailed':
      return 'Décodage de la preview impossible.';
    case 'io':
      return 'Lecture du fichier impossible.';
    case 'invalidRequest':
      return 'Demande de preview invalide.';
  }
  return 'Erreur de preview.';
}

const EMPTY_RENDERER_STATE: ViewportSyncResult = {
  ready: false,
  backend: 'initializing',
  adapter: 'Waiting for native surface',
  instanceCount: 50_000,
  frameIndex: 0,
  lastFrameCpuMs: 0,
};

const styles = stylex.create({
  root: {
    width: '100%',
    height: '100%',
    display: 'grid',
    gridTemplateRows: `${atlasTokens.toolbarHeight} minmax(0, 1fr) ${atlasTokens.statusHeight}`,
    backgroundColor: atlasTokens.canvas,
    color: atlasTokens.text,
    fontFamily: atlasTokens.fontSans,
  },
  rootWithJournal: {
    gridTemplateRows: `${atlasTokens.toolbarHeight} minmax(0, 1fr) 220px ${atlasTokens.statusHeight}`,
  },
  toolbar: {
    display: 'grid',
    gridTemplateColumns: '1fr auto 1fr',
    alignItems: 'center',
    padding: '0 10px',
    backgroundColor: 'transparent',
    userSelect: 'none',
  },
  toolbarStart: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    minWidth: 0,
  },
  toolbarCenter: {
    display: 'flex',
    alignItems: 'center',
    gap: 2,
  },
  toolbarEnd: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'flex-end',
    gap: 3,
  },
  mark: {
    width: 22,
    height: 22,
    display: 'grid',
    placeItems: 'center',
    color: atlasTokens.textMuted,
    fontSize: 11,
    fontWeight: 750,
    letterSpacing: '-0.04em',
  },
  titleGroup: {
    minWidth: 0,
  },
  title: {
    margin: 0,
    color: atlasTokens.text,
    fontSize: 13,
    fontWeight: 620,
    lineHeight: 1.2,
  },
  subtitle: {
    margin: 0,
    color: atlasTokens.textMuted,
    fontSize: 10,
    lineHeight: 1.2,
  },
  workspace: {
    display: 'grid',
    gridTemplateColumns: `${atlasTokens.sidebarWidth} minmax(0, 1fr) ${atlasTokens.inspectorWidth}`,
    minWidth: 0,
    minHeight: 0,
  },
  noSidebar: {
    gridTemplateColumns: `0 minmax(0, 1fr) ${atlasTokens.inspectorWidth}`,
  },
  noInspector: {
    gridTemplateColumns: `${atlasTokens.sidebarWidth} minmax(0, 1fr) 0`,
  },
  noSidePanels: {
    gridTemplateColumns: '0 minmax(0, 1fr) 0',
  },
  sidePanel: {
    minWidth: 0,
    minHeight: 0,
    overflow: 'hidden',
    backgroundColor: 'transparent',
    transition: 'opacity 120ms ease',
  },
  sidebar: {
    borderRight: 0,
  },
  inspector: {
    borderLeft: 0,
  },
  hiddenPanel: {
    opacity: 0,
    pointerEvents: 'none',
  },
  section: {
    padding: '13px 12px 8px',
  },
  sectionLabel: {
    margin: '0 0 8px',
    color: atlasTokens.textMuted,
    fontSize: 10,
    fontWeight: 680,
    letterSpacing: '0.08em',
    textTransform: 'uppercase',
  },
  selectionHeader: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 8,
  },
  sectionLabelInline: {
    marginBottom: 0,
  },
  selectionAction: {
    minHeight: 24,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 5,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 9,
    cursor: 'pointer',
    ':hover': {
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
  },
  renameHistoryAction: {
    minHeight: 28,
    marginTop: 4,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 11,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      color: atlasTokens.text,
      textDecoration: 'underline',
      textUnderlineOffset: 3,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
  },
  navList: {
    display: 'grid',
    gap: 2,
  },
  navItem: {
    height: 30,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: 6,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 12,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': {
      backgroundColor: atlasTokens.surface,
      color: atlasTokens.text,
    },
  },
  navItemActive: {
    backgroundColor: 'transparent',
    color: atlasTokens.text,
    fontWeight: 650,
  },
  navItemStatic: {
    cursor: 'default',
  },
  count: {
    marginLeft: 'auto',
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 10,
  },
  filterHeader: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 8,
    marginBottom: 8,
  },
  filterSectionLabel: {
    marginBottom: 0,
  },
  filterResult: {
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 9,
  },
  filterGroup: {
    display: 'grid',
    gap: 7,
  },
  filterRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 4,
  },
  filterButton: {
    minWidth: 30,
    height: 28,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 5,
    padding: '0 7px',
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 10,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: atlasTokens.surface,
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
  },
  filterButtonWide: {
    flex: 1,
  },
  filterButtonActive: {
    backgroundColor: atlasTokens.accent,
    color: atlasTokens.accentText,
  },
  filterClear: {
    minHeight: 24,
    marginTop: 1,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 10,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': {
      color: atlasTokens.text,
      textDecoration: 'underline',
      textUnderlineOffset: 3,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
  },
  filterError: {
    margin: 0,
    color: atlasTokens.danger,
    fontSize: 10,
    lineHeight: 1.35,
  },
  definitionList: {
    display: 'grid',
    gridTemplateColumns: '1fr auto',
    rowGap: 8,
    margin: 0,
    padding: '0 12px',
    fontSize: 11,
  },
  term: {
    color: atlasTokens.textMuted,
  },
  value: {
    margin: 0,
    color: atlasTokens.text,
    fontFamily: atlasTokens.fontMono,
  },
  paletteBackdrop: {
    position: 'fixed',
    inset: 0,
    zIndex: 200,
    backgroundColor: 'rgb(0 0 0 / 30%)',
  },
  palette: {
    position: 'fixed',
    top: 'min(16vh, 148px)',
    left: '50%',
    zIndex: 201,
    width: 'min(620px, calc(100vw - 40px))',
    overflow: 'hidden',
    transform: 'translateX(-50%)',
    border: `1px solid ${atlasTokens.border}`,
    borderRadius: atlasTokens.radiusMedium,
    backgroundColor: atlasTokens.chrome,
  },
  paletteHeader: {
    height: 50,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    padding: '0 14px',
    borderBottom: `1px solid ${atlasTokens.border}`,
    color: atlasTokens.textMuted,
    ':focus-within': {
      borderBottomColor: atlasTokens.focus,
    },
  },
  paletteInput: {
    minWidth: 0,
    flex: 1,
    appearance: 'none',
    border: 0,
    outline: 0,
    backgroundColor: 'transparent',
    color: atlasTokens.text,
    fontSize: 14,
    '::placeholder': {
      color: atlasTokens.textMuted,
    },
  },
  paletteEscape: {
    minWidth: 28,
    height: 24,
    padding: 0,
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    cursor: 'pointer',
    fontFamily: atlasTokens.fontMono,
    fontSize: 9,
    ':hover': {
      backgroundColor: atlasTokens.surfaceSelected,
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: 0,
      backgroundColor: atlasTokens.surfaceSelected,
      color: atlasTokens.text,
    },
  },
  paletteList: {
    maxHeight: 360,
    overflowY: 'auto',
    padding: 4,
  },
  paletteGroupLabel: {
    margin: '9px 8px 4px',
    color: atlasTokens.textMuted,
    fontSize: 9,
    fontWeight: 700,
    letterSpacing: '0.09em',
    textTransform: 'uppercase',
  },
  paletteCommand: {
    width: '100%',
    minHeight: 36,
    display: 'grid',
    gridTemplateColumns: '24px minmax(0, 1fr) auto',
    alignItems: 'center',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.text,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': {
      backgroundColor: atlasTokens.surfaceSelected,
    },
    ':focus-visible': {
      outline: 0,
      backgroundColor: atlasTokens.surfaceSelected,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
  },
  paletteCommandIcon: {
    color: atlasTokens.textMuted,
  },
  paletteCommandMeta: {
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 10,
  },
  paletteResultText: {
    minWidth: 0,
    display: 'grid',
    gap: 2,
  },
  paletteResultName: {
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  paletteResultPath: {
    overflow: 'hidden',
    color: atlasTokens.textMuted,
    fontSize: 10,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  paletteSearchStatus: {
    minHeight: 64,
    display: 'grid',
    placeItems: 'center',
    padding: 16,
    color: atlasTokens.textMuted,
    fontSize: 11,
    textAlign: 'center',
  },
  paletteEmpty: {
    padding: 28,
    color: atlasTokens.textMuted,
    fontSize: 12,
    textAlign: 'center',
  },
  status: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    padding: '0 10px',
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 10,
    userSelect: 'none',
  },
  statusSpacer: {
    flex: 1,
  },
  statusStrong: {
    color: atlasTokens.text,
    fontFamily: atlasTokens.fontMono,
  },
  statusAction: {
    minHeight: 24,
    padding: '0 2px',
    border: 0,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    font: 'inherit',
    cursor: 'pointer',
    ':hover': {
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
  },
  statusError: {
    color: atlasTokens.danger,
  },
  statusWarning: {
    color: atlasTokens.warning,
  },
  sourcePath: {
    minWidth: 0,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  inspectorName: {
    margin: '0 12px 4px',
    overflow: 'hidden',
    color: atlasTokens.text,
    fontSize: 12,
    fontWeight: 620,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  inspectorPath: {
    margin: '0 12px 14px',
    overflow: 'hidden',
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 9,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  selectionNote: {
    margin: '0 12px 12px',
    color: atlasTokens.textMuted,
    fontSize: 9,
    lineHeight: 1.4,
  },
  geometryControls: {
    margin: '14px 12px 0',
    paddingTop: 12,
  },
  geometryButtonRow: {
    display: 'grid',
    gridTemplateColumns: '1fr 1fr',
    gap: 6,
  },
  geometryButton: {
    height: 34,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 10,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: atlasTokens.surfaceRaised,
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  cropHeading: {
    margin: '12px 0 7px',
    color: atlasTokens.textMuted,
    fontSize: 10,
    fontWeight: 650,
  },
  straightenRow: {
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) 52px',
    alignItems: 'center',
    gap: 8,
    marginTop: 8,
  },
  straightenSlider: {
    width: '100%',
    accentColor: atlasTokens.accent,
  },
  straightenValue: {
    minWidth: 0,
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 9,
    textAlign: 'right',
  },
  straightenReset: {
    marginTop: 6,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 9,
    cursor: 'pointer',
    ':hover': { color: atlasTokens.text },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 2,
    },
  },
  cropPresetGrid: {
    display: 'grid',
    gridTemplateColumns: 'repeat(3, minmax(0, 1fr))',
    gap: 5,
  },
  cropPresetButton: {
    minWidth: 0,
    height: 30,
    padding: '0 5px',
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 9,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: atlasTokens.surfaceRaised,
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  cropPresetButtonActive: {
    backgroundColor: atlasTokens.accent,
    color: atlasTokens.accentText,
  },
  cropPending: {
    margin: '8px 0 0',
    color: atlasTokens.textMuted,
    fontSize: 9,
    lineHeight: 1.35,
  },
  cropActionRow: {
    display: 'grid',
    gridTemplateColumns: '1fr 1fr',
    gap: 6,
    marginTop: 8,
  },
  cropApplyButton: {
    color: atlasTokens.text,
    ':hover': {
      backgroundColor: atlasTokens.surfaceRaised,
      color: atlasTokens.text,
    },
  },
  geometryError: {
    margin: '8px 0 0',
    color: atlasTokens.danger,
    fontSize: 10,
    lineHeight: 1.35,
  },
  classification: {
    margin: '14px 12px 0',
    paddingTop: 12,
  },
  controlHeader: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    marginBottom: 8,
    color: atlasTokens.textMuted,
    fontSize: 10,
    fontWeight: 650,
  },
  controlSaving: {
    fontFamily: atlasTokens.fontMono,
    fontSize: 9,
  },
  ratingRow: {
    display: 'flex',
    gap: 2,
    marginBottom: 8,
  },
  ratingButton: {
    width: 30,
    height: 30,
    display: 'grid',
    placeItems: 'center',
    padding: 0,
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: atlasTokens.surfaceRaised,
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  ratingButtonActive: {
    color: atlasTokens.accentInk,
  },
  favoriteButton: {
    width: '100%',
    height: 32,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 7,
    marginBottom: 10,
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 11,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: atlasTokens.surfaceRaised,
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  favoriteButtonActive: {
    backgroundColor: atlasTokens.accent,
    color: atlasTokens.accentText,
  },
  labelRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 9,
  },
  labelButton: {
    width: 24,
    height: 24,
    display: 'inline-grid',
    placeItems: 'center',
    padding: 0,
    border: 0,
    borderRadius: 999,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontFamily: atlasTokens.fontMono,
    fontSize: 10,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 2,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  labelButtonActive: {
    backgroundColor: atlasTokens.accent,
    color: atlasTokens.accentText,
  },
  classificationError: {
    margin: '8px 0 0',
    color: atlasTokens.danger,
    fontSize: 10,
    lineHeight: 1.35,
  },
  spinning: {
    animationName: stylex.keyframes({
      to: { transform: 'rotate(360deg)' },
    }),
    animationDuration: '900ms',
    animationIterationCount: 'infinite',
    animationTimingFunction: 'linear',
    '@media (prefers-reduced-motion: reduce)': {
      animationDuration: '1ms',
      animationIterationCount: 1,
    },
  },
});

function displayRootName(rootPath: string): string {
  const segments = rootPath.split(/[\\/]/).filter(Boolean);
  return segments.at(-1) ?? rootPath;
}

function formatDimensions(asset: BrowseAsset | null): string {
  if (!asset?.width || !asset.height) {
    return '—';
  }
  const [width, height] =
    asset.quarterTurns % 2 === 1 ? [asset.height, asset.width] : [asset.width, asset.height];
  return `${width.toLocaleString('fr-FR')} × ${height.toLocaleString('fr-FR')}`;
}

function orientedSourceAspect(asset: BrowseAsset): number | null {
  if (!asset.width || !asset.height) return null;
  return asset.quarterTurns % 2 === 1 ? asset.height / asset.width : asset.width / asset.height;
}

function effectiveCropAspect(asset: BrowseAsset): number | null {
  if (!asset.width || !asset.height || !asset.crop) {
    return null;
  }
  const sourceAspect = orientedSourceAspect(asset);
  if (sourceAspect === null) return null;
  return sourceAspect * (asset.crop.width / asset.crop.height);
}

function isCropPresetActive(asset: BrowseAsset | null, aspectRatio: number | null): boolean {
  if (!asset) return false;
  if (aspectRatio === null) {
    if (asset.crop === null) return true;
    const sourceAspect = orientedSourceAspect(asset);
    const current = effectiveCropAspect(asset);
    return sourceAspect !== null && current !== null && Math.abs(current - sourceAspect) <= 0.01;
  }
  const current = effectiveCropAspect(asset);
  return current !== null && Math.abs(current - aspectRatio) <= 0.01;
}

function formatCrop(asset: BrowseAsset | null): string {
  if (!asset) return '—';
  if (!asset.crop || isCropPresetActive(asset, null)) return 'Original';
  const preset = CROP_PRESETS.find(
    (entry) => entry.aspectRatio !== null && isCropPresetActive(asset, entry.aspectRatio),
  );
  return preset?.label ?? 'Personnalisé';
}

export function App() {
  const layoutMode = useUiStore((state) => state.layoutMode);
  const theme = useUiStore((state) => state.theme);
  const sidebarVisible = useUiStore((state) => state.sidebarVisible);
  const inspectorVisible = useUiStore((state) => state.inspectorVisible);
  const commandPaletteOpen = useUiStore((state) => state.commandPaletteOpen);
  const diagnosticConsoleOpen = useUiStore((state) => state.diagnosticConsoleOpen);
  const setLayoutMode = useUiStore((state) => state.setLayoutMode);
  const enterFocus = useUiStore((state) => state.enterFocus);
  const exitFocus = useUiStore((state) => state.exitFocus);
  const setTheme = useUiStore((state) => state.setTheme);
  const toggleSidebar = useUiStore((state) => state.toggleSidebar);
  const toggleInspector = useUiStore((state) => state.toggleInspector);
  const setCommandPaletteOpen = useUiStore((state) => state.setCommandPaletteOpen);
  const toggleDiagnosticConsole = useUiStore((state) => state.toggleDiagnosticConsole);
  const libraryStatus = useLibraryStore((state) => state.status);
  const rootId = useLibraryStore((state) => state.rootId);
  const rootPath = useLibraryStore((state) => state.rootPath);
  const catalogTotal = useLibraryStore((state) => state.catalogTotal);
  const libraryTotal = useLibraryStore((state) => state.total);
  const browseWindowOffset = useLibraryStore((state) => state.windowOffset);
  const browseWindowLimit = useLibraryStore((state) => state.windowLimit);
  const catalogRevision = useLibraryStore((state) => state.catalogRevision);
  const assets = useLibraryStore((state) => state.assets);
  const scanIssues = useLibraryStore((state) => state.issues);
  const scanProgress = useLibraryStore((state) => state.scanProgress);
  const scanSummary = useLibraryStore((state) => state.scanSummary);
  const libraryError = useLibraryStore((state) => state.error);
  const selectedLocationKey = useLibraryStore((state) => state.selectedLocationKey);
  const selectedLocationKeys = useLibraryStore((state) => state.selectedLocationKeys);
  const setLibraryStatus = useLibraryStore((state) => state.setStatus);
  const setScanProgress = useLibraryStore((state) => state.setScanProgress);
  const setLibrary = useLibraryStore((state) => state.setLibrary);
  const setBrowseWindow = useLibraryStore((state) => state.setBrowseWindow);
  const setBrowseView = useLibraryStore((state) => state.setBrowseView);
  const setFocusWindow = useLibraryStore((state) => state.setFocusWindow);
  const reconcileRenameRefresh = useLibraryStore((state) => state.reconcileRenameRefresh);
  const setLibraryError = useLibraryStore((state) => state.setError);
  const selectLocation = useLibraryStore((state) => state.selectLocation);
  const moveSelection = useLibraryStore((state) => state.moveSelection);
  const moveSelectionToBoundary = useLibraryStore((state) => state.moveSelectionToBoundary);
  const selectAllAssets = useLibraryStore((state) => state.selectAll);
  const updateClassifications = useLibraryStore((state) => state.updateClassifications);
  const updateGeometry = useLibraryStore((state) => state.updateGeometry);
  const updateGeometries = useLibraryStore((state) => state.updateGeometries);
  const mediaWorkerStatus = useMediaWorkerStore((state) => state.status);
  const mediaCompletedJobs = useMediaWorkerStore((state) => state.completedJobs);
  const mediaFailedJobs = useMediaWorkerStore((state) => state.failedJobs);
  const mediaWorkerFailure = useMediaWorkerStore((state) => state.lastFailure);
  const diagnosticErrorCount = useDiagnosticLogStore(
    (state) => state.entries.filter((entry) => entry.level === 'error').length,
  );
  const diagnosticProbe = useDiagnosticLogStore((state) => state.probe);
  const setMediaWorkerStatus = useMediaWorkerStore((state) => state.setStatus);
  const retryFailedPreviews = useMediaWorkerStore((state) => state.retryFailedPreviews);
  const [rendererState, setRendererState] = useState(EMPTY_RENDERER_STATE);
  const [dropHover, setDropHover] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState('');
  const paletteInputRef = useRef<HTMLInputElement>(null);
  const [classificationSaving, setClassificationSaving] = useState(false);
  const [classificationError, setClassificationError] = useState<string | null>(null);
  const [browseFilter, setBrowseFilter] = useState<BrowseClassificationFilter>(
    EMPTY_BROWSE_CLASSIFICATION_FILTER,
  );
  const [browseFilterLoading, setBrowseFilterLoading] = useState(false);
  const [browseFilterError, setBrowseFilterError] = useState<string | null>(null);
  const [geometrySaving, setGeometrySaving] = useState(false);
  const [geometryError, setGeometryError] = useState<string | null>(null);
  const [cropDraft, setCropDraft] = useState<CropDraft | null>(null);
  const [focusNavigationError, setFocusNavigationError] = useState<string | null>(null);
  const [renameSession, setRenameSession] = useState<RenameSession | null>(null);
  const [latestRenameOperation, setLatestRenameOperation] = useState<RenameOperationSummary | null>(null);
  const renameSessionRef = useRef<RenameSession | null>(null);
  const renameOpenTriggerRef = useRef<HTMLButtonElement>(null);
  const renameHistoryTriggerRef = useRef<HTMLButtonElement>(null);
  const selectionLabelRef = useRef<HTMLParagraphElement>(null);
  const restoreRenameHistoryFocusRef = useRef(false);
  const renameHistoryGenerationRef = useRef(0);
  const invalidatedRenameResumeRef = useRef<{
    readonly rootId: string;
    readonly operationId: string;
    readonly revision: string;
  } | null>(null);
  const focusNavigationGenerationRef = useRef(0);
  const focusTargetIndexRef = useRef<number | null>(null);
  const libraryScanGenerationRef = useRef(0);
  const libraryScanAbortRef = useRef<AbortController | null>(null);
  const browseFilterGenerationRef = useRef(0);
  const librarySearch = useLibrarySearch(commandPaletteOpen, rootId, paletteQuery, catalogRevision);

  const selectedAsset = useMemo(
    () => assets.find((asset) => asset.locationKey === selectedLocationKey) ?? null,
    [assets, selectedLocationKey],
  );

  const selectedAssets = useMemo(() => {
    const assetsByLocation = new Map(assets.map((asset) => [asset.locationKey, asset]));
    return selectedLocationKeys.flatMap((locationKey) => {
      const asset = assetsByLocation.get(locationKey);
      return asset ? [asset] : [];
    });
  }, [assets, selectedLocationKeys]);

  const selectedContentAssets = useMemo(
    () => [...new Map(selectedAssets.map((asset) => [asset.assetId, asset])).values()],
    [selectedAssets],
  );

  const refreshRenameHistory = useCallback(async (requestedRootId: string | null) => {
    const generation = renameHistoryGenerationRef.current + 1;
    renameHistoryGenerationRef.current = generation;
    if (!requestedRootId) {
      setLatestRenameOperation(null);
      return;
    }
    try {
      const operation = await Effect.runPromise(findLatestActionableRenameOperation(requestedRootId));
      if (
        renameHistoryGenerationRef.current !== generation ||
        useLibraryStore.getState().rootId?.toLowerCase() !== requestedRootId.toLowerCase()
      ) {
        return;
      }
      const invalidated = invalidatedRenameResumeRef.current;
      if (
        operation?.availableAction === 'resume' &&
        invalidated &&
        operation.rootId.toLowerCase() === invalidated.rootId.toLowerCase() &&
        operation.operationId.toLowerCase() === invalidated.operationId.toLowerCase() &&
        operation.revision === invalidated.revision
      ) {
        setLatestRenameOperation(null);
      } else {
        invalidatedRenameResumeRef.current = null;
        setLatestRenameOperation(operation);
      }
    } catch {
      if (
        renameHistoryGenerationRef.current === generation &&
        useLibraryStore.getState().rootId?.toLowerCase() === requestedRootId.toLowerCase()
      ) {
        setLatestRenameOperation(null);
      }
    }
  }, []);

  const handleOpenRename = useCallback(() => {
    if (!rootId || selectedAssets.length === 0) return;
    libraryScanAbortRef.current?.abort();
    libraryScanGenerationRef.current += 1;
    setLibraryStatus('ready');
    const session = {
      rootId,
      selections: selectedAssets.map((asset) => ({
        assetId: asset.assetId,
        locationKey: asset.locationKey,
      })),
    };
    restoreRenameHistoryFocusRef.current = false;
    renameSessionRef.current = session;
    setRenameSession(session);
    if (!inspectorVisible) toggleInspector();
  }, [inspectorVisible, rootId, selectedAssets, setLibraryStatus, toggleInspector]);

  const handleOpenRenameHistory = useCallback(() => {
    const availableAction = latestRenameOperation?.availableAction;
    if (
      !rootId ||
      !latestRenameOperation ||
      latestRenameOperation.rootId.toLowerCase() !== rootId.toLowerCase() ||
      (availableAction !== 'undo' && availableAction !== 'resume' && availableAction !== 'reviewRoot')
    ) {
      return;
    }
    libraryScanAbortRef.current?.abort();
    libraryScanGenerationRef.current += 1;
    setLibraryStatus('ready');
    const session: RenameSession = {
      rootId,
      selections: [],
      historyOperation: { ...latestRenameOperation, availableAction },
    };
    restoreRenameHistoryFocusRef.current = true;
    renameSessionRef.current = session;
    setRenameSession(session);
    if (!inspectorVisible) toggleInspector();
  }, [inspectorVisible, latestRenameOperation, rootId, setLibraryStatus, toggleInspector]);

  const handleCloseRename = useCallback(() => {
    const shouldRestoreHistoryFocus =
      restoreRenameHistoryFocusRef.current && renameSessionRef.current?.historyOperation !== undefined;
    restoreRenameHistoryFocusRef.current = shouldRestoreHistoryFocus;
    renameSessionRef.current = null;
    setRenameSession(null);
  }, []);

  const handleRenameCompleted = useCallback(
    async (preview: RenamePreviewResult, result: RenameExecutionResult) => {
      const current = useLibraryStore.getState();
      const session = renameSession;
      if (
        !session ||
        result.operationId.toLowerCase() !== preview.previewId.toLowerCase() ||
        current.rootId?.toLowerCase() !== session.rootId.toLowerCase()
      ) {
        throw new Error('Le contexte de la bibliothèque a changé pendant le renommage.');
      }
      const expectedWindowOffset = current.windowOffset;
      const expectedWindowLimit = current.windowLimit;
      const expectedCatalogRevision = current.catalogRevision;
      const locationKeys = preview.entries.map((entry) => entry.locationKey);
      const [renamed, page] = await Promise.all([
        Effect.runPromise(readBrowseLocations(session.rootId, locationKeys)),
        readBrowsePage(
          session.rootId,
          expectedWindowOffset,
          Math.max(expectedWindowLimit, BROWSE_WINDOW_PAGE_SIZE),
          browseFilter,
        ),
        refreshRenameHistory(session.rootId),
      ]);
      const latest = useLibraryStore.getState();
      if (latest.rootId?.toLowerCase() !== session.rootId.toLowerCase()) {
        throw new Error('La bibliothèque active a changé avant son rafraîchissement.');
      }
      if (
        latest.windowOffset !== expectedWindowOffset ||
        latest.windowLimit !== expectedWindowLimit ||
        latest.catalogRevision !== expectedCatalogRevision
      ) {
        throw new Error('La fenêtre de navigation a changé avant le rafraîchissement du renommage.');
      }
      reconcileRenameRefresh(page, renamed);
    },
    [browseFilter, reconcileRenameRefresh, refreshRenameHistory, renameSession],
  );

  const handleRenameResumeCompleted = useCallback(
    async (result: RenameResumeResult) => {
      const current = useLibraryStore.getState();
      const session = renameSession;
      if (
        !session?.historyOperation ||
        session.historyOperation.availableAction !== 'resume' ||
        result.rootId.toLowerCase() !== session.rootId.toLowerCase() ||
        result.operationId.toLowerCase() !== session.historyOperation.operationId.toLowerCase() ||
        result.entryCount !== session.historyOperation.entryCount ||
        current.rootId?.toLowerCase() !== session.rootId.toLowerCase()
      ) {
        throw new Error('Le contexte de la bibliothèque a changé pendant la reprise.');
      }
      const expectedWindowOffset = current.windowOffset;
      const expectedWindowLimit = current.windowLimit;
      const expectedCatalogRevision = current.catalogRevision;
      const [resumed, page] = await Promise.all([
        Effect.runPromise(readBrowseLocations(session.rootId, result.locationKeys)),
        readBrowsePage(
          session.rootId,
          expectedWindowOffset,
          Math.max(expectedWindowLimit, BROWSE_WINDOW_PAGE_SIZE),
          browseFilter,
        ),
        refreshRenameHistory(session.rootId),
      ]);
      const latest = useLibraryStore.getState();
      if (latest.rootId?.toLowerCase() !== session.rootId.toLowerCase()) {
        throw new Error('La bibliothèque active a changé avant son rafraîchissement.');
      }
      if (
        latest.windowOffset !== expectedWindowOffset ||
        latest.windowLimit !== expectedWindowLimit ||
        latest.catalogRevision !== expectedCatalogRevision
      ) {
        throw new Error('La fenêtre de navigation a changé avant le rafraîchissement de la reprise.');
      }
      reconcileRenameRefresh(page, resumed);
    },
    [browseFilter, reconcileRenameRefresh, refreshRenameHistory, renameSession],
  );

  const handleRenameResumeInvalidated = useCallback(
    async (invalidatedRootId: string, invalidatedOperationId: string) => {
      const session = renameSessionRef.current;
      if (
        !session?.historyOperation ||
        session.historyOperation.availableAction !== 'resume' ||
        session.rootId.toLowerCase() !== invalidatedRootId.toLowerCase() ||
        session.historyOperation.operationId.toLowerCase() !== invalidatedOperationId.toLowerCase() ||
        useLibraryStore.getState().rootId?.toLowerCase() !== invalidatedRootId.toLowerCase()
      ) {
        return;
      }
      invalidatedRenameResumeRef.current = {
        rootId: invalidatedRootId,
        operationId: invalidatedOperationId,
        revision: session.historyOperation.revision,
      };
      setLatestRenameOperation(null);
      await refreshRenameHistory(invalidatedRootId);
      if (renameSessionRef.current !== session) return;
      restoreRenameHistoryFocusRef.current = true;
      renameSessionRef.current = null;
      setRenameSession(null);
    },
    [refreshRenameHistory],
  );

  const cropDisplayAsset = useMemo(() => {
    if (!selectedAsset || cropDraft?.assetId !== selectedAsset.assetId) {
      return selectedAsset;
    }
    return {
      ...selectedAsset,
      crop: cropDraft.crop,
      straightenDegrees: cropDraft.straightenDegrees,
    };
  }, [cropDraft, selectedAsset]);

  const cropPreview =
    cropDraft && selectedAsset?.assetId === cropDraft.assetId
      ? {
          assetId: cropDraft.assetId,
          crop: cropDraft.crop,
          straightenDegrees: cropDraft.straightenDegrees,
          lockedAspectRatio: cropDraft.lockedAspectRatio,
        }
      : null;

  const collections = useMemo(
    () => [['Toutes les images', catalogTotal.toLocaleString('fr-FR')]] as const,
    [catalogTotal],
  );

  const navigateFocusTo = useCallback(
    async (requestedIndex: number) => {
      if (!rootId || libraryTotal <= 0) return;
      const targetIndex = Math.min(Math.max(requestedIndex, 0), libraryTotal - 1);
      const generation = focusNavigationGenerationRef.current + 1;
      const expectedCatalogRevision = useLibraryStore.getState().catalogRevision;
      focusNavigationGenerationRef.current = generation;
      focusTargetIndexRef.current = targetIndex;
      setFocusNavigationError(null);

      const loaded = useLibraryStore.getState().assets.find((asset) => asset.layoutIndex === targetIndex);
      if (loaded) {
        selectLocation(loaded.locationKey, 'replace');
        return;
      }

      const limit = Math.min(5, libraryTotal);
      const maximumOffset = Math.max(libraryTotal - limit, 0);
      const offset = Math.min(Math.max(targetIndex - Math.floor(limit / 2), 0), maximumOffset);

      try {
        const page = await readBrowsePage(rootId, offset, limit, browseFilter);
        if (
          focusNavigationGenerationRef.current !== generation ||
          useLibraryStore.getState().catalogRevision !== expectedCatalogRevision
        ) {
          return;
        }
        setFocusWindow(page, expectedCatalogRevision);
        const target = page.assets.find((asset) => asset.layoutIndex === targetIndex);
        if (!target) {
          throw new Error(`L’image ${targetIndex + 1} n’est pas disponible dans le catalogue.`);
        }
        selectLocation(target.locationKey, 'replace');
      } catch (error: unknown) {
        if (focusNavigationGenerationRef.current !== generation) return;
        focusTargetIndexRef.current = selectedAsset?.layoutIndex ?? null;
        setFocusNavigationError(error instanceof Error ? error.message : String(error));
      }
    },
    [browseFilter, libraryTotal, rootId, selectLocation, selectedAsset?.layoutIndex, setFocusWindow],
  );

  const navigateFocus = useCallback(
    (delta: number) => {
      const currentIndex = focusTargetIndexRef.current ?? selectedAsset?.layoutIndex;
      if (currentIndex === undefined) return;
      void navigateFocusTo(currentIndex + delta);
    },
    [navigateFocusTo, selectedAsset?.layoutIndex],
  );

  const navigateFocusToBoundary = useCallback(
    (boundary: 'first' | 'last') => {
      if (libraryTotal <= 0) return;
      void navigateFocusTo(boundary === 'first' ? 0 : libraryTotal - 1);
    },
    [libraryTotal, navigateFocusTo],
  );

  useEffect(() => {
    document.documentElement.dataset['theme'] = theme;
  }, [theme]);

  useEffect(() => {
    if (renameSession !== null || !restoreRenameHistoryFocusRef.current) return;
    restoreRenameHistoryFocusRef.current = false;
    const renameOpenTrigger = renameOpenTriggerRef.current;
    const trigger =
      renameHistoryTriggerRef.current ??
      (renameOpenTrigger && !renameOpenTrigger.disabled ? renameOpenTrigger : selectionLabelRef.current);
    if (trigger?.isConnected && trigger.getClientRects().length > 0) {
      trigger.focus({ preventScroll: true });
    }
  }, [renameSession]);

  useEffect(() => {
    focusTargetIndexRef.current = selectedAsset?.layoutIndex ?? null;
  }, [selectedAsset?.layoutIndex]);

  useEffect(() => {
    focusNavigationGenerationRef.current += 1;
    setFocusNavigationError(null);
    renameSessionRef.current = null;
    invalidatedRenameResumeRef.current = null;
    restoreRenameHistoryFocusRef.current = false;
    setRenameSession(null);
    void refreshRenameHistory(rootId);
  }, [refreshRenameHistory, rootId]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      if (renameSession) return;
      const modifier = event.metaKey || event.ctrlKey;
      if (modifier && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setCommandPaletteOpen(!commandPaletteOpen);
        return;
      }
      if (event.altKey && modifier && event.key.toLowerCase() === 'j') {
        event.preventDefault();
        toggleDiagnosticConsole();
        return;
      }
      if (event.key === 'Escape') {
        if (cropDraft) {
          event.preventDefault();
          setCropDraft(null);
          return;
        }
        if (commandPaletteOpen) {
          return;
        } else if (layoutMode === 'focus') {
          exitFocus();
        }
      }
      if (targetBlocksApplicationShortcut(event.target)) return;
      if (cropDraft && event.key === 'Enter') {
        event.preventDefault();
        return;
      }
      if (
        event.key === 'Enter' &&
        !commandPaletteOpen &&
        selectedLocationKey &&
        targetIsViewport(event.target)
      ) {
        event.preventDefault();
        enterFocus();
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [
    commandPaletteOpen,
    cropDraft,
    enterFocus,
    exitFocus,
    layoutMode,
    renameSession,
    selectedLocationKey,
    setCommandPaletteOpen,
    toggleDiagnosticConsole,
  ]);

  useEffect(() => {
    setClassificationError(null);
    setGeometryError(null);
    setCropDraft(null);
  }, [selectedLocationKey]);

  const handleClassificationChange = useCallback(
    async (changes: Partial<Omit<AssetClassification, 'assetId'>>) => {
      if (selectedContentAssets.length === 0 || classificationSaving) return;
      const payloads: ReadonlyArray<AssetClassification> = selectedContentAssets.map((asset) => ({
        assetId: asset.assetId,
        rating: changes.rating ?? asset.rating,
        favorite: changes.favorite ?? asset.favorite,
        label: changes.label === undefined ? asset.label : changes.label,
      }));
      setClassificationSaving(true);
      setClassificationError(null);
      try {
        const persisted = await updateAssetClassifications({ assets: payloads });
        updateClassifications(persisted.assets);
      } catch (error: unknown) {
        setClassificationError(error instanceof Error ? error.message : String(error));
      } finally {
        setClassificationSaving(false);
      }
    },
    [classificationSaving, selectedContentAssets, updateClassifications],
  );

  const handleRotate = useCallback(
    async (direction: RotationDirection) => {
      if (selectedContentAssets.length === 0 || geometrySaving || cropDraft) return;
      setGeometrySaving(true);
      setGeometryError(null);
      try {
        const persisted = await rotateLibraryAssets(
          { assetIds: selectedContentAssets.map((asset) => asset.assetId), direction },
          selectedContentAssets,
        );
        updateGeometries(persisted);
      } catch (error: unknown) {
        setGeometryError(error instanceof Error ? error.message : String(error));
      } finally {
        setGeometrySaving(false);
      }
    },
    [cropDraft, geometrySaving, selectedContentAssets, updateGeometries],
  );

  const handleSetCrop = useCallback(
    (aspectRatio: number | null) => {
      if (!selectedAsset || geometrySaving) return;
      try {
        const straightenDegrees =
          cropDraft?.assetId === selectedAsset.assetId
            ? cropDraft.straightenDegrees
            : selectedAsset.straightenDegrees;
        const previewAsset = { ...selectedAsset, straightenDegrees };
        const targetAspect =
          aspectRatio ??
          (Math.abs(straightenDegrees) > Number.EPSILON ? orientedSourceAspect(selectedAsset) : null);
        const crop = calculateCenteredCropPreview(previewAsset, targetAspect);
        setCropDraft({
          assetId: selectedAsset.assetId,
          aspectRatio,
          lockedAspectRatio: targetAspect ?? orientedSourceAspect(selectedAsset),
          crop,
          straightenDegrees,
        });
        setGeometryError(null);
      } catch (error: unknown) {
        setGeometryError(error instanceof Error ? error.message : String(error));
      }
    },
    [cropDraft, geometrySaving, selectedAsset],
  );

  const handleStraightenChange = useCallback(
    (straightenDegrees: number) => {
      if (!selectedAsset || geometrySaving || !Number.isFinite(straightenDegrees)) return;
      const clamped = Math.min(Math.max(straightenDegrees, -45), 45);
      const aspectRatio =
        cropDraft?.assetId === selectedAsset.assetId
          ? cropDraft.aspectRatio
          : isCropPresetActive(selectedAsset, null)
            ? null
            : effectiveCropAspect(selectedAsset);
      const targetAspect = aspectRatio ?? orientedSourceAspect(selectedAsset);
      if (targetAspect === null) {
        setGeometryError('Les dimensions de l’image sont nécessaires pour le redressement.');
        return;
      }
      try {
        const currentCrop =
          cropDraft?.assetId === selectedAsset.assetId ? cropDraft.crop : selectedAsset.crop;
        const crop = fitCropPreviewInsideRotation(
          selectedAsset,
          currentCrop ??
            calculateCenteredCropPreview({ ...selectedAsset, straightenDegrees: clamped }, targetAspect),
          clamped,
        );
        setCropDraft({
          assetId: selectedAsset.assetId,
          aspectRatio,
          lockedAspectRatio:
            cropDraft?.assetId === selectedAsset.assetId ? cropDraft.lockedAspectRatio : targetAspect,
          crop,
          straightenDegrees: clamped,
        });
        setGeometryError(null);
      } catch (error: unknown) {
        setGeometryError(error instanceof Error ? error.message : String(error));
      }
    },
    [cropDraft, geometrySaving, selectedAsset],
  );

  const handleSetFreeCrop = useCallback(() => {
    if (!selectedAsset || geometrySaving) return;
    const currentDraft = cropDraft?.assetId === selectedAsset.assetId ? cropDraft : null;
    setCropDraft({
      assetId: selectedAsset.assetId,
      aspectRatio: currentDraft?.aspectRatio ?? effectiveCropAspect(selectedAsset),
      lockedAspectRatio: null,
      crop: currentDraft?.crop ??
        selectedAsset.crop ?? {
          x: 0,
          y: 0,
          width: 1,
          height: 1,
        },
      straightenDegrees: currentDraft?.straightenDegrees ?? selectedAsset.straightenDegrees,
    });
    setGeometryError(null);
  }, [cropDraft, geometrySaving, selectedAsset]);

  const handleCropPreviewChange = useCallback((assetId: string, crop: NormalizedCrop) => {
    setCropDraft((current) =>
      current?.assetId === assetId
        ? {
            ...current,
            crop,
          }
        : current,
    );
  }, []);

  const handleApplyCrop = useCallback(async () => {
    if (!selectedAsset || !cropDraft || cropDraft.assetId !== selectedAsset.assetId) return;
    setGeometrySaving(true);
    setGeometryError(null);
    try {
      const persisted = await setLibraryAssetGeometry(
        {
          assetId: selectedAsset.assetId,
          crop: cropDraft.crop,
          straightenDegrees: cropDraft.straightenDegrees,
        },
        selectedAsset,
      );
      updateGeometry(persisted);
      setCropDraft(null);
    } catch (error: unknown) {
      setGeometryError(error instanceof Error ? error.message : String(error));
    } finally {
      setGeometrySaving(false);
    }
  }, [cropDraft, selectedAsset, updateGeometry]);

  const handleCancelCrop = useCallback(() => {
    setCropDraft(null);
    setGeometryError(null);
  }, []);

  useEffect(() => {
    const handleCropCommitShortcut = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.key !== 'Enter' ||
        !cropDraft ||
        commandPaletteOpen ||
        renameSession ||
        targetBlocksApplicationShortcut(event.target) ||
        !targetIsViewport(event.target)
      ) {
        return;
      }
      event.preventDefault();
      void handleApplyCrop();
    };
    window.addEventListener('keydown', handleCropCommitShortcut);
    return () => window.removeEventListener('keydown', handleCropCommitShortcut);
  }, [commandPaletteOpen, cropDraft, handleApplyCrop, renameSession]);

  useEffect(() => {
    const handleRotationShortcut = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        commandPaletteOpen ||
        renameSession ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        targetBlocksApplicationShortcut(event.target) ||
        !targetIsViewport(event.target)
      ) {
        return;
      }
      if (event.key.toLowerCase() !== 'r' || selectedAssets.length === 0) return;
      event.preventDefault();
      void handleRotate(event.shiftKey ? 'counterclockwise' : 'clockwise');
    };
    window.addEventListener('keydown', handleRotationShortcut);
    return () => window.removeEventListener('keydown', handleRotationShortcut);
  }, [commandPaletteOpen, handleRotate, renameSession, selectedAssets.length]);

  const handleClassificationShortcut = useEffectEvent((event: KeyboardEvent) => {
    if (
      event.defaultPrevented ||
      event.isComposing ||
      commandPaletteOpen ||
      renameSession ||
      event.metaKey ||
      event.ctrlKey ||
      event.altKey ||
      targetBlocksApplicationShortcut(event.target) ||
      !targetIsViewport(event.target)
    ) {
      return;
    }
    const shortcut = classificationShortcutFromKey(event.key);
    if (!shortcut || selectedContentAssets.length === 0) return;
    event.preventDefault();
    if (shortcut.kind === 'rating') {
      void handleClassificationChange({ rating: shortcut.rating });
      return;
    }
    if (shortcut.kind === 'favorite') {
      const favorite = selectedContentAssets.every((asset) => asset.favorite);
      void handleClassificationChange({ favorite: !favorite });
      return;
    }
    const labelled = selectedContentAssets.every((asset) => asset.label === shortcut.label);
    void handleClassificationChange({ label: labelled ? null : shortcut.label });
  });

  useEffect(() => {
    window.addEventListener('keydown', handleClassificationShortcut);
    return () => window.removeEventListener('keydown', handleClassificationShortcut);
  }, []);

  useEffect(() => {
    const handleSelectionShortcut = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        commandPaletteOpen ||
        renameSession ||
        targetBlocksApplicationShortcut(event.target) ||
        !targetIsViewport(event.target)
      ) {
        return;
      }

      const modifier = event.metaKey || event.ctrlKey;
      if (modifier && event.key.toLowerCase() === 'a') {
        event.preventDefault();
        selectAllAssets();
        return;
      }
      if (modifier || event.altKey) return;

      if (layoutMode === 'focus') {
        switch (event.key) {
          case 'ArrowLeft':
          case 'ArrowUp':
            event.preventDefault();
            navigateFocus(-1);
            return;
          case 'ArrowRight':
          case 'ArrowDown':
            event.preventDefault();
            navigateFocus(1);
            return;
          case 'Home':
            event.preventDefault();
            navigateFocusToBoundary('first');
            return;
          case 'End':
            event.preventDefault();
            navigateFocusToBoundary('last');
            return;
          default:
            return;
        }
      }

      const extend = event.shiftKey;
      const revealSelection = () => {
        const itemId = useLibraryStore.getState().selectedLocationKey;
        if (!itemId) return;
        void revealViewportItem({ itemId })
          .then(setRendererState)
          .catch((error: unknown) => console.error('Viewport reveal failed', error));
      };
      switch (event.key) {
        case 'ArrowLeft':
        case 'ArrowUp':
          event.preventDefault();
          moveSelection(-1, extend);
          revealSelection();
          break;
        case 'ArrowRight':
        case 'ArrowDown':
          event.preventDefault();
          moveSelection(1, extend);
          revealSelection();
          break;
        case 'Home':
          event.preventDefault();
          moveSelectionToBoundary('first', extend);
          revealSelection();
          break;
        case 'End':
          event.preventDefault();
          moveSelectionToBoundary('last', extend);
          revealSelection();
          break;
        default:
          break;
      }
    };
    window.addEventListener('keydown', handleSelectionShortcut);
    return () => window.removeEventListener('keydown', handleSelectionShortcut);
  }, [
    commandPaletteOpen,
    layoutMode,
    moveSelection,
    moveSelectionToBoundary,
    navigateFocus,
    navigateFocusToBoundary,
    renameSession,
    selectAllAssets,
  ]);

  const handleRendererStateChange = useCallback((result: ViewportSyncResult) => {
    setRendererState(result);
  }, []);

  const handleBrowseWindowPage = useCallback(
    (page: BrowsePage, expectedCatalogRevision: number) => {
      setBrowseWindow(page, expectedCatalogRevision);
    },
    [setBrowseWindow],
  );

  useEffect(() => {
    const generation = browseFilterGenerationRef.current + 1;
    browseFilterGenerationRef.current = generation;
    if (!rootId || libraryStatus !== 'ready') {
      setBrowseFilterLoading(false);
      setBrowseFilterError(null);
      return undefined;
    }

    let cancelled = false;
    const expectedCatalogRevision = catalogRevision;
    setBrowseFilterLoading(true);
    setBrowseFilterError(null);
    void readBrowsePage(rootId, 0, BROWSE_WINDOW_PAGE_SIZE, browseFilter)
      .then((page) => {
        if (cancelled || browseFilterGenerationRef.current !== generation) return;
        setBrowseView(page, expectedCatalogRevision);
      })
      .catch((error: unknown) => {
        if (cancelled || browseFilterGenerationRef.current !== generation) return;
        setBrowseFilterError(error instanceof Error ? error.message : String(error));
      })
      .finally(() => {
        if (!cancelled && browseFilterGenerationRef.current === generation) {
          setBrowseFilterLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [browseFilter, catalogRevision, libraryStatus, rootId, setBrowseView]);

  useMediaPreviewPipeline({
    assets,
    layoutMode,
    activeItemId: selectedLocationKey,
    onViewportSync: handleRendererStateChange,
  });

  useBrowsePageWindow({
    rootId,
    total: libraryTotal,
    layoutMode,
    loadedOffset: browseWindowOffset,
    loadedLimit: browseWindowLimit,
    catalogRevision,
    filter: browseFilter,
    onPage: handleBrowseWindowPage,
  });

  const handleRestartMediaWorker = useCallback(async () => {
    try {
      setMediaWorkerStatus(await restartMediaWorker());
      retryFailedPreviews();
    } catch (error: unknown) {
      console.error('Media worker restart failed', error);
    }
  }, [retryFailedPreviews, setMediaWorkerStatus]);

  const ingestFolderGrant = useCallback(
    async (folderGrantId: string) => {
      if (renameSessionRef.current) return;
      libraryScanAbortRef.current?.abort();
      const generation = libraryScanGenerationRef.current + 1;
      libraryScanGenerationRef.current = generation;
      let scanAbort: AbortController | null = null;
      setBrowseFilter(EMPTY_BROWSE_CLASSIFICATION_FILTER);
      setBrowseFilterError(null);
      setLibraryStatus('scanning');
      try {
        scanAbort = new AbortController();
        libraryScanAbortRef.current = scanAbort;
        const scan = await Effect.runPromise(
          scanLibraryFolder(folderGrantId, (progress) => {
            if (libraryScanGenerationRef.current === generation) setScanProgress(progress);
          }),
          { signal: scanAbort.signal },
        );
        if (libraryScanGenerationRef.current !== generation || renameSessionRef.current) return;
        const page = await readBrowsePage(scan.rootId, 0, BROWSE_WINDOW_PAGE_SIZE);
        if (libraryScanGenerationRef.current !== generation || renameSessionRef.current) return;
        setLibrary({
          rootId: scan.rootId,
          rootPath: scan.rootPath,
          total: page.total,
          offset: page.offset,
          assets: page.assets,
          issues: scan.issues,
          scanSummary: {
            discoveredCount: scan.discoveredCount,
            skippedCount: scan.skippedCount,
            removedLocationCount: scan.removedLocationCount,
            recoveredFromScanId: scan.recoveredFromScanId,
          },
        });
      } catch (error: unknown) {
        if (libraryScanGenerationRef.current !== generation) return;
        if (scanAbort?.signal.aborted) {
          setLibraryStatus(rootId ? 'ready' : 'idle');
          return;
        }
        const message = error instanceof Error ? error.message : String(error);
        setLibraryError(message);
      } finally {
        if (libraryScanAbortRef.current === scanAbort) {
          libraryScanAbortRef.current = null;
        }
      }
    },
    [rootId, setLibrary, setLibraryError, setLibraryStatus, setScanProgress],
  );

  const handleOpenFolder = useCallback(async () => {
    if (renameSessionRef.current) return;
    setLibraryStatus('selecting');
    try {
      const folderGrantId = await chooseLibraryFolder();
      if (!folderGrantId) {
        setLibraryStatus(rootId ? 'ready' : 'idle');
        return;
      }
      await ingestFolderGrant(folderGrantId);
    } catch (error: unknown) {
      const message = error instanceof Error ? error.message : String(error);
      setLibraryError(message);
    }
  }, [ingestFolderGrant, rootId, setLibraryError, setLibraryStatus]);

  const handleOpenSamples = useCallback(async () => {
    if (renameSessionRef.current) return;
    setLibraryStatus('selecting');
    try {
      const folderGrantId = await openSampleLibrary();
      if (!folderGrantId) {
        setLibraryStatus(rootId ? 'ready' : 'idle');
        return;
      }
      await ingestFolderGrant(folderGrantId);
    } catch (error: unknown) {
      const message = error instanceof Error ? error.message : String(error);
      setLibraryError(message);
    }
  }, [ingestFolderGrant, rootId, setLibraryError, setLibraryStatus]);

  useEffect(() => {
    if (typeof window === 'undefined' || window.__TAURI_INTERNALS__ === undefined) return undefined;
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    void import('@tauri-apps/api/event').then(({ listen }) => {
      if (disposed) return;
      void listen<string>(LIBRARY_EVENTS.folderGranted, (event) => {
        void ingestFolderGrant(event.payload);
      }).then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      });
      void listen<string>(LIBRARY_EVENTS.folderRejected, (event) => {
        recordDiagnostic(
          'warn',
          'library',
          event.payload === 'singleFolderRequired'
            ? 'Déposez un seul dossier à la fois.'
            : 'Déposez un dossier, pas des fichiers isolés.',
        );
      }).then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      });
      void listen<boolean>(LIBRARY_EVENTS.dropHover, (event) => {
        setDropHover(event.payload);
      }).then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      });
    });
    return () => {
      disposed = true;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [ingestFolderGrant]);

  const handleCancelLibraryScan = useCallback(() => {
    libraryScanAbortRef.current?.abort();
  }, []);

  const workspaceStyles = [
    styles.workspace,
    !sidebarVisible && inspectorVisible && styles.noSidebar,
    sidebarVisible && !inspectorVisible && styles.noInspector,
    !sidebarVisible && !inspectorVisible && styles.noSidePanels,
  ];
  const browseFilterActive = browseClassificationFilterIsActive(browseFilter);
  const browseFilterDisabled = !rootId || libraryStatus !== 'ready' || renameSession !== null;

  const selectLayout = (mode: Exclude<LayoutMode, 'focus'>) => {
    setLayoutMode(mode);
  };

  const activateFocus = useCallback(
    (itemId: string) => {
      selectLocation(itemId, 'replace');
      enterFocus();
    },
    [enterFocus, selectLocation],
  );

  const paletteCommands = useMemo<ReadonlyArray<PaletteCommand>>(
    () => [
      {
        id: 'open-folder',
        label: 'Ajouter un dossier',
        group: 'Bibliothèque',
        meta: '',
        icon: <FolderOpen size={15} />,
        disabled: renameSession !== null,
        run: () => void handleOpenFolder(),
      },
      {
        id: 'open-samples',
        label: 'Ouvrir les images d’exemple',
        group: 'Bibliothèque',
        meta: '',
        icon: <Image size={15} />,
        disabled: renameSession !== null,
        run: () => void handleOpenSamples(),
      },
      {
        id: 'restart-media-worker',
        label: 'Relancer le worker média',
        group: 'Maintenance',
        meta: '',
        icon: <RefreshCcw size={15} />,
        run: () => void handleRestartMediaWorker(),
      },
      {
        id: 'grid',
        label: 'Passer en grille',
        group: 'Disposition',
        meta: '',
        icon: <Grid3X3 size={15} />,
        run: () => setLayoutMode('grid'),
      },
      {
        id: 'canvas',
        label: 'Passer en canvas',
        group: 'Disposition',
        meta: '',
        icon: <Columns3 size={15} />,
        run: () => setLayoutMode('canvas'),
      },
      {
        id: layoutMode === 'focus' ? 'leave-focus' : 'focus',
        label: layoutMode === 'focus' ? 'Quitter le mode Focus' : 'Ouvrir la sélection en Focus',
        group: 'Disposition',
        meta: layoutMode === 'focus' ? 'Esc' : 'Entrée',
        icon: layoutMode === 'focus' ? <Minimize2 size={15} /> : <Maximize2 size={15} />,
        run: layoutMode === 'focus' ? exitFocus : enterFocus,
      },
      {
        id: 'select-all',
        label: 'Sélectionner toutes les images chargées',
        group: 'Sélection',
        meta: '⌘/Ctrl A',
        icon: <Grid3X3 size={15} />,
        run: selectAllAssets,
      },
      {
        id: 'rename-selection',
        label: 'Renommer la sélection',
        group: 'Sélection',
        meta: '',
        icon: <FilePenLine size={15} />,
        disabled: !rootId || selectedAssets.length === 0,
        run: handleOpenRename,
      },
      {
        id: 'reset-camera',
        label: 'Réinitialiser la caméra',
        group: 'Viewport',
        meta: '',
        icon: <RotateCw size={15} />,
        run: () => void resetViewportCamera(),
      },
      {
        id: 'rotate-clockwise',
        label: 'Tourner l’image à droite',
        group: 'Géométrie',
        meta: 'R',
        icon: <RotateCw size={15} />,
        run: () => void handleRotate('clockwise'),
      },
      {
        id: 'rotate-counterclockwise',
        label: 'Tourner l’image à gauche',
        group: 'Géométrie',
        meta: '⇧ R',
        icon: <RotateCcw size={15} />,
        run: () => void handleRotate('counterclockwise'),
      },
      {
        id: 'crop-original',
        label: 'Réinitialiser le recadrage',
        group: 'Géométrie',
        meta: '',
        icon: <Grid3X3 size={15} />,
        run: () => handleSetCrop(null),
      },
      {
        id: 'crop-square',
        label: 'Recadrer au format carré',
        group: 'Géométrie',
        meta: '',
        icon: <Grid3X3 size={15} />,
        run: () => handleSetCrop(1),
      },
      {
        id: 'sidebar',
        label: sidebarVisible ? 'Masquer la barre latérale' : 'Afficher la barre latérale',
        group: 'Interface',
        meta: '',
        icon: sidebarVisible ? <PanelLeftClose size={15} /> : <PanelLeftOpen size={15} />,
        run: toggleSidebar,
      },
      {
        id: 'inspector',
        label: inspectorVisible ? 'Masquer l’inspecteur' : 'Afficher l’inspecteur',
        group: 'Interface',
        meta: '',
        icon: inspectorVisible ? <PanelRightClose size={15} /> : <PanelRightOpen size={15} />,
        run: toggleInspector,
      },
      {
        id: 'theme',
        label: theme === 'dark' ? 'Passer en mode clair' : 'Passer en mode sombre',
        group: 'Interface',
        meta: '',
        icon: theme === 'dark' ? <Sun size={15} /> : <Moon size={15} />,
        run: () => setTheme(theme === 'dark' ? 'light' : 'dark'),
      },
      {
        id: 'diagnostic-console',
        label: diagnosticConsoleOpen
          ? 'Masquer le journal de diagnostic'
          : 'Afficher le journal de diagnostic',
        group: 'Interface',
        meta: 'Ctrl+Alt+J',
        icon: <Terminal size={15} />,
        run: toggleDiagnosticConsole,
      },
    ],
    [
      diagnosticConsoleOpen,
      enterFocus,
      exitFocus,
      handleOpenFolder,
      handleOpenSamples,
      handleOpenRename,
      handleRestartMediaWorker,
      handleRotate,
      handleSetCrop,
      inspectorVisible,
      layoutMode,
      renameSession,
      rootId,
      setLayoutMode,
      setTheme,
      selectAllAssets,
      selectedAssets.length,
      sidebarVisible,
      theme,
      toggleDiagnosticConsole,
      toggleInspector,
      toggleSidebar,
    ],
  );

  const normalizedQuery = paletteQuery.trim().toLocaleLowerCase('fr');
  const filteredCommands = paletteCommands.filter((command) =>
    `${command.label} ${command.group}`.toLocaleLowerCase('fr').includes(normalizedQuery),
  );

  const searchActive = normalizedQuery.length >= MIN_LIBRARY_SEARCH_LENGTH;

  const diagnosticSnapshot = useMemo<DiagnosticRuntimeSnapshot>(
    () => ({
      runtime:
        typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined ? 'tauri' : 'browser',
      libraryStatus,
      libraryTotal,
      libraryError,
      scanIssueCount: scanIssues.length,
      selectedCount: selectedLocationKeys.length,
      mediaHealth: mediaWorkerStatus.health,
      mediaAvailable: mediaWorkerStatus.available,
      mediaActiveJobs: mediaWorkerStatus.activeJobs,
      mediaQueuedJobs: mediaWorkerStatus.queuedJobs,
      mediaCompletedJobs,
      mediaFailedJobs,
      mediaRestartCount: mediaWorkerStatus.restartCount,
      rendererReady: rendererState.ready,
      rendererBackend: rendererState.backend,
      rendererAdapter: rendererState.adapter,
      instanceCount: rendererState.instanceCount,
      frameIndex: rendererState.frameIndex,
      lastFrameCpuMs: rendererState.lastFrameCpuMs,
      probe: diagnosticProbe,
    }),
    [
      diagnosticProbe,
      libraryError,
      libraryStatus,
      libraryTotal,
      mediaCompletedJobs,
      mediaFailedJobs,
      mediaWorkerStatus.activeJobs,
      mediaWorkerStatus.available,
      mediaWorkerStatus.health,
      mediaWorkerStatus.queuedJobs,
      mediaWorkerStatus.restartCount,
      rendererState.adapter,
      rendererState.backend,
      rendererState.frameIndex,
      rendererState.instanceCount,
      rendererState.lastFrameCpuMs,
      rendererState.ready,
      scanIssues.length,
      selectedLocationKeys.length,
    ],
  );

  const runPaletteCommand = (command: PaletteCommand) => {
    if (command.disabled) return;
    command.run();
    setPaletteQuery('');
    setCommandPaletteOpen(false);
  };

  const handleCommandPaletteOpenChange = (open: boolean) => {
    setCommandPaletteOpen(open);
    if (!open) setPaletteQuery('');
  };

  const openPaletteAsset = (asset: BrowseAsset) => {
    setFocusWindow(
      {
        rootId: asset.rootId,
        offset: asset.layoutIndex,
        total: libraryTotal,
        assets: [asset],
      },
      catalogRevision,
    );
    selectLocation(asset.locationKey, 'replace');
    enterFocus();
    setPaletteQuery('');
    setCommandPaletteOpen(false);
  };

  return (
    <AtlasTooltipProvider>
      <div
        data-testid="atlas-app"
        data-layout-mode={layoutMode}
        data-theme={theme}
        data-webview-ready-ms={WEBVIEW_READY_MS}
        {...stylex.props(
          styles.root,
          diagnosticConsoleOpen && styles.rootWithJournal,
          theme === 'light' && atlasLightTheme,
        )}
      >
        <header
          data-testid="atlas-toolbar"
          {...stylex.props(styles.toolbar)}
          data-tauri-drag-region
          role="toolbar"
          aria-label="Outils Infinite Viewer"
        >
          <div {...stylex.props(styles.toolbarStart)}>
            <div data-testid="app-mark" {...stylex.props(styles.mark)} aria-hidden="true">
              ∞
            </div>
            <div {...stylex.props(styles.titleGroup)}>
              <p {...stylex.props(styles.title)}>Infinite Viewer</p>
              <p {...stylex.props(styles.subtitle)}>Bibliothèque locale</p>
            </div>
          </div>

          <div
            data-testid="layout-switcher"
            {...stylex.props(styles.toolbarCenter)}
            role="group"
            aria-label="Mode de disposition"
          >
            {layoutMode === 'focus' ? (
              <IconButton
                label="Image précédente"
                icon={<ChevronLeft size={16} strokeWidth={1.7} />}
                disabled={!selectedAsset || selectedAsset.layoutIndex <= 0}
                onClick={() => navigateFocus(-1)}
              />
            ) : null}
            <IconButton
              data-testid="layout-grid"
              label="Grille"
              icon={<Grid3X3 size={16} strokeWidth={1.7} />}
              active={layoutMode === 'grid'}
              onClick={() => selectLayout('grid')}
            />
            <IconButton
              data-testid="layout-canvas"
              label="Canvas"
              icon={<Columns3 size={16} strokeWidth={1.7} />}
              active={layoutMode === 'canvas'}
              onClick={() => selectLayout('canvas')}
            />
            <IconButton
              data-testid="layout-focus"
              label={layoutMode === 'focus' ? 'Quitter Focus' : 'Focus'}
              icon={
                layoutMode === 'focus' ? (
                  <Minimize2 size={16} strokeWidth={1.7} />
                ) : (
                  <Maximize2 size={16} strokeWidth={1.7} />
                )
              }
              active={layoutMode === 'focus'}
              disabled={!selectedLocationKey}
              onClick={layoutMode === 'focus' ? exitFocus : enterFocus}
            />
            {layoutMode === 'focus' ? (
              <IconButton
                label="Image suivante"
                icon={<ChevronRight size={16} strokeWidth={1.7} />}
                disabled={!selectedAsset || selectedAsset.layoutIndex >= Math.max(libraryTotal - 1, 0)}
                onClick={() => navigateFocus(1)}
              />
            ) : null}
          </div>

          <div {...stylex.props(styles.toolbarEnd)}>
            <IconButton
              data-testid="open-folder"
              label="Ajouter un dossier"
              icon={
                libraryStatus === 'selecting' || libraryStatus === 'scanning' ? (
                  <LoaderCircle size={16} {...stylex.props(styles.spinning)} />
                ) : (
                  <FolderOpen size={16} strokeWidth={1.7} />
                )
              }
              disabled={
                renameSession !== null || libraryStatus === 'selecting' || libraryStatus === 'scanning'
              }
              onClick={() => void handleOpenFolder()}
            />
            <IconButton
              data-testid="command-palette-trigger"
              label="Rechercher ou commander"
              icon={<Command size={16} strokeWidth={1.7} />}
              active={commandPaletteOpen}
              aria-expanded={commandPaletteOpen}
              onClick={() => setCommandPaletteOpen(true)}
            />
            <IconButton
              label="Réinitialiser la caméra"
              icon={<RotateCw size={16} strokeWidth={1.7} />}
              onClick={() => void resetViewportCamera()}
            />
            <IconButton
              data-testid="theme-toggle"
              label={theme === 'dark' ? 'Passer en mode clair' : 'Passer en mode sombre'}
              icon={theme === 'dark' ? <Sun size={16} /> : <Moon size={16} />}
              onClick={() => setTheme(theme === 'dark' ? 'light' : 'dark')}
            />
          </div>
        </header>

        <div {...stylex.props(...workspaceStyles)}>
          <aside
            data-testid="atlas-sidebar"
            {...stylex.props(styles.sidePanel, styles.sidebar, !sidebarVisible && styles.hiddenPanel)}
            aria-hidden={!sidebarVisible}
            inert={!sidebarVisible}
          >
            <section {...stylex.props(styles.section)}>
              <p {...stylex.props(styles.sectionLabel)}>Bibliothèque</p>
              <div {...stylex.props(styles.navList)}>
                {collections.map(([label, count]) => (
                  <div
                    key={label}
                    aria-current="page"
                    {...stylex.props(styles.navItem, styles.navItemActive, styles.navItemStatic)}
                  >
                    {label}
                    <span {...stylex.props(styles.count)}>{count}</span>
                  </div>
                ))}
              </div>
            </section>
            <section {...stylex.props(styles.section)} aria-labelledby="browse-filter-heading">
              <div {...stylex.props(styles.filterHeader)}>
                <p
                  id="browse-filter-heading"
                  {...stylex.props(styles.sectionLabel, styles.filterSectionLabel)}
                >
                  Filtres
                </p>
                <span data-testid="filter-result" aria-live="polite" {...stylex.props(styles.filterResult)}>
                  {browseFilterLoading ? '…' : `${libraryTotal}/${catalogTotal}`}
                </span>
              </div>
              <div {...stylex.props(styles.filterGroup)}>
                <div {...stylex.props(styles.filterRow)} aria-label="Note minimale">
                  {[1, 2, 3, 4, 5].map((rating) => {
                    const active = browseFilter.minimumRating === rating;
                    return (
                      <button
                        key={rating}
                        type="button"
                        data-testid={`filter-rating-${rating}`}
                        aria-label={`Note minimale ${rating} sur 5`}
                        aria-pressed={active}
                        {...stylex.props(styles.filterButton, active && styles.filterButtonActive)}
                        disabled={browseFilterDisabled}
                        onClick={() =>
                          setBrowseFilter((current) => ({
                            ...current,
                            minimumRating: current.minimumRating === rating ? null : rating,
                          }))
                        }
                      >
                        {rating}+
                      </button>
                    );
                  })}
                </div>
                <button
                  type="button"
                  data-testid="filter-favorite"
                  aria-pressed={browseFilter.favoriteOnly}
                  {...stylex.props(
                    styles.filterButton,
                    styles.filterButtonWide,
                    browseFilter.favoriteOnly && styles.filterButtonActive,
                  )}
                  disabled={browseFilterDisabled}
                  onClick={() =>
                    setBrowseFilter((current) => ({
                      ...current,
                      favoriteOnly: !current.favoriteOnly,
                    }))
                  }
                >
                  <Heart size={13} aria-hidden="true" /> Favoris uniquement
                </button>
                <div {...stylex.props(styles.filterRow)} aria-label="Libellé">
                  {ASSET_LABELS.map((entry) => {
                    const active = browseFilter.label === entry.value;
                    return (
                      <button
                        key={entry.value}
                        type="button"
                        data-testid={`filter-label-${entry.value}`}
                        aria-label={`Libellé ${entry.label}`}
                        aria-pressed={active}
                        {...stylex.props(
                          styles.filterButton,
                          styles.filterButtonWide,
                          active && styles.filterButtonActive,
                        )}
                        disabled={browseFilterDisabled}
                        onClick={() =>
                          setBrowseFilter((current) => ({
                            ...current,
                            label: current.label === entry.value ? null : entry.value,
                          }))
                        }
                      >
                        {entry.label.slice(0, 1)}
                      </button>
                    );
                  })}
                </div>
                {browseFilterActive ? (
                  <button
                    type="button"
                    data-testid="filter-clear"
                    {...stylex.props(styles.filterClear)}
                    disabled={browseFilterDisabled}
                    onClick={() => setBrowseFilter(EMPTY_BROWSE_CLASSIFICATION_FILTER)}
                  >
                    Effacer les filtres
                  </button>
                ) : null}
                {browseFilterError ? (
                  <p role="alert" {...stylex.props(styles.filterError)}>
                    {browseFilterError}
                  </p>
                ) : null}
              </div>
            </section>
            <section {...stylex.props(styles.section)}>
              <p {...stylex.props(styles.sectionLabel)}>Sources</p>
              <div {...stylex.props(styles.navList)}>
                {rootPath ? (
                  <div {...stylex.props(styles.navItem, styles.navItemStatic)} title={rootPath}>
                    <span {...stylex.props(styles.sourcePath)}>{displayRootName(rootPath)}</span>
                    <span {...stylex.props(styles.count)}>LOCAL</span>
                  </div>
                ) : (
                  <button
                    type="button"
                    {...stylex.props(styles.navItem)}
                    disabled={renameSession !== null}
                    onClick={() => void handleOpenFolder()}
                  >
                    <FolderOpen size={14} /> Ajouter un dossier
                  </button>
                )}
              </div>
            </section>
          </aside>

          <ViewportRegion
            layoutMode={layoutMode}
            theme={theme}
            assets={assets}
            totalAssets={libraryTotal}
            windowOffset={browseWindowOffset}
            windowLimit={browseWindowLimit}
            selectedItemIds={selectedLocationKeys}
            activeItemId={selectedLocationKey}
            cropPreview={cropPreview}
            onItemSelect={selectLocation}
            onItemActivate={activateFocus}
            onOpenFolder={() => void handleOpenFolder()}
            onOpenSamples={() => void handleOpenSamples()}
            dropHover={dropHover}
            onCropPreviewChange={handleCropPreviewChange}
            onRendererStateChange={handleRendererStateChange}
          />

          <aside
            data-testid="atlas-inspector"
            {...stylex.props(styles.sidePanel, styles.inspector, !inspectorVisible && styles.hiddenPanel)}
            aria-hidden={!inspectorVisible}
            inert={!inspectorVisible}
          >
            {renameSession ? (
              <RenamePanel
                key={`${renameSession.rootId}:${
                  renameSession.historyOperation?.operationId ??
                  renameSession.selections.map((selection) => selection.locationKey).join('|')
                }`}
                rootId={renameSession.rootId}
                selections={renameSession.selections}
                {...(renameSession.historyOperation
                  ? { historyOperation: renameSession.historyOperation }
                  : {})}
                onClose={handleCloseRename}
                onCompleted={handleRenameCompleted}
                onResumeCompleted={handleRenameResumeCompleted}
                onResumeInvalidated={handleRenameResumeInvalidated}
                onExecutionLost={async () => {
                  if (rootId) await refreshRenameHistory(rootId);
                }}
              />
            ) : (
              <>
                <section {...stylex.props(styles.section)}>
                  <div {...stylex.props(styles.selectionHeader)}>
                    <p
                      ref={selectionLabelRef}
                      data-testid="inspector-selection-label"
                      tabIndex={-1}
                      {...stylex.props(styles.sectionLabel, styles.sectionLabelInline)}
                    >
                      Sélection
                    </p>
                    <button
                      ref={renameOpenTriggerRef}
                      type="button"
                      data-testid="rename-open"
                      {...stylex.props(styles.selectionAction)}
                      disabled={!rootId || selectedAssets.length === 0}
                      onClick={handleOpenRename}
                    >
                      <FilePenLine size={12} aria-hidden="true" /> Renommer
                    </button>
                  </div>
                  {latestRenameOperation?.availableAction === 'resume' ? (
                    <button
                      ref={renameHistoryTriggerRef}
                      type="button"
                      data-testid="rename-history-resume"
                      {...stylex.props(styles.renameHistoryAction)}
                      onClick={handleOpenRenameHistory}
                    >
                      Reprendre le renommage interrompu
                    </button>
                  ) : latestRenameOperation?.availableAction === 'undo' ? (
                    <button
                      ref={renameHistoryTriggerRef}
                      type="button"
                      data-testid="rename-history-undo"
                      {...stylex.props(styles.renameHistoryAction)}
                      onClick={handleOpenRenameHistory}
                    >
                      Rétablir le dernier renommage
                    </button>
                  ) : latestRenameOperation?.availableAction === 'reviewRoot' ? (
                    <button
                      ref={renameHistoryTriggerRef}
                      type="button"
                      data-testid="rename-history-attention"
                      {...stylex.props(styles.renameHistoryAction)}
                      onClick={handleOpenRenameHistory}
                    >
                      Renommage à vérifier
                    </button>
                  ) : null}
                </section>
                {selectedAsset ? (
                  <>
                    <p data-testid="inspector-name" {...stylex.props(styles.inspectorName)}>
                      {selectedAsset.fileName}
                    </p>
                    <p {...stylex.props(styles.inspectorPath)} title={selectedAsset.relativePath}>
                      {selectedAsset.relativePath}
                    </p>
                    {selectedLocationKeys.length > 1 ? (
                      <p {...stylex.props(styles.selectionNote)}>
                        {selectedLocationKeys.length.toLocaleString('fr-FR')} images sélectionnées · le
                        classement et la rotation s’appliquent au lot ; le recadrage concerne l’image active.
                      </p>
                    ) : null}
                    <InspectorNote assetId={selectedAsset.assetId} />
                  </>
                ) : (
                  <InspectorNote assetId={null} />
                )}
                <dl {...stylex.props(styles.definitionList)}>
                  <dt {...stylex.props(styles.term)}>Éléments</dt>
                  <dd {...stylex.props(styles.value)}>{selectedLocationKeys.length}</dd>
                  <dt {...stylex.props(styles.term)}>Dimensions</dt>
                  <dd {...stylex.props(styles.value)}>{formatDimensions(selectedAsset)}</dd>
                  <dt {...stylex.props(styles.term)}>Format</dt>
                  <dd {...stylex.props(styles.value)}>{selectedAsset?.mediaType.toUpperCase() ?? '—'}</dd>
                  <dt {...stylex.props(styles.term)}>Disposition</dt>
                  <dd {...stylex.props(styles.value)}>{layoutMode}</dd>
                  <dt {...stylex.props(styles.term)}>Rotation</dt>
                  <dd {...stylex.props(styles.value)}>
                    {selectedAsset ? `${selectedAsset.quarterTurns * 90}°` : '—'}
                  </dd>
                  <dt {...stylex.props(styles.term)}>Redressement</dt>
                  <dd {...stylex.props(styles.value)}>
                    {cropDisplayAsset ? `${cropDisplayAsset.straightenDegrees.toFixed(1)}°` : '—'}
                  </dd>
                  <dt {...stylex.props(styles.term)}>Recadrage</dt>
                  <dd {...stylex.props(styles.value)}>{formatCrop(cropDisplayAsset)}</dd>
                </dl>
                {selectedAsset ? (
                  <section {...stylex.props(styles.geometryControls)} aria-label="Géométrie de l’image">
                    <div {...stylex.props(styles.controlHeader)}>
                      <span>
                        Rotation non destructive
                        {selectedLocationKeys.length > 1
                          ? ` · ${selectedLocationKeys.length.toLocaleString('fr-FR')} images`
                          : ''}
                      </span>
                      {geometrySaving ? (
                        <span {...stylex.props(styles.controlSaving)}>ENREGISTREMENT…</span>
                      ) : null}
                    </div>
                    <div {...stylex.props(styles.geometryButtonRow)}>
                      <button
                        type="button"
                        {...stylex.props(styles.geometryButton)}
                        disabled={geometrySaving || cropDraft !== null}
                        onClick={() => void handleRotate('counterclockwise')}
                      >
                        <RotateCcw size={15} /> Gauche
                      </button>
                      <button
                        type="button"
                        {...stylex.props(styles.geometryButton)}
                        disabled={geometrySaving || cropDraft !== null}
                        onClick={() => void handleRotate('clockwise')}
                      >
                        <RotateCw size={15} /> Droite
                      </button>
                    </div>
                    <p {...stylex.props(styles.cropHeading)}>Redressement fin · image active</p>
                    <div {...stylex.props(styles.straightenRow)}>
                      <input
                        type="range"
                        min={-45}
                        max={45}
                        step={0.1}
                        value={cropDisplayAsset?.straightenDegrees ?? 0}
                        {...stylex.props(styles.straightenSlider)}
                        aria-label="Angle de redressement"
                        disabled={geometrySaving}
                        onChange={(event) => handleStraightenChange(Number(event.currentTarget.value))}
                      />
                      <output {...stylex.props(styles.straightenValue)}>
                        {(cropDisplayAsset?.straightenDegrees ?? 0).toFixed(1)}°
                      </output>
                    </div>
                    <button
                      type="button"
                      {...stylex.props(styles.straightenReset)}
                      disabled={geometrySaving || (cropDisplayAsset?.straightenDegrees ?? 0) === 0}
                      onClick={() => handleStraightenChange(0)}
                    >
                      Réinitialiser le redressement
                    </button>
                    <p {...stylex.props(styles.cropHeading)}>Ratio de recadrage · image active</p>
                    <div
                      {...stylex.props(styles.cropPresetGrid)}
                      role="group"
                      aria-label="Ratio de recadrage"
                    >
                      <button
                        type="button"
                        {...stylex.props(
                          styles.cropPresetButton,
                          cropDraft?.assetId === selectedAsset.assetId &&
                            cropDraft.lockedAspectRatio === null &&
                            styles.cropPresetButtonActive,
                        )}
                        aria-pressed={
                          cropDraft?.assetId === selectedAsset.assetId && cropDraft.lockedAspectRatio === null
                        }
                        disabled={geometrySaving}
                        onClick={handleSetFreeCrop}
                      >
                        Libre
                      </button>
                      {CROP_PRESETS.map((preset) => {
                        const active = isCropPresetActive(cropDisplayAsset, preset.aspectRatio);
                        return (
                          <button
                            key={preset.label}
                            type="button"
                            {...stylex.props(
                              styles.cropPresetButton,
                              active && styles.cropPresetButtonActive,
                            )}
                            aria-pressed={active}
                            disabled={geometrySaving || (active && cropDraft === null)}
                            onClick={() => handleSetCrop(preset.aspectRatio)}
                          >
                            {preset.label}
                          </button>
                        );
                      })}
                    </div>
                    {cropDraft ? (
                      <>
                        <p {...stylex.props(styles.cropPending)}>
                          Aperçu non destructif · Entrée applique · Échap annule
                        </p>
                        <div {...stylex.props(styles.cropActionRow)}>
                          <button
                            type="button"
                            {...stylex.props(styles.geometryButton)}
                            disabled={geometrySaving}
                            onClick={handleCancelCrop}
                          >
                            Annuler
                          </button>
                          <button
                            type="button"
                            {...stylex.props(styles.geometryButton, styles.cropApplyButton)}
                            disabled={geometrySaving}
                            onClick={() => void handleApplyCrop()}
                          >
                            Appliquer
                          </button>
                        </div>
                      </>
                    ) : null}
                    {geometryError ? <p {...stylex.props(styles.geometryError)}>{geometryError}</p> : null}
                  </section>
                ) : null}
                {selectedAsset ? (
                  <section {...stylex.props(styles.classification)} aria-label="Classement de l’image">
                    <div {...stylex.props(styles.controlHeader)}>
                      <span>
                        Classement
                        {selectedLocationKeys.length > 1
                          ? ` · ${selectedLocationKeys.length.toLocaleString('fr-FR')} images`
                          : ''}
                      </span>
                      {classificationSaving ? (
                        <span {...stylex.props(styles.controlSaving)}>ENREGISTREMENT…</span>
                      ) : null}
                    </div>
                    <div {...stylex.props(styles.ratingRow)} role="group" aria-label="Note">
                      {[1, 2, 3, 4, 5].map((rating) => (
                        <button
                          key={rating}
                          type="button"
                          data-testid={`inspector-rating-${rating.toString()}`}
                          {...stylex.props(
                            styles.ratingButton,
                            rating <= selectedAsset.rating && styles.ratingButtonActive,
                          )}
                          aria-label={`${rating.toString()} étoile${rating > 1 ? 's' : ''}`}
                          aria-pressed={selectedAsset.rating === rating}
                          disabled={classificationSaving}
                          onClick={() =>
                            void handleClassificationChange({
                              rating: selectedAsset.rating === rating ? 0 : rating,
                            })
                          }
                        >
                          <Star size={16} fill={rating <= selectedAsset.rating ? 'currentColor' : 'none'} />
                        </button>
                      ))}
                    </div>
                    <button
                      type="button"
                      data-testid="inspector-favorite"
                      {...stylex.props(
                        styles.favoriteButton,
                        selectedAsset.favorite && styles.favoriteButtonActive,
                      )}
                      aria-pressed={selectedAsset.favorite}
                      disabled={classificationSaving}
                      onClick={() => void handleClassificationChange({ favorite: !selectedAsset.favorite })}
                    >
                      <Heart size={14} fill={selectedAsset.favorite ? 'currentColor' : 'none'} />
                      {selectedAsset.favorite ? 'Dans les favoris' : 'Ajouter aux favoris'}
                    </button>
                    <div {...stylex.props(styles.labelRow)} role="group" aria-label="Étiquette">
                      {ASSET_LABELS.map((entry) => {
                        const active = selectedAsset.label === entry.value;
                        return (
                          <button
                            key={entry.value}
                            type="button"
                            data-testid={`inspector-label-${entry.value}`}
                            {...stylex.props(styles.labelButton, active && styles.labelButtonActive)}
                            aria-label={`Étiquette ${entry.label}`}
                            aria-pressed={active}
                            title={entry.label}
                            disabled={classificationSaving}
                            onClick={() =>
                              void handleClassificationChange({ label: active ? null : entry.value })
                            }
                          >
                            <span aria-hidden="true">{entry.label.slice(0, 1)}</span>
                          </button>
                        );
                      })}
                    </div>
                    {classificationError ? (
                      <p {...stylex.props(styles.classificationError)}>{classificationError}</p>
                    ) : null}
                  </section>
                ) : null}
              </>
            )}
          </aside>
        </div>

        {diagnosticConsoleOpen ? <DiagnosticConsole snapshot={diagnosticSnapshot} /> : null}

        <footer data-testid="atlas-status" {...stylex.props(styles.status)}>
          <IconButton
            label={
              diagnosticConsoleOpen
                ? 'Masquer le journal de diagnostic'
                : diagnosticErrorCount > 0
                  ? `Afficher le journal de diagnostic (${diagnosticErrorCount} erreur(s))`
                  : 'Afficher le journal de diagnostic'
            }
            icon={<Terminal size={14} />}
            active={diagnosticConsoleOpen}
            data-testid="diagnostic-console-toggle"
            onClick={toggleDiagnosticConsole}
          />
          <IconButton
            label={sidebarVisible ? 'Masquer la barre latérale' : 'Afficher la barre latérale'}
            icon={sidebarVisible ? <PanelLeftClose size={14} /> : <PanelLeftOpen size={14} />}
            onClick={toggleSidebar}
          />
          <IconButton
            label={inspectorVisible ? 'Masquer l’inspecteur' : 'Afficher l’inspecteur'}
            icon={inspectorVisible ? <PanelRightClose size={14} /> : <PanelRightOpen size={14} />}
            onClick={toggleInspector}
          />
          <SlidersHorizontal size={13} aria-hidden="true" />
          {libraryStatus === 'scanning' ? (
            <>
              <span role="status" aria-live="polite" data-testid="library-scan-progress">
                <LoaderCircle size={12} {...stylex.props(styles.spinning)} />{' '}
                {scanProgress
                  ? `Indexation ${scanProgress.processedCount.toLocaleString('fr-FR')}/${scanProgress.totalCount.toLocaleString('fr-FR')} · ${scanProgress.committedCount.toLocaleString('fr-FR')} au catalogue`
                  : 'Préparation de l’indexation…'}
              </span>
              <button
                type="button"
                data-testid="library-scan-cancel"
                {...stylex.props(styles.statusAction)}
                onClick={handleCancelLibraryScan}
              >
                Annuler
              </button>
            </>
          ) : null}
          {libraryStatus === 'ready' && scanSummary ? (
            <span role="status" aria-live="polite" data-testid="library-scan-summary">
              {formatScanSummary(scanSummary)}
            </span>
          ) : null}
          {libraryStatus === 'error' && libraryError ? (
            <span {...stylex.props(styles.statusError)}>
              <AlertTriangle size={12} /> {libraryError}
            </span>
          ) : null}
          {focusNavigationError ? (
            <span {...stylex.props(styles.statusError)}>
              <AlertTriangle size={12} /> {focusNavigationError}
            </span>
          ) : null}
          {scanIssues.length > 0 ? (
            <span {...stylex.props(styles.statusWarning)}>
              <AlertTriangle size={12} /> {scanIssues.length.toLocaleString('fr-FR')} avertissement(s)
            </span>
          ) : null}
          {mediaWorkerFailure ? (
            <span role="status" aria-live="polite" {...stylex.props(styles.statusWarning)}>
              <AlertTriangle size={12} /> {mediaFailureLabel(mediaWorkerFailure.code)}
              {mediaWorkerFailure.retryable ? (
                <button
                  type="button"
                  data-testid="media-preview-retry"
                  {...stylex.props(styles.statusAction)}
                  onClick={retryFailedPreviews}
                >
                  Réessayer
                </button>
              ) : null}
            </span>
          ) : null}
          <span>
            Média{' '}
            <strong data-testid="media-worker-health" {...stylex.props(styles.statusStrong)}>
              {mediaWorkerStatus.health}
            </strong>
            {mediaWorkerStatus.available
              ? ` · ${mediaWorkerStatus.activeJobs}/${mediaWorkerStatus.queuedJobs}`
              : mediaWorkerStatus.nextRestartDelayMs !== null
                ? ` · reprise dans ${Math.ceil(mediaWorkerStatus.nextRestartDelayMs / 1000)} s`
                : ' · indisponible'}
            {mediaWorkerStatus.restartCount > 0 ? ` · r${mediaWorkerStatus.restartCount}` : ''}
          </span>
          {mediaWorkerStatus.health === 'crashed' || mediaWorkerStatus.health === 'degraded' ? (
            <button
              type="button"
              data-testid="media-worker-restart"
              {...stylex.props(styles.statusAction)}
              onClick={() => void handleRestartMediaWorker()}
            >
              Relancer
            </button>
          ) : null}
          <span>
            Catalogue{' '}
            <strong data-testid="library-total" {...stylex.props(styles.statusStrong)}>
              {libraryTotal.toLocaleString('fr-FR')}
            </strong>
          </span>
          <span>
            Renderer{' '}
            <strong data-testid="renderer-backend" {...stylex.props(styles.statusStrong)}>
              {rendererState.backend}
            </strong>
          </span>
          <span>
            Instances <strong {...stylex.props(styles.statusStrong)}>{rendererState.instanceCount}</strong>
          </span>
          <span>
            CPU{' '}
            <strong data-testid="renderer-cpu" {...stylex.props(styles.statusStrong)}>
              {rendererState.lastFrameCpuMs.toFixed(2)} ms
            </strong>
          </span>
          <span {...stylex.props(styles.statusSpacer)} />
          <span>{rendererState.adapter}</span>
          <Info size={13} aria-hidden="true" />
        </footer>

        <Dialog.Root open={commandPaletteOpen} onOpenChange={handleCommandPaletteOpenChange}>
          <Dialog.Portal>
            <Dialog.Backdrop {...stylex.props(styles.paletteBackdrop)} />
            <Dialog.Popup
              data-testid="command-palette"
              aria-label="Palette de commandes"
              initialFocus={paletteInputRef}
              {...stylex.props(styles.palette, theme === 'light' && atlasLightTheme)}
            >
              <div {...stylex.props(styles.paletteHeader)}>
                <Command size={16} strokeWidth={1.7} aria-hidden="true" />
                <input
                  data-testid="command-palette-input"
                  ref={paletteInputRef}
                  value={paletteQuery}
                  onChange={(event) => setPaletteQuery(event.currentTarget.value)}
                  placeholder="Rechercher une image ou une commande…"
                  aria-label="Rechercher une image ou une commande"
                  {...stylex.props(styles.paletteInput)}
                />
                <Dialog.Close
                  aria-label="Fermer la palette de commandes"
                  {...stylex.props(styles.paletteEscape)}
                >
                  Esc
                </Dialog.Close>
              </div>
              <div {...stylex.props(styles.paletteList)}>
                {filteredCommands.length > 0 ? (
                  <>
                    <p {...stylex.props(styles.paletteGroupLabel)}>Commandes</p>
                    {filteredCommands.map((command) => (
                      <button
                        key={command.id}
                        type="button"
                        data-testid={`command-${command.id}`}
                        {...stylex.props(styles.paletteCommand)}
                        disabled={command.disabled}
                        onClick={() => runPaletteCommand(command)}
                      >
                        <span {...stylex.props(styles.paletteCommandIcon)}>{command.icon}</span>
                        <span>{command.label}</span>
                        <span {...stylex.props(styles.paletteCommandMeta)}>{command.meta}</span>
                      </button>
                    ))}
                  </>
                ) : null}
                {searchActive ? (
                  <div data-testid="library-search-results" aria-live="polite">
                    <p {...stylex.props(styles.paletteGroupLabel)}>Images</p>
                    {!rootId ? (
                      <div {...stylex.props(styles.paletteSearchStatus)}>
                        Ajoutez d’abord un dossier pour rechercher dans la bibliothèque.
                      </div>
                    ) : librarySearch.status === 'error' ? (
                      <div role="alert" {...stylex.props(styles.paletteSearchStatus)}>
                        {librarySearch.error}
                      </div>
                    ) : librarySearch.status === 'success' && librarySearch.page?.assets.length === 0 ? (
                      <div {...stylex.props(styles.paletteSearchStatus)}>
                        Aucune image trouvée. Essayez un nom de fichier ou un dossier.
                      </div>
                    ) : librarySearch.status === 'success' && librarySearch.page ? (
                      librarySearch.page.assets.map((asset) => (
                        <button
                          key={asset.locationKey}
                          type="button"
                          data-testid="library-search-result"
                          {...stylex.props(styles.paletteCommand)}
                          onClick={() => openPaletteAsset(asset)}
                        >
                          <Image size={15} aria-hidden="true" {...stylex.props(styles.paletteCommandIcon)} />
                          <span {...stylex.props(styles.paletteResultText)}>
                            <span {...stylex.props(styles.paletteResultName)}>{asset.fileName}</span>
                            <span {...stylex.props(styles.paletteResultPath)}>{asset.relativePath}</span>
                          </span>
                          <span {...stylex.props(styles.paletteCommandMeta)}>
                            {asset.width && asset.height
                              ? `${asset.width.toLocaleString('fr-FR')} × ${asset.height.toLocaleString('fr-FR')}`
                              : asset.mediaType}
                          </span>
                        </button>
                      ))
                    ) : (
                      <div {...stylex.props(styles.paletteSearchStatus)}>Recherche…</div>
                    )}
                  </div>
                ) : filteredCommands.length === 0 ? (
                  <div {...stylex.props(styles.paletteEmpty)}>
                    Saisissez au moins {MIN_LIBRARY_SEARCH_LENGTH} caractères pour rechercher une image.
                  </div>
                ) : null}
              </div>
            </Dialog.Popup>
          </Dialog.Portal>
        </Dialog.Root>
      </div>
    </AtlasTooltipProvider>
  );
}
