import type { RenameSession } from '../hooks/use-rename-session';

export function renameSessionKey(session: RenameSession): string {
  return `${session.rootId}:${
    session.historyOperation?.operationId ??
    session.selections.map((selection) => selection.locationKey).join('|')
  }`;
}
