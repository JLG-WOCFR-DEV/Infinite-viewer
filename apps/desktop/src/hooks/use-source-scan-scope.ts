import type { SourceScanDepth, SourceScanGrant, SourceScanSettings } from '@infinite-viewer/contracts';
import { Effect } from 'effect';
import { useCallback, useEffect, useRef, useState } from 'react';

import { readSourceScanSettings, setSourceScanDepth } from '../services/source-scan-service';
import { useLibraryStore } from '../stores/use-library-store';

export interface ChangeSourceScanAttempt {
  readonly rootId: string;
  readonly depth: SourceScanDepth;
  readonly isBlocked: () => boolean;
  readonly isCurrent: () => boolean;
  readonly canRescan: () => boolean;
  readonly save: (rootId: string, depth: SourceScanDepth) => Promise<SourceScanGrant>;
  readonly rescan: (folderGrantId: string) => Promise<void>;
  readonly onStart: () => void;
  readonly onSaved: (settings: SourceScanSettings) => void;
  readonly onError: (message: string) => void;
  readonly onFinish: () => void;
}

export async function changeSourceScanScope(attempt: ChangeSourceScanAttempt): Promise<void> {
  if (attempt.isBlocked()) return;
  attempt.onStart();
  try {
    const grant = await attempt.save(attempt.rootId, attempt.depth);
    if (!attempt.isCurrent()) return;
    if (grant.rootId.toLowerCase() !== attempt.rootId.toLowerCase() || grant.depth !== attempt.depth) {
      throw new Error('La nouvelle analyse ne correspond pas au dossier demandé.');
    }
    attempt.onSaved({ rootId: grant.rootId, depth: grant.depth });
    if (attempt.canRescan()) await attempt.rescan(grant.folderGrantId);
  } catch (cause: unknown) {
    if (attempt.isCurrent()) attempt.onError(cause instanceof Error ? cause.message : String(cause));
  } finally {
    if (attempt.isCurrent()) attempt.onFinish();
  }
}

interface SourceScopeSnapshot {
  readonly identity: string;
  readonly settings: SourceScanSettings | null;
  readonly loading: boolean;
  readonly busy: boolean;
  readonly error: string | null;
}

const EMPTY_SCOPE: SourceScopeSnapshot = {
  identity: '',
  settings: null,
  loading: true,
  busy: false,
  error: null,
};

export function useSourceScanScope(
  rootId: string | null,
  rescan: ChangeSourceScanAttempt['rescan'],
  isBlocked: () => boolean,
) {
  const [snapshot, setSnapshot] = useState<SourceScopeSnapshot>(EMPTY_SCOPE);
  const [refreshRevision, refresh] = useState(0);
  const generation = useRef(0);
  const actionActive = useRef(false);
  const requestIdentity = `${rootId ?? ''}/${refreshRevision}`;
  const current = snapshot.identity === requestIdentity ? snapshot : EMPTY_SCOPE;
  const { settings, loading, busy, error } = current;

  useEffect(() => {
    const revision = ++generation.current;
    actionActive.current = false;
    if (!rootId) return undefined;
    void Effect.runPromise(readSourceScanSettings(rootId)).then(
      (value) => {
        if (generation.current !== revision) return;
        setSnapshot({ identity: requestIdentity, settings: value, loading: false, busy: false, error: null });
      },
      (cause: unknown) => {
        if (generation.current !== revision) return;
        setSnapshot({
          identity: requestIdentity,
          settings: null,
          loading: false,
          busy: false,
          error: cause instanceof Error ? cause.message : String(cause),
        });
      },
    );
    return () => {
      generation.current += 1;
    };
  }, [rootId, requestIdentity]);

  const change = useCallback(
    async (depth: SourceScanDepth) => {
      if (!rootId || !settings || loading || busy || actionActive.current || isBlocked()) return;
      const revision = ++generation.current;
      await changeSourceScanScope({
        rootId,
        depth,
        isBlocked,
        isCurrent: () => generation.current === revision && useLibraryStore.getState().rootId === rootId,
        canRescan: () => useLibraryStore.getState().status === 'selecting',
        save: (id, requested) => Effect.runPromise(setSourceScanDepth(id, requested)),
        rescan,
        onStart: () => {
          actionActive.current = true;
          setSnapshot((value) => ({ ...value, busy: true, error: null }));
          useLibraryStore.getState().setStatus('selecting');
        },
        onSaved: (value) => setSnapshot((previous) => ({ ...previous, settings: value })),
        onError: (message) => {
          setSnapshot((value) => ({ ...value, error: message }));
          if (useLibraryStore.getState().status === 'selecting')
            useLibraryStore.getState().setStatus('ready');
        },
        onFinish: () => {
          actionActive.current = false;
          setSnapshot((value) => ({ ...value, busy: false }));
        },
      });
    },
    [busy, isBlocked, loading, rescan, rootId, settings],
  );
  const retry = useCallback(() => refresh((value) => value + 1), []);
  return {
    settings: settings?.rootId === rootId ? settings : null,
    loading: rootId !== null && loading,
    busy,
    error,
    change,
    retry,
  };
}
