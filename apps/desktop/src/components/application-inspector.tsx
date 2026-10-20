import type {
  AssetClassification,
  BrowseAsset,
  LayoutMode,
  PhotoInspectInfo,
  RenameExecutionResult,
  RenameOperationSummary,
  SourceQueryRenameOperationSummary,
  RenamePreviewResult,
  RenameResumeResult,
  RotationDirection,
} from '@infinite-viewer/contracts';
import * as stylex from '@stylexjs/stylex';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import { lazy, Suspense, type RefObject } from 'react';

import type { CropDraft } from '../geometry-model';
import type { SourceQueryRenameSession } from '../source-query-rename-session';
import type { RenameSession } from '../hooks/use-rename-session';
import { AssetClassificationControls } from './asset-classification-controls';
import { PhotoEditControls } from './photo-edit-controls';
import { AssetGeometryControls } from './asset-geometry-controls';
import { assetGeometryControlsPresentation } from './asset-geometry-controls-model';
import { AssetMetadata } from './asset-metadata';
import { renameSessionKey } from './application-inspector-model';
import { DeferredSurfacePreload } from './application-deferred-surfaces';
import { DeferredSurfaceFallback } from './deferred-surface-fallback';
import { InspectorSelectionHeader } from './inspector-selection-header';

const loadRenamePanel = () => import('./rename-panel').then(({ RenamePanel }) => ({ default: RenamePanel }));
const LazyRenamePanel = lazy(loadRenamePanel);

const loadRenamePanelView = () =>
  import('./rename-panel-view').then(({ RenamePanelView }) => ({ default: RenamePanelView }));
const LazyRenamePanelView = lazy(loadRenamePanelView);

function preloadRenameSurfaces() {
  void Promise.allSettled([loadRenamePanel(), loadRenamePanelView()]);
}

export interface ApplicationInspectorProps {
  readonly onNotePersist?: () => Promise<void>;
  readonly visible: boolean;
  readonly rootId: string | null;
  readonly layoutMode: LayoutMode;
  readonly renameSession: RenameSession | null;
  readonly latestRenameOperation: Pick<
    RenameOperationSummary | SourceQueryRenameOperationSummary,
    'availableAction'
  > | null;
  readonly sourceQueryRenameSession?: SourceQueryRenameSession | null;
  readonly renameAvailable?: boolean;
  readonly selectedAsset: BrowseAsset | null;
  readonly selectedAssetCount: number;
  readonly selectedLocationCount: number;
  readonly cropDisplayAsset: BrowseAsset | null;
  readonly cropDraft: CropDraft | null;
  readonly geometrySaving: boolean;
  readonly geometryError: string | null;
  readonly classificationSaving: boolean;
  readonly classificationError: string | null;
  readonly editingControlsVisible: boolean;
  readonly rotationControlsVisible: boolean;
  readonly favoritesVisible: boolean;
  readonly selectionLabelRef: RefObject<HTMLParagraphElement | null>;
  readonly renameOpenTriggerRef: RefObject<HTMLButtonElement | null>;
  readonly renameHistoryTriggerRef: RefObject<HTMLButtonElement | null>;
  readonly onOpenRename: () => void;
  readonly onOpenRenameHistory: () => void;
  readonly onCloseRename: () => void;
  readonly onRenameCompleted: (preview: RenamePreviewResult, result: RenameExecutionResult) => Promise<void>;
  readonly onRenameResumeCompleted: (result: RenameResumeResult) => Promise<void>;
  readonly onRenameResumeInvalidated: (rootId: string, operationId: string) => Promise<void>;
  readonly onRefreshRenameHistory: (rootId: string | null) => Promise<void>;
  readonly onRotate: (direction: RotationDirection) => Promise<void> | void;
  readonly onStraightenChange: (straightenDegrees: number) => void;
  readonly onSetFreeCrop: () => void;
  readonly onSetCrop: (aspectRatio: number | null) => void;
  readonly onCancelCrop: () => void;
  readonly onApplyCrop: () => Promise<void> | void;
  readonly onClassificationChange: (
    changes: Partial<Omit<AssetClassification, 'assetId'>>,
  ) => Promise<void> | void;
  readonly inspectInfo?: PhotoInspectInfo | null;
}

const styles = stylex.create({
  root: {
    minWidth: 0,
    minHeight: 0,
    overflowX: 'hidden',
    overflowY: 'auto',
    borderLeft: 0,
    backgroundColor: viewerTokens.chrome,
    transition: 'opacity 120ms ease',
  },
  hidden: {
    opacity: 0,
    pointerEvents: 'none',
  },
});

