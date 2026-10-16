export function boardShortcut(event: {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}):
  | 'close'
  | 'fit'
  | 'fitSelected'
  | 'selectAll'
  | 'clearSelection'
  | 'undo'
  | 'redo'
  | 'growSelection'
  | 'shrinkSelection'
  | null {
  if (event.altKey && event.shiftKey && !event.metaKey && !event.ctrlKey) {
    if (event.key === 'ArrowUp') return 'growSelection';
    if (event.key === 'ArrowDown') return 'shrinkSelection';
  }
  if (event.altKey) return null;
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'a')
    return event.shiftKey ? 'clearSelection' : 'selectAll';
  if (!event.metaKey && !event.ctrlKey && event.key === 'Home' && event.shiftKey) return 'fitSelected';
  if (event.metaKey || event.ctrlKey)
    return event.key.toLowerCase() === 'z' ? (event.shiftKey ? 'redo' : 'undo') : null;
  if (event.shiftKey) return null;
  return event.key === 'Escape' ? 'close' : event.key === 'Home' ? 'fit' : null;
}
