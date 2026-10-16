import type { SourceQueryWorkspace } from './source-query-workspace';
import { isE2EMode } from './e2e-mode';
import {
  disposeSourceQueryResumeBarrier,
  withSourceQueryResumeBarrier,
} from './source-query-resume-e2e-barrier';

let current: SourceQueryWorkspace | null = null;
export function registerSourceQueryForE2E(workspace: SourceQueryWorkspace): (() => void) | undefined {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    return undefined;
  current = workspace;
  // oxlint-disable-next-line typescript/unbound-method -- Preserve method identity for cleanup; the wrapper supplies its receiver explicitly with call.
  const resume = workspace.resume;
  workspace.resume = (bookmark) => withSourceQueryResumeBarrier(() => resume.call(workspace, bookmark));
  return () => {
    workspace.resume = resume;
    if (current === workspace) {
      disposeSourceQueryResumeBarrier();
      current = null;
    }
  };
}
export function sourceQueryForE2E(): SourceQueryWorkspace | null {
  return current?.getSnapshot().requested ? current : null;
}

/** Observe the accepted page, not the query revision read before that page is loaded. */
export function sourceQueryReadStateForE2E(): {
  readonly revision: number | null;
  readonly loading: boolean;
  readonly failed: boolean;
} {
  const snapshot = sourceQueryForE2E()?.getSnapshot();
  return {
    revision: snapshot?.page?.revision ?? null,
    loading: snapshot?.session.loading ?? false,
    failed: Boolean(snapshot?.error || snapshot?.session.error),
  };
}