export function ApplicationInspector({
  visible,
  rootId,
  layoutMode,
  renameSession,
  sourceQueryRenameSession = null,
  latestRenameOperation,
  selectedAsset,
  selectedAssetCount,
  renameAvailable = Boolean(rootId && selectedAssetCount > 0),
  selectedLocationCount,
  cropDisplayAsset,
  cropDraft,
  geometrySaving,
  geometryError,
  classificationSaving,
  classificationError,
  editingControlsVisible,
  rotationControlsVisible,
  favoritesVisible,
  selectionLabelRef,
  renameOpenTriggerRef,
  renameHistoryTriggerRef,
  onOpenRename,
  onOpenRenameHistory,
  onCloseRename,
  onRenameCompleted,
  onRenameResumeCompleted,
  onRenameResumeInvalidated,
  onRefreshRenameHistory,
  onRotate,
  onStraightenChange,
  onSetFreeCrop,
  onSetCrop,
  onCancelCrop,
  onApplyCrop,
  onClassificationChange,
  onNotePersist,
  inspectInfo = null,
}: ApplicationInspectorProps) {
  const geometryControls = assetGeometryControlsPresentation(editingControlsVisible, rotationControlsVisible);

  return (
    <aside
      data-testid="atlas-inspector"
      {...stylex.props(styles.root, !visible && styles.hidden)}
      aria-hidden={!visible}
      inert={!visible}
    >
      <DeferredSurfacePreload preload={preloadRenameSurfaces} />
      {sourceQueryRenameSession ? (
        <Suspense
          fallback={<DeferredSurfaceFallback label="Chargement du renommage…" onCancel={onCloseRename} />}
        >
          <LazyRenamePanelView
            key={sourceQueryRenameSession.driver.contextKey}
            driver={sourceQueryRenameSession.driver}
            {...(sourceQueryRenameSession.historyOperation
              ? { historyOperation: sourceQueryRenameSession.historyOperation }
              : {})}
            onClose={onCloseRename}
          />
        </Suspense>
      ) : renameSession ? (
        <Suspense
          fallback={<DeferredSurfaceFallback label="Chargement du renommage…" onCancel={onCloseRename} />}
        >
          <LazyRenamePanel
            key={renameSessionKey(renameSession)}
            rootId={renameSession.rootId}
            selections={renameSession.selections}
            {...(renameSession.historyOperation ? { historyOperation: renameSession.historyOperation } : {})}
            onClose={onCloseRename}
            onCompleted={onRenameCompleted}
            onResumeCompleted={onRenameResumeCompleted}
            onResumeInvalidated={onRenameResumeInvalidated}
            onExecutionLost={() => onRefreshRenameHistory(rootId)}
          />
        </Suspense>
      ) : (
        <>
          <InspectorSelectionHeader
            selectionLabelRef={selectionLabelRef}
            renameOpenTriggerRef={renameOpenTriggerRef}
            renameHistoryTriggerRef={renameHistoryTriggerRef}
            renameAvailable={renameAvailable}
            historyAction={latestRenameOperation?.availableAction}
            onOpenRename={onOpenRename}
            onOpenRenameHistory={onOpenRenameHistory}
          />
          <AssetMetadata
            onNotePersist={onNotePersist}
            asset={selectedAsset}
            displayAsset={cropDisplayAsset}
            selectionCount={selectedLocationCount}
            layoutMode={layoutMode}
            inspectInfo={inspectInfo}
          />
          {selectedAsset && geometryControls.visible ? (
            <AssetGeometryControls
              asset={selectedAsset}
              displayAsset={cropDisplayAsset ?? selectedAsset}
              selectionCount={selectedLocationCount}
              saving={geometrySaving}
              error={geometryError}
              draft={cropDraft}
              editingControlsVisible={editingControlsVisible}
              rotationControlsVisible={rotationControlsVisible}
              onRotate={onRotate}
              onStraightenChange={onStraightenChange}
              onSetFreeCrop={onSetFreeCrop}
              onSetCrop={onSetCrop}
              onCancelCrop={onCancelCrop}
              onApplyCrop={onApplyCrop}
            />
          ) : null}
          {selectedAsset && layoutMode === 'focus' && selectedLocationCount === 1 ? (
            <PhotoEditControls
              key={selectedAsset.locationKey}
              asset={selectedAsset}
              cropEditing={cropDraft !== null}
            />
          ) : null}
          {selectedAsset ? (
            <AssetClassificationControls
              asset={selectedAsset}
              selectionCount={selectedLocationCount}
              saving={classificationSaving}
              error={classificationError}
              favoritesVisible={favoritesVisible}
              onChange={onClassificationChange}
            />
          ) : null}
        </>
      )}
    </aside>
  );
}
