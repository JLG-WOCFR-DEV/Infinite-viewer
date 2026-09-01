export type EditableShortcutAction =
  | 'enterFocus'
  | 'nextImage'
  | 'previousImage'
  | 'rotateClockwise'
  | 'rotateCounterclockwise'
  | 'toggleFavorite'
  | 'zoomIn'
  | 'zoomOut';

export type ShortcutBindings = Readonly<Record<EditableShortcutAction, string>>;

export const EDITABLE_SHORTCUT_ACTIONS = [
  'enterFocus',
  'nextImage',
  'previousImage',
  'rotateClockwise',
  'rotateCounterclockwise',
  'toggleFavorite',
  'zoomIn',
  'zoomOut',
] as const satisfies ReadonlyArray<EditableShortcutAction>;

export const DEFAULT_SHORTCUT_BINDINGS: ShortcutBindings = {
  enterFocus: 'enter',
  nextImage: 'arrowright',
  previousImage: 'arrowleft',
  rotateClockwise: 'r',
  rotateCounterclockwise: 'shift+r',
  toggleFavorite: 'f',
  zoomIn: '+',
  zoomOut: '-',
};

const MODIFIER_KEYS = new Set(['Alt', 'Control', 'Meta', 'Shift']);

function eventKeyToken(event: Pick<KeyboardEvent, 'code' | 'key' | 'shiftKey'>): string | null {
  if (MODIFIER_KEYS.has(event.key)) return null;
  if (event.code === 'Equal') return event.shiftKey ? '+' : '=';
  if (event.code === 'Minus') return '-';
  if (event.code === 'Comma') return ',';
  if (/^Key[A-Z]$/.test(event.code)) return event.code.slice(3).toLowerCase();
  if (/^Digit[0-9]$/.test(event.code)) return event.code.slice(5);
  return event.key.toLowerCase();
}

export function shortcutFromKeyboardEvent(
  event: Pick<KeyboardEvent, 'altKey' | 'code' | 'ctrlKey' | 'key' | 'metaKey' | 'shiftKey'>,
): string | null {
  const key = eventKeyToken(event);
  if (!key) return null;
  const modifiers: Array<string> = [];
  if (event.metaKey || event.ctrlKey) modifiers.push('primary');
  if (event.altKey) modifiers.push('alt');
  if (event.shiftKey && key !== '+') modifiers.push('shift');
  return [...modifiers, key].join('+');
}

export function shortcutMatches(
  event: Pick<KeyboardEvent, 'altKey' | 'code' | 'ctrlKey' | 'key' | 'metaKey' | 'shiftKey'>,
  shortcut: string,
): boolean {
  return shortcutFromKeyboardEvent(event) === shortcut;
}

function shortcutDisplayParts(shortcut: string): ReadonlyArray<string> {
  if (shortcut === '+') return ['+'];
  if (shortcut.endsWith('++')) {
    return [...shortcut.slice(0, -2).split('+'), '+'];
  }
  return shortcut.split('+');
}

export function shortcutDisplayLabel(shortcut: string, macPlatform = false): string {
  const parts = shortcutDisplayParts(shortcut);
  return parts
    .map((part) => {
      if (part === 'primary') return macPlatform ? '⌘' : 'Ctrl';
      if (part === 'alt') return macPlatform ? '⌥' : 'Alt';
      if (part === 'shift') return macPlatform ? '⇧' : 'Maj';
      if (part === 'arrowleft') return '←';
      if (part === 'arrowright') return '→';
      if (part === 'arrowup') return '↑';
      if (part === 'arrowdown') return '↓';
      if (part === 'enter') return '↵';
      if (part === 'escape') return '⎋';
      return part.length === 1 ? part.toUpperCase() : part;
    })
    .join(macPlatform ? '' : '+');
}

export function shortcutConflict(
  bindings: ShortcutBindings,
  action: EditableShortcutAction,
  shortcut: string,
): EditableShortcutAction | null {
  for (const candidate of EDITABLE_SHORTCUT_ACTIONS) {
    if (candidate !== action && bindings[candidate] === shortcut) return candidate;
  }
  return null;
}
