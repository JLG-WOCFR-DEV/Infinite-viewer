import type { TrashHistoryAction, TrashHistoryPage } from '@infinite-viewer/contracts';
import { useCallback, useEffect, useRef, useState } from 'react';
import { applyTrashHistoryAction, readTrashHistory } from '../services/trash-history-service';
import type { SourceQueryWorkspace } from '../source-query-workspace';
import { useLibraryStore } from '../stores/use-library-store';
import { useUiStore } from '../stores/use-ui-store';

export function useTrashHistory(photoPending: boolean, sourceQuery?: SourceQueryWorkspace | null) {
  const [open, setOpen] = useState(false);
  const [page, setPage] = useState<TrashHistoryPage | null>(null);
  const [loading, setLoading] = useState(true);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [cursors, setCursors] = useState<ReadonlyArray<string | null>>([null]);
  const owner = useRef(0);
  const mounted = useRef(false);
  const busy = useRef(false);
  const load = useCallback(async (cursor: string | null = null, clearError = true) => {
    const generation = ++owner.current;
    setLoading(true);
    try {
      const next = await readTrashHistory(cursor);
      if (mounted.current && owner.current === generation) {
        setPage(next);
        if (clearError) setError(null);
        return true;
      }
      return false;
    } catch {
      if (mounted.current && owner.current === generation)
        setError('L’historique n’a pas pu être chargé. Actualisez pour réessayer.');
      return false;
    } finally {
      if (mounted.current && owner.current === generation) setLoading(false);
    }
  }, []);
  const refresh = useCallback(() => {
    void load().then((loaded) => {
      if (loaded) setCursors([null]);
    });
  }, [load]);
  useEffect(() => {
    mounted.current = true;
    if (!photoPending) {
      const generation = ++owner.current;
      void readTrashHistory().then(
        (next) => {
          if (mounted.current && owner.current === generation) {
            setPage(next);
            setCursors([null]);
            setError(null);
            setLoading(false);
          }
        },
        () => {
          if (mounted.current && owner.current === generation) {
            setError('L’historique n’a pas pu être chargé. Actualisez pour réessayer.');
            setLoading(false);
          }
        },
      );
    }
    const focus = () => {
      if (!busy.current && !photoPending) refresh();
    };
    window.addEventListener('focus', focus);
    return () => {
      mounted.current = false;
      owner.current += 1;
      window.removeEventListener('focus', focus);
    };
  }, [refresh, photoPending]);
  const changeOpen = useCallback(
    (next: boolean) => {
      setOpen(next);
      if (next) {
        setMessage(null);
        refresh();
      }
    },
    [refresh],
  );
  const navigate = useCallback(
    (direction: -1 | 1) => {
      if (loading || pending) return;
      const next =
        direction === -1 ? cursors.slice(0, -1) : page?.nextCursor ? [...cursors, page.nextCursor] : cursors;
      if (next.length === 0 || next === cursors) return;
      void load(next.at(-1)).then((loaded) => {
        if (loaded) setCursors(next);
      });
    },
    [cursors, load, loading, page, pending],
  );
  const act = async (operationId: string, action: TrashHistoryAction) => {
    if (busy.current || photoPending) return;
    busy.current = true;
    setPending(true);
    setError(null);
    setMessage(null);
    let complete: ReturnType<SourceQueryWorkspace['beginFileAction']> | undefined;
    try {
      if (action !== 'forget') complete = sourceQuery?.beginFileAction();
      const result = await applyTrashHistoryAction(operationId, action);
      if (mounted.current) {
        if (!result.applied)
          setError(
            'L’action reste à vérifier. Consultez l’indication sous le fichier, corrigez le problème puis réessayez.',
          );
        else
          setMessage(
            action === 'forget'
              ? 'Entrée retirée de l’historique. Le fichier n’a pas été supprimé.'
              : result.restored
                ? 'Fichier restauré.'
                : 'Action réexaminée.',
          );
      }
    } catch {
      if (mounted.current)
        setError('L’action n’a pas pu être terminée. Vérifiez le fichier et son dossier, puis réessayez.');
    } finally {
      if (complete) {
        try {
          await complete(useUiStore.getState().layoutMode === 'focus');
        } catch {
          if (mounted.current)
            setError('La vue n’a pas pu être actualisée. Réouvrez la source pour vérifier le résultat.');
        }
      } else if (action !== 'forget') useLibraryStore.getState().invalidateBrowse();
      if (mounted.current) {
        if (await load(null, false)) setCursors([null]);
        setPending(false);
      }
      busy.current = false;
    }
  };
  const openPanel = useCallback(() => changeOpen(true), [changeOpen]);
  return {
    open,
    page,
    loading,
    pending,
    error,
    message,
    changeOpen,
    openPanel,
    refresh,
    navigate,
    pageNumber: cursors.length,
    act,
  };
}
