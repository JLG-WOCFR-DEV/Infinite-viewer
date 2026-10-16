import { Effect } from 'effect';
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import {
  createSourceQueryRenameSession,
  type SourceQueryRenameHistory,
  type SourceQueryRenameSession,
} from '../source-query-rename-session';
import type { SourceQueryWorkspace } from '../source-query-workspace';
import { sourceQueryRenameMutator } from '../services/source-query-rename-mutation-service';
import { sourceQueryRenameReader } from '../services/source-query-rename-service';
import { readSourceQuery } from '../services/source-query-service';

interface Options {
  readonly sourceNames: ReadonlyArray<{ readonly rootId: string; readonly name: string }>;
  readonly workspace: SourceQueryWorkspace;
  readonly active: boolean;
  readonly revision: number | null;
  readonly focus: boolean;
  readonly inspectorVisible: boolean;
  readonly toggleInspector: () => void;
  readonly invalidateLibraryScan: () => void;
  readonly sessionRef: RefObject<SourceQueryRenameSession | null>;
}

export function useSourceQueryRenameSession(options: Options) {
  const { workspace, active, revision, sessionRef } = options;
  const [session, setSession] = useState<SourceQueryRenameSession | null>(null);
  const [latestOperation, setLatestOperation] = useState<SourceQueryRenameHistory | null>(null);
  const renameOpenTriggerRef = useRef<HTMLButtonElement>(null);
  const renameHistoryTriggerRef = useRef<HTMLButtonElement>(null);
  const selectionLabelRef = useRef<HTMLParagraphElement>(null);
  const optionsRef = useRef(options);
  useLayoutEffect(() => {
    optionsRef.current = options;
  }, [options]);
  const historyGenerationRef = useRef(0);
  const invalidatedRef = useRef<string | null>(null);
  const restoreHistoryFocusRef = useRef(false);
  const restoreFocusRef = useRef(false);
  const queryId = active ? workspace.getSnapshot().session.queryId : null;

  const refreshHistory = useCallback(async () => {
    const generation = ++historyGenerationRef.current;
    const owner = workspace.getSnapshot().session.queryId;
    const intent = workspace.getRenameIntentKey(false);
    const current = () =>
      optionsRef.current.active &&
      historyGenerationRef.current === generation &&
      workspace.getRenameIntentKey(false) === intent &&
      workspace.getSnapshot().session.queryId === owner;
    if (!owner || !optionsRef.current.active) return;
    try {
      let cursor: string | undefined;
      do {
        // oxlint-disable-next-line eslint/no-await-in-loop -- Follow the native opaque history cursor sequentially under one owner fence.
        const page = await Effect.runPromise(
          sourceQueryRenameReader.listOperations({
            queryId: owner,
            limit: 100,
            ...(cursor ? { cursor } : {}),
          }),
        );
        if (!current()) return;
        const operation = page.operations.find((candidate) => candidate.availableAction !== null);
        if (operation && operation.availableAction !== null) {
          const key = `${operation.queryId}:${operation.operationId}:${operation.revision}`;
          setLatestOperation(
            key === invalidatedRef.current
              ? null
              : { ...operation, availableAction: operation.availableAction },
          );
          return;
        }
        cursor = page.nextCursor ?? undefined;
      } while (cursor);
      if (current()) setLatestOperation(null);
    } catch {
      if (current()) setLatestOperation(null);
    }
  }, [workspace]);

  const close = useCallback(() => {
    sessionRef.current = null;
    setSession(null);
  }, [sessionRef]);

  const openSession = useCallback(
    (history?: SourceQueryRenameHistory) => {
      if (!optionsRef.current.active) return;
      const next = createSourceQueryRenameSession(
        workspace,
        {
          sourceNames: optionsRef.current.sourceNames,
          mutator: sourceQueryRenameMutator,
          reader: sourceQueryRenameReader,
          readQuery: readSourceQuery,
          focus: () => optionsRef.current.focus,
          refreshHistory,
          invalidateResume: async (operationId) => {
            const current = sessionRef.current;
            if (!current?.driver.isCurrent() || current.historyOperation?.operationId !== operationId) return;
            invalidatedRef.current = `${current.queryId}:${operationId}:${current.historyOperation.revision}`;
            close();
            await refreshHistory();
          },
        },
        history,
      );
      if (!next) return;
      optionsRef.current.invalidateLibraryScan();
      restoreHistoryFocusRef.current = history !== undefined;
      restoreFocusRef.current = true;
      sessionRef.current = next;
      setSession(next);
      if (!optionsRef.current.inspectorVisible) optionsRef.current.toggleInspector();
    },
    [workspace, refreshHistory, close, sessionRef],
  );

  useEffect(() => {
    // oxlint-disable-next-line react/set-state-in-effect -- Synchronize with native history; state changes occur only after the owner-fenced I/O response.
    if (queryId && revision !== null) void refreshHistory();
    return () => {
      historyGenerationRef.current += 1;
    };
  }, [queryId, revision, refreshHistory]);

  useEffect(
    () =>
      workspace.subscribe(() => {
        const current = sessionRef.current;
        if (current && !current.driver.isCurrent()) {
          restoreFocusRef.current = false;
          close();
        }
      }),
    [workspace, sessionRef, close],
  );

  if (session && !active) setSession(null);
  useLayoutEffect(() => {
    if (!active) {
      sessionRef.current = null;
      restoreFocusRef.current = false;
    }
  }, [active, sessionRef]);

  useEffect(() => {
    if (session || !active || !restoreFocusRef.current) return;
    const trigger =
      restoreHistoryFocusRef.current && latestOperation
        ? renameHistoryTriggerRef.current
        : renameOpenTriggerRef.current;
    restoreFocusRef.current = false;
    const target = trigger && !trigger.disabled ? trigger : selectionLabelRef.current;
    if (target?.isConnected && target.getClientRects().length > 0) target.focus({ preventScroll: true });
  }, [session, active, latestOperation]);

  return {
    session: session?.driver.isCurrent() && active ? session : null,
    latestOperation: latestOperation?.queryId === queryId ? latestOperation : null,
    renameOpenTriggerRef,
    renameHistoryTriggerRef,
    selectionLabelRef,
    open: () => openSession(),
    openHistory: () => {
      if (latestOperation) openSession(latestOperation);
    },
    close,
    refreshHistory,
  };
}
