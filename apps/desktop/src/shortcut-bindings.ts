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
      if (part === 'backspace') return '⌫';
      return part.length === 1 ? part.toUpperCase() : part;
    })
    .join(macPlatform ? '' : '+');
}

export type ShortcutScope = 'global' | 'viewport' | 'photo-compare' | 'canvas';

export type ShortcutConflict =
  | { readonly kind: 'binding'; readonly action: EditableShortcutAction }
  | { readonly kind: 'reserved'; readonly label: string };

export const EDITABLE_SHORTCUT_SCOPES: Readonly<Record<EditableShortcutAction, ShortcutScope>> = {
  enterFocus: 'photo-compare',
  nextImage: 'photo-compare',
  previousImage: 'photo-compare',
  rotateClockwise: 'photo-compare',
  rotateCounterclockwise: 'photo-compare',
  toggleFavorite: 'viewport',
  zoomIn: 'viewport',
  zoomOut: 'viewport',
};

export const RESERVED_SHORTCUTS: ReadonlyArray<{
  readonly shortcut: string;
  readonly scope: ShortcutScope;
  readonly label: string;
}> = [
  { shortcut: '?', scope: 'global', label: 'Aide des raccourcis' },
  { shortcut: 'primary+,', scope: 'global', label: 'Préférences' },
  { shortcut: 'primary+k', scope: 'global', label: 'Palette de commandes' },
  { shortcut: 'primary+alt+j', scope: 'global', label: 'Journal de diagnostic' },
  { shortcut: 'F11', scope: 'global', label: 'Plein écran' },
  { shortcut: 'primary+alt+r', scope: 'global', label: 'Révéler dans le dossier' },
  { shortcut: 'primary+alt+c', scope: 'global', label: 'Copier le chemin' },
  { shortcut: 'primary+backspace', scope: 'global', label: 'Mettre à la corbeille' },
  { shortcut: 'primary+z', scope: 'photo-compare', label: 'Annuler la corbeille' },
  { shortcut: 'i', scope: 'viewport', label: 'Informations' },
  { shortcut: 's', scope: 'photo-compare', label: 'Diaporama' },
  { shortcut: 'escape', scope: 'global', label: 'Fermer' },
  { shortcut: ' ', scope: 'photo-compare', label: 'Aperçu Photo' },
  { shortcut: 'c', scope: 'photo-compare', label: 'Comparer' },
  { shortcut: 'z', scope: 'photo-compare', label: 'Ajuster / 100 %' },
  { shortcut: 'primary+0', scope: 'viewport', label: 'Ajuster' },
  { shortcut: 'primary+1', scope: 'photo-compare', label: '100 %' },
  { shortcut: 'primary+a', scope: 'viewport', label: 'Sélectionner tout' },
  { shortcut: 'primary+z', scope: 'canvas', label: 'Annuler le canvas' },
  { shortcut: 'primary+shift+z', scope: 'canvas', label: 'Rétablir le canvas' },
  ...['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'].map((shortcut) => ({
    shortcut,
    scope: 'viewport' as const,
    label: 'Classement',
  })),
];

function scopesOverlap(left: ShortcutScope, right: ShortcutScope): boolean {
  if (left === 'global' || right === 'global' || left === right) return true;
  return (
    (left === 'viewport' && right === 'photo-compare') || (left === 'photo-compare' && right === 'viewport')
  );
}

export function shortcutConflict(
  bindings: ShortcutBindings,
  action: EditableShortcutAction,
  shortcut: string,
): ShortcutConflict | null {
  for (const candidate of EDITABLE_SHORTCUT_ACTIONS) {
    if (candidate !== action && bindings[candidate] === shortcut) {
      return { kind: 'binding', action: candidate };
    }
  }
  const actionScope = EDITABLE_SHORTCUT_SCOPES[action];
  for (const reserved of RESERVED_SHORTCUTS) {
    if (reserved.shortcut === shortcut && scopesOverlap(actionScope, reserved.scope)) {
      return { kind: 'reserved', label: reserved.label };
    }
  }
  return null;
}
