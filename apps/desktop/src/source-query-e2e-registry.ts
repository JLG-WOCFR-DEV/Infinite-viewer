import type { SourceQueryWorkspace } from './source-query-workspace';
import { isE2EMode } from './e2e-mode';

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
  return () => {
    if (current === workspace) current = null;
  };
}
export function sourceQueryForE2E(): SourceQueryWorkspace | null {
  return current?.getSnapshot().requested ? current : null;
}
