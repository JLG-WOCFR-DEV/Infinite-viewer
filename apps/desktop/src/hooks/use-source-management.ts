import { useCallback, useEffect, useState, useRef, useSyncExternalStore } from 'react';
import { createNativeSourceManagement } from '../services/source-management-service';
import { openLibrary, readBrowsePage } from '../services/library-service';
import { setViewportScene } from '../services/viewport-service';
import { useLibraryStore, type LibraryStatus } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';
import { RECENT_LIBRARIES_REFRESH_EVENT, shouldListRecentLibraries } from './use-library-switcher';
import { subscribeSourceAvailabilityRefresh } from '../source-availability-events';
import { isE2EMode } from '../e2e-mode';
import {
  LIBRARY_EVENTS,
  type SourceFolderIntake,
  type ScanFolderResult,
  type SourceFolderBatch,
} from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { consumeSourceIntake, discardFolderGrant } from '../services/source-query-service';
import { folderDropRejectionMessage } from './use-library-folder-intake';
import { recordDiagnostic } from '../stores/use-diagnostic-log-store';

export interface SourceBatchOpening {
  readonly intake: SourceFolderIntake;
  readonly sourceIds: ReadonlyArray<string>;
  readonly chosenSourceIds: ReadonlyArray<string>;
  readonly completedIds: ReadonlyArray<string>;
}

interface SourceManagementOptions {
  readonly preserveContext?: boolean;
  readonly rootId: string | null;
  readonly libraryStatus: LibraryStatus;
  readonly isBlocked: () => boolean;
  readonly beforeOpen: () => void;
  readonly isRemovalBlocked: () => boolean;
  readonly beforeRemove: (rootId: string) => void;
  readonly rendererReady: boolean;
  readonly beginOpenSources?: () => (batch: SourceBatchOpening) => Promise<void>;
  readonly onSourceScanned?: () => Promise<void>;
}

