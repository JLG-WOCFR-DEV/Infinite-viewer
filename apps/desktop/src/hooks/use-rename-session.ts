import type {
  BrowseAsset,
  BrowseClassificationFilter,
  BrowseLocationsPage,
  BrowsePage,
  BrowseSort,
  RenameExecutionResult,
  RenameOperationSummary,
  RenamePreviewResult,
  RenameResumeResult,
} from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';

import { readBrowseLocations, readBrowsePage } from '../services/library-service';
import { findLatestActionableRenameOperation } from '../services/rename-service';
import { useLibraryStore, type LibraryStatus } from '../stores/use-library-store';
import { BROWSE_WINDOW_PAGE_SIZE } from './browse-window-scheduling';

type RenameHistoryOperation = RenameOperationSummary & {
  readonly availableAction: 'undo' | 'resume' | 'reviewRoot';
};

export interface RenameSession {
  readonly rootId: string;
  readonly selections: ReadonlyArray<{ readonly assetId: string; readonly locationKey: string }>;
  readonly historyOperation?: RenameHistoryOperation;
}

export interface InvalidatedRenameResume {
  readonly rootId: string;
  readonly operationId: string;
  readonly revision: string;
}

function sameIdentifier(left: string, right: string): boolean {
  return left.toLowerCase() === right.toLowerCase();
}

export function visibleRenameSession(
  session: RenameSession | null,
  rootId: string | null,
): RenameSession | null {
  return session && rootId && sameIdentifier(session.rootId, rootId) ? session : null;
}

export function visibleRenameOperation(
  operation: RenameOperationSummary | null,
  rootId: string | null,
): RenameOperationSummary | null {
  return operation && rootId && sameIdentifier(operation.rootId, rootId) ? operation : null;
}

export function createRenameSelectionSession(
  rootId: string | null,
  assets: ReadonlyArray<BrowseAsset>,
): RenameSession | null {
  if (!rootId || assets.length === 0) return null;
  return {
    rootId,
    selections: assets.map((asset) => ({ assetId: asset.assetId, locationKey: asset.locationKey })),
  };
}

export function createRenameHistorySession(
  rootId: string | null,
  operation: RenameOperationSummary | null,
): RenameSession | null {
  const action = operation?.availableAction;
  if (
    !rootId ||
    !operation ||
    !sameIdentifier(operation.rootId, rootId) ||
    (action !== 'undo' && action !== 'resume' && action !== 'reviewRoot')
  ) {
    return null;
  }
  return {
    rootId,
    selections: [],
    historyOperation: { ...operation, availableAction: action },
  };
}

export function isInvalidatedRenameResume(
  operation: RenameOperationSummary | null,
  invalidated: InvalidatedRenameResume | null,
): boolean {
  return Boolean(
    operation?.availableAction === 'resume' &&
    invalidated &&
    sameIdentifier(operation.rootId, invalidated.rootId) &&
    sameIdentifier(operation.operationId, invalidated.operationId) &&
    operation.revision === invalidated.revision,
  );
}

export interface UseRenameSessionOptions {
  readonly rootId: string | null;
  readonly selectedAssets: ReadonlyArray<BrowseAsset>;
  readonly inspectorVisible: boolean;
  readonly browseFilter: BrowseClassificationFilter;
  readonly browseCollectionId: string | null;
  readonly browseSort: BrowseSort;
  readonly browseFolderPrefix: string | null;
  readonly sessionRef: RefObject<RenameSession | null>;
  readonly invalidateLibraryScan: () => void;
  readonly setLibraryStatus: (status: LibraryStatus) => void;
  readonly toggleInspector: () => void;
  readonly reconcileRenameRefresh: (page: BrowsePage, renamed: BrowseLocationsPage) => void;
}

export interface RenameSessionState {
  readonly session: RenameSession | null;
  readonly latestOperation: RenameOperationSummary | null;
  readonly renameOpenTriggerRef: RefObject<HTMLButtonElement | null>;
  readonly renameHistoryTriggerRef: RefObject<HTMLButtonElement | null>;
  readonly selectionLabelRef: RefObject<HTMLParagraphElement | null>;
  readonly open: () => void;
  readonly openHistory: () => void;
  readonly close: () => void;
  readonly completed: (preview: RenamePreviewResult, result: RenameExecutionResult) => Promise<void>;
  readonly resumeCompleted: (result: RenameResumeResult) => Promise<void>;
  readonly resumeInvalidated: (rootId: string, operationId: string) => Promise<void>;
  readonly refreshHistory: (rootId: string | null) => Promise<void>;
}

