import type { SourceQueryWorkspace } from './source-query-workspace';
import { sourceQueryResume, type SourceQueryResume } from './source-query-resume';

export interface SourceQueryRestoreAttempt {
  readonly workspace: SourceQueryWorkspace;
  readonly isCurrent: () => boolean;
  readonly read: () => SourceQueryResume | null;
  readonly prepare: () => Promise<boolean>;
  readonly complete: (layout: 'grid' | 'focus') => void;
}

export async function restoreSourceQueryWorkspace(attempt: SourceQueryRestoreAttempt): Promise<boolean> {
  if (!attempt.isCurrent() || attempt.workspace.getSnapshot().requested) return false;
  const bookmark = attempt.read();
  if (!bookmark || !(await attempt.prepare()) || !attempt.isCurrent()) return false;
  if (!(await attempt.workspace.resume(bookmark)) || !attempt.isCurrent()) return false;
  const returnToGrid = Boolean(
    bookmark.returnView && !attempt.workspace.getSnapshot().selection.selectedLocationKey,
  );
  if (returnToGrid && !(await attempt.workspace.restoreSearchView(attempt.isCurrent))) return false;
  if (!attempt.isCurrent()) return false;
  attempt.complete(
    !returnToGrid &&
      bookmark.layout === 'focus' &&
      attempt.workspace.getSnapshot().selection.selectedLocationKey
      ? 'focus'
      : 'grid',
  );
  return true;
}

export class SourceQueryResumeWriter {
  private lastAttempt: string | undefined;
  constructor(private readonly write: (bookmark: SourceQueryResume | null) => void) {}
  save(workspace: SourceQueryWorkspace, layout: string, restoring = false): void {
    const snapshot = workspace.getSnapshot();
    if (snapshot.requested && restoring) return;
    const bookmark = snapshot.requested ? sourceQueryResume(snapshot, layout) : null;
    if (bookmark === undefined) return;
    const serialized = JSON.stringify(bookmark);
    if (serialized === this.lastAttempt) return;
    this.lastAttempt = serialized;
    this.write(bookmark);
  }
}
