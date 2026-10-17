import { useEffect } from 'react';
import { Effect } from 'effect';
import { readSourceQueryResume, writeSourceQueryResume } from '../services/source-query-resume-service';
import { openLastLibrary } from '../services/library-service';
import { readViewerSnapshot } from '../services/viewer-service';
import { restoreSourceQueryWorkspace, SourceQueryResumeWriter } from '../source-query-resume-controller';
import type { SourceQueryWorkspace } from '../source-query-workspace';
import { useUiStore } from '../stores/use-ui-store';

export function useSourceQueryResume(workspace: SourceQueryWorkspace, canRestore: () => boolean): void {
  useEffect(() => {
    if (!window.__TAURI_INTERNALS__) return undefined;
    const storage = Effect.runSync(
      Effect.try(() => window.localStorage).pipe(Effect.orElseSucceed(() => null)),
    );
    if (!storage) return undefined;
    let disposed = false;
    let restoring = true;
    let layout = useUiStore.getState().layoutMode;
    const writer = new SourceQueryResumeWriter((bookmark) => {
      Effect.runSync(
        writeSourceQueryResume(storage, bookmark).pipe(
          Effect.catchAll((cause) =>
            Effect.sync(() => console.debug('Source query bookmark unavailable', cause)),
          ),
        ),
      );
    });
    const save = () => writer.save(workspace, layout, restoring);
    const stopWorkspace = workspace.subscribe(save);
    const stopChrome = useUiStore.subscribe((state) => {
      if (state.layoutMode === layout) return;
      layout = state.layoutMode;
      save();
    });
    void restoreSourceQueryWorkspace({
      workspace,
      isCurrent: () => !disposed && canRestore(),
      read: () => Effect.runSync(readSourceQueryResume(storage)),
      prepare: async () => {
        if ((await readViewerSnapshot()) !== null) return false;
        if (disposed || !canRestore()) return false;
        // Restores chosen-source watches without applying the returned legacy root to the chrome.
        await Effect.runPromise(Effect.tryPromise(() => openLastLibrary(1)));
        return true;
      },
      complete: (mode) => {
        useUiStore.getState().setLayoutMode('grid');
        if (mode === 'focus') useUiStore.getState().enterFocus();
      },
    })
      .then((restored) => {
        restoring = !restored;
      })
      .catch((cause: unknown) => console.debug('Source query restoration unavailable', cause))
      .finally(() => {
        if (!disposed) save();
      });
    return () => {
      disposed = true;
      stopWorkspace();
      stopChrome();
    };
  }, [canRestore, workspace]);
}