export function useSourceManagement({
  preserveContext = false,
  rootId,
  libraryStatus,
  isBlocked,
  beforeOpen,
  isRemovalBlocked,
  beforeRemove,
  rendererReady,
  beginOpenSources,
  onSourceScanned,
}: SourceManagementOptions) {
  const [controller] = useState(createNativeSourceManagement);
  const intent = useRef(0);
  const snapshot = useSyncExternalStore(controller.subscribe, controller.getSnapshot);
  const available =
    window.__TAURI_INTERNALS__ !== undefined ||
    isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    );
  useEffect(() => {
    if (!available || !shouldListRecentLibraries(libraryStatus)) return undefined;
    const refresh = () => void controller.refresh();
    refresh();
    return subscribeSourceAvailabilityRefresh(window, refresh);
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- The active root transition also refreshes native chosen-source metadata.
  }, [available, controller, libraryStatus, rootId]);
  useEffect(
    () => () => {
      intent.current += 1;
      controller.stop();
    },
    [controller],
  );

  const runBatch = useCallback(
    async (incoming?: SourceFolderIntake) => {
      if (isBlocked() || controller.getSnapshot().stage !== 'idle') return;
      const request = ++intent.current;
      const activate =
        incoming || (!preserveContext && useLibraryStore.getState().rootId === null)
          ? beginOpenSources?.()
          : undefined;
      const prepared: { value: Omit<SourceBatchOpening, 'chosenSourceIds' | 'completedIds'> | null } = {
        value: null,
      };
      const onPrepared = (batch: SourceFolderBatch, intake: SourceFolderIntake) => {
        prepared.value = { intake, sourceIds: batch.sourceIds };
      };
      const complete = async (result: ScanFolderResult) => {
        if (useLibraryStore.getState().rootId === result.rootId) {
          const page = await readBrowsePage(result.rootId, 0, 1);
          if (request === intent.current) useLibraryStore.getState().completeSourceScan(result, page.total);
        }
        if (request === intent.current) await onSourceScanned?.();
      };
      const completed = incoming
        ? await controller.ingest(incoming, complete, onPrepared)
        : await controller.add(complete, onPrepared);
      window.dispatchEvent(new Event(RECENT_LIBRARIES_REFRESH_EVENT));
      if (request !== intent.current) return;
      if (activate && prepared.value) {
        try {
          await activate({
            ...prepared.value,
            completedIds: completed,
            chosenSourceIds: controller.getSnapshot().sources.map((source) => source.rootId),
          });
        } catch (cause: unknown) {
          controller.reportError(cause);
        }
        return;
      }
      // Background completions never replace an existing browse context.
      if (
        request !== intent.current ||
        preserveContext ||
        useLibraryStore.getState().rootId !== null ||
        isBlocked()
      )
        return;
      const first = completed[0];
      if (!first) return;
      beforeOpen();
      const expectedStatus = useLibraryStore.getState().status;
      try {
        const reopened = await openLibrary(first);
        const current = useLibraryStore.getState();
        if (
          !reopened ||
          request !== intent.current ||
          current.rootId !== null ||
          current.status !== expectedStatus ||
          isBlocked()
        )
          return;
        current.setLibrary({ ...reopened, issues: [] });
      } catch (cause: unknown) {
        controller.reportError(cause);
      }
      window.dispatchEvent(new Event(RECENT_LIBRARIES_REFRESH_EVENT));
    },
    [beforeOpen, controller, isBlocked, preserveContext, beginOpenSources, onSourceScanned],
  );
  const add = useCallback(() => runBatch(), [runBatch]);
  const handlers = useRef({ isBlocked, runBatch });
  useEffect(() => {
    handlers.current = { isBlocked, runBatch };
  }, [handlers, isBlocked, runBatch]);

  useEffect(() => {
    if (!window.__TAURI_INTERNALS__) return undefined;
    let disposed = false;
    let stop: (() => void) | undefined;
    const consume = async () => {
      const notice = await Effect.runPromise(consumeSourceIntake());
      if (!notice) return;
      if (notice.kind === 'rejected') {
        if (!disposed) {
          const text = folderDropRejectionMessage(notice.code);
          controller.reportError(new Error(text));
          recordDiagnostic('warn', 'library', text);
        }
        return;
      }
      if (disposed || handlers.current.isBlocked() || controller.getSnapshot().stage !== 'idle') {
        await Effect.runPromise(discardFolderGrant(notice.intake.batchGrantId));
        if (!disposed) controller.reportError(new Error('Un ajout ou une modification est déjà en cours.'));
        return;
      }
      await handlers.current.runBatch(notice.intake);
    };
    void import('@tauri-apps/api/event')
      .then(async ({ listen }) => {
        const unlisten = await listen(LIBRARY_EVENTS.sourceIntakeAvailable, () => {
          void consume().catch((cause: unknown) => {
            if (!disposed) controller.reportError(cause);
          });
        });
        if (disposed) unlisten();
        else {
          stop = unlisten;
          await consume();
        }
      })
      .catch((cause: unknown) => {
        if (!disposed) controller.reportError(cause);
      });
    return () => {
      disposed = true;
      stop?.();
    };
  }, [controller, handlers]);

  const remove = useCallback(
    async (id: string) => {
      if (isRemovalBlocked()) return;
      intent.current += 1;
      beforeRemove(id);
      await controller.remove(id, async (removedRootId) => {
        if (useLibraryStore.getState().rootId !== removedRootId) return;
        useLibraryStore.getState().clearLibrary(removedRootId);
        if (!preserveContext) useUiStore.getState().setLayoutMode('grid');
        if (rendererReady)
          await setViewportScene({
            catalogContext: null,
            sourceQueryContext: null,
            totalAssets: 0,
            windowOffset: 0,
            windowLimit: 0,
            assets: [],
          });
      });
    },
    [beforeRemove, controller, isRemovalBlocked, preserveContext, rendererReady],
  );

  const refresh = useCallback(() => controller.refresh(), [controller]);
  return {
    ...snapshot,
    available,
    removalBlocked: isRemovalBlocked(),
    add,
    remove,
    refresh,
  };
}