export function useRenameSession({
  rootId,
  selectedAssets,
  inspectorVisible,
  browseFilter,
  browseCollectionId,
  browseSort,
  browseFolderPrefix,
  sessionRef,
  invalidateLibraryScan,
  setLibraryStatus,
  toggleInspector,
  reconcileRenameRefresh,
}: UseRenameSessionOptions): RenameSessionState {
  const [session, setSession] = useState<RenameSession | null>(null);
  const [latestOperation, setLatestOperation] = useState<RenameOperationSummary | null>(null);
  const renameOpenTriggerRef = useRef<HTMLButtonElement>(null);
  const renameHistoryTriggerRef = useRef<HTMLButtonElement>(null);
  const selectionLabelRef = useRef<HTMLParagraphElement>(null);
  const restoreHistoryFocusRef = useRef(false);
  const historyGenerationRef = useRef(0);
  const historyRootRef = useRef<string | null>(null);
  const invalidatedResumeRef = useRef<InvalidatedRenameResume | null>(null);

  const refreshHistory = useCallback(async (requestedRootId: string | null) => {
    const generation = historyGenerationRef.current + 1;
    historyGenerationRef.current = generation;
    historyRootRef.current = requestedRootId;
    if (!requestedRootId) {
      return;
    }
    try {
      const operation = await Effect.runPromise(findLatestActionableRenameOperation(requestedRootId));
      if (
        historyGenerationRef.current !== generation ||
        !sameIdentifier(useLibraryStore.getState().rootId ?? '', requestedRootId)
      ) {
        return;
      }
      if (isInvalidatedRenameResume(operation, invalidatedResumeRef.current)) {
        setLatestOperation(null);
      } else {
        invalidatedResumeRef.current = null;
        setLatestOperation(operation);
      }
    } catch {
      if (
        historyGenerationRef.current === generation &&
        sameIdentifier(useLibraryStore.getState().rootId ?? '', requestedRootId)
      ) {
        setLatestOperation(null);
      }
    }
  }, []);

  const open = useCallback(() => {
    const nextSession = createRenameSelectionSession(rootId, selectedAssets);
    if (!nextSession) return;
    invalidateLibraryScan();
    setLibraryStatus('ready');
    restoreHistoryFocusRef.current = false;
    sessionRef.current = nextSession;
    setSession(nextSession);
    if (!inspectorVisible) toggleInspector();
  }, [
    inspectorVisible,
    invalidateLibraryScan,
    rootId,
    selectedAssets,
    sessionRef,
    setLibraryStatus,
    toggleInspector,
  ]);

  const openHistory = useCallback(() => {
    const nextSession = createRenameHistorySession(rootId, latestOperation);
    if (!nextSession) return;
    invalidateLibraryScan();
    setLibraryStatus('ready');
    restoreHistoryFocusRef.current = true;
    sessionRef.current = nextSession;
    setSession(nextSession);
    if (!inspectorVisible) toggleInspector();
  }, [
    inspectorVisible,
    invalidateLibraryScan,
    latestOperation,
    rootId,
    sessionRef,
    setLibraryStatus,
    toggleInspector,
  ]);

  const close = useCallback(() => {
    restoreHistoryFocusRef.current =
      restoreHistoryFocusRef.current && sessionRef.current?.historyOperation !== undefined;
    sessionRef.current = null;
    setSession(null);
  }, [sessionRef]);

  const completed = useCallback(
    async (preview: RenamePreviewResult, result: RenameExecutionResult) => {
      const current = useLibraryStore.getState();
      if (
        !session ||
        !sameIdentifier(result.operationId, preview.previewId) ||
        !sameIdentifier(current.rootId ?? '', session.rootId)
      ) {
        throw new Error('Le contexte de la bibliothèque a changé pendant le renommage.');
      }
      const expectedWindowOffset = current.windowOffset;
      const expectedWindowLimit = current.windowLimit;
      const expectedCatalogRevision = current.catalogRevision;
      const [renamed, page] = await Promise.all([
        Effect.runPromise(
          readBrowseLocations(
            session.rootId,
            preview.entries.map((entry) => entry.locationKey),
          ),
        ),
        readBrowsePage(
          session.rootId,
          expectedWindowOffset,
          Math.max(expectedWindowLimit, BROWSE_WINDOW_PAGE_SIZE),
          browseFilter,
          browseCollectionId,
          browseSort,
          browseFolderPrefix,
        ),
        refreshHistory(session.rootId),
      ]);
      const latest = useLibraryStore.getState();
      if (!sameIdentifier(latest.rootId ?? '', session.rootId)) {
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
    [
      browseCollectionId,
      browseFilter,
      browseFolderPrefix,
      browseSort,
      reconcileRenameRefresh,
      refreshHistory,
      session,
    ],
  );

  const resumeCompleted = useCallback(
    async (result: RenameResumeResult) => {
      const current = useLibraryStore.getState();
      if (
        !session?.historyOperation ||
        session.historyOperation.availableAction !== 'resume' ||
        !sameIdentifier(result.rootId, session.rootId) ||
        !sameIdentifier(result.operationId, session.historyOperation.operationId) ||
        result.entryCount !== session.historyOperation.entryCount ||
        !sameIdentifier(current.rootId ?? '', session.rootId)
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
          browseCollectionId,
          browseSort,
          browseFolderPrefix,
        ),
        refreshHistory(session.rootId),
      ]);
      const latest = useLibraryStore.getState();
      if (!sameIdentifier(latest.rootId ?? '', session.rootId)) {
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
    [
      browseCollectionId,
      browseFilter,
      browseFolderPrefix,
      browseSort,
      reconcileRenameRefresh,
      refreshHistory,
      session,
    ],
  );

  const resumeInvalidated = useCallback(
    async (invalidatedRootId: string, invalidatedOperationId: string) => {
      const currentSession = sessionRef.current;
      if (
        !currentSession?.historyOperation ||
        currentSession.historyOperation.availableAction !== 'resume' ||
        !sameIdentifier(currentSession.rootId, invalidatedRootId) ||
        !sameIdentifier(currentSession.historyOperation.operationId, invalidatedOperationId) ||
        !sameIdentifier(useLibraryStore.getState().rootId ?? '', invalidatedRootId)
      ) {
        return;
      }
      invalidatedResumeRef.current = {
        rootId: invalidatedRootId,
        operationId: invalidatedOperationId,
        revision: currentSession.historyOperation.revision,
      };
      setLatestOperation(null);
      await refreshHistory(invalidatedRootId);
      if (sessionRef.current !== currentSession) return;
      restoreHistoryFocusRef.current = true;
      sessionRef.current = null;
      setSession(null);
    },
    [refreshHistory, sessionRef],
  );

  const activeSession = visibleRenameSession(session, rootId);
  if (session !== null && activeSession === null) {
    setSession(null);
  }
  const activeLatestOperation = visibleRenameOperation(latestOperation, rootId);
  if (latestOperation !== null && activeLatestOperation === null) {
    setLatestOperation(null);
  }

  useEffect(() => {
    if (activeSession !== null || session !== null || !restoreHistoryFocusRef.current) return;
    restoreHistoryFocusRef.current = false;
    const openTrigger = renameOpenTriggerRef.current;
    const trigger =
      renameHistoryTriggerRef.current ??
      (openTrigger && !openTrigger.disabled ? openTrigger : selectionLabelRef.current);
    if (trigger?.isConnected && trigger.getClientRects().length > 0) {
      trigger.focus({ preventScroll: true });
    }
  }, [activeSession, session]);

  useEffect(() => {
    sessionRef.current = null;
    invalidatedResumeRef.current = null;
    restoreHistoryFocusRef.current = false;
    // oxlint-disable-next-line react/set-state-in-effect -- refreshHistory loads the latest rename operation for the active library; state updates only after the native query resolves or is ignored.
    void refreshHistory(rootId);
  }, [refreshHistory, rootId, sessionRef]);

  return {
    session: activeSession,
    latestOperation: activeLatestOperation,
    renameOpenTriggerRef,
    renameHistoryTriggerRef,
    selectionLabelRef,
    open,
    openHistory,
    close,
    completed,
    resumeCompleted,
    resumeInvalidated,
    refreshHistory,
  };
}
