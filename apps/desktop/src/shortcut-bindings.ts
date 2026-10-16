import {
  EDITABLE_SHORTCUT_ACTIONS,
  EDITABLE_SHORTCUT_REGISTRY,
  FIXED_SHORTCUT_REGISTRY,
  fixedShortcutKeys,
  reservedShortcutDefinitions,
  type EditableShortcutAction,
  type FixedShortcutAction,
  type ShortcutBindings,
  type ShortcutScope,
} from './shortcut-registry';

export { DEFAULT_SHORTCUT_BINDINGS, EDITABLE_SHORTCUT_ACTIONS } from './shortcut-registry';
export type { EditableShortcutAction, ShortcutBindings, ShortcutScope } from './shortcut-registry';

const MODIFIER_KEYS = new Set(['Alt', 'Control', 'Meta', 'Shift']);

export function isMacShortcutPlatform(): boolean {
  return typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
}

type ShortcutKeyboardEvent = Pick<
  KeyboardEvent,
  'altKey' | 'code' | 'ctrlKey' | 'key' | 'metaKey' | 'shiftKey'
> &
  Partial<Pick<KeyboardEvent, 'isComposing' | 'getModifierState'>>;

export function isComposingShortcut(event: ShortcutKeyboardEvent): boolean {
  return (
    event.isComposing ||
    event.getModifierState?.('AltGraph') ||
    ['Dead', 'Process', 'Unidentified', 'AltGraph'].includes(event.key)
  );
}

function eventKeyToken(event: Pick<KeyboardEvent, 'code' | 'key' | 'shiftKey'>): string | null {
  if (MODIFIER_KEYS.has(event.key)) return null;
  // Classification deliberately uses the physical number row on layouts such as French AZERTY.
  // Letters and punctuation instead follow the character printed/produced by the user's layout.
  if (/^Digit[0-9]$/.test(event.code)) return event.code.slice(5);
  return event.key.toLowerCase();
}

export function shortcutFromKeyboardEvent(
  event: ShortcutKeyboardEvent,
  macPlatform = isMacShortcutPlatform(),
): string | null {
  if (isComposingShortcut(event)) return null;
  const key = eventKeyToken(event);
  if (!key) return null;
  const modifiers: Array<string> = [];
  if (macPlatform ? event.metaKey : event.ctrlKey) modifiers.push('primary');
  if (macPlatform && event.ctrlKey) modifiers.push('control');
  if (!macPlatform && event.metaKey) modifiers.push('meta');
  if (event.altKey) modifiers.push('alt');
  const shiftedSymbol = key.length === 1 && key !== ' ' && !/[\p{L}\p{N}]/u.test(key);
  if (event.shiftKey && !shiftedSymbol) modifiers.push('shift');
  return [...modifiers, key].join('+');
}

export function shortcutMatches(event: ShortcutKeyboardEvent, shortcut: string): boolean {
  return shortcutFromKeyboardEvent(event) === shortcut.toLowerCase();
}

function shortcutDisplayParts(shortcut: string): ReadonlyArray<string> {
  if (shortcut === '+') return ['+'];
  if (shortcut.endsWith('++')) {
    return [...shortcut.slice(0, -2).split('+'), '+'];
  }
  return shortcut.split('+');
}

export function shortcutToMenuAccelerator(shortcut: string): string | null {
  const parts = shortcutDisplayParts(shortcut.toLowerCase());
  if (parts.length === 0) return null;
  const mapped = parts.map((part) => {
    if (part === 'primary') return 'CmdOrCtrl';
    if (part === 'control') return 'Ctrl';
    if (part === 'meta') return 'Super';
    if (part === 'alt') return 'Alt';
    if (part === 'shift') return 'Shift';
    if (part === 'arrowleft') return 'Left';
    if (part === 'arrowright') return 'Right';
    if (part === 'arrowup') return 'Up';
    if (part === 'arrowdown') return 'Down';
    if (part === 'enter') return 'Enter';
    if (part === 'escape') return 'Escape';
    if (part === 'backspace') return 'Backspace';
    if (part === 'delete') return 'Delete';
    if (part === ' ') return 'Space';
    if (part === '+') return 'Plus';
    if (part === '-') return 'Minus';
    if (part === ',') return ',';
    if (part === '?') return '?';
    if (/^f\d{1,2}$/u.test(part)) return part.toUpperCase();
    return part.length === 1 ? part.toUpperCase() : part;
  });
  return mapped.join('+');
}

export function shortcutDisplayLabel(shortcut: string, macPlatform = false): string {
  const parts = shortcutDisplayParts(shortcut);
  const modifierOrder = macPlatform
    ? ['control', 'alt', 'shift', 'primary', 'meta']
    : ['primary', 'control', 'alt', 'shift', 'meta'];
  const displayParts = [
    ...modifierOrder.filter((modifier) => parts.includes(modifier)),
    ...parts.filter((part) => !modifierOrder.includes(part)),
  ];
  return displayParts
    .map((part) => {
      if (part === 'primary') return macPlatform ? '⌘' : 'Ctrl';
      if (part === 'control') return macPlatform ? '⌃' : 'Ctrl';
      if (part === 'meta') return macPlatform ? '⌘' : 'Win';
      if (part === 'alt') return macPlatform ? '⌥' : 'Alt';
      if (part === 'shift') return macPlatform ? '⇧' : 'Maj';
      if (part === 'arrowleft') return '←';
      if (part === 'arrowright') return '→';
      if (part === 'arrowup') return '↑';
      if (part === 'arrowdown') return '↓';
      if (part === 'enter') return '↵';
      if (part === 'escape') return '⎋';
      if (part === 'backspace') return '⌫';
      if (part === 'delete') return 'Suppr';
      if (part === ' ') return 'Espace';
      if (/^f\d{1,2}$/iu.test(part)) return part.toUpperCase();
      return part.length === 1 ? part.toUpperCase() : part;
    })
    .join(macPlatform ? '' : '+');
}

export function fixedShortcutDisplayLabel(
  action: FixedShortcutAction,
  macPlatform = isMacShortcutPlatform(),
): string {
  const binding = fixedShortcutKeys(action, macPlatform)[0];
  return binding ? shortcutDisplayLabel(binding, macPlatform) : '';
}

export function editableShortcutDisplayLabel(
  bindings: ShortcutBindings,
  action: EditableShortcutAction,
  macPlatform = isMacShortcutPlatform(),
): string {
  return shortcutConflict(bindings, action, bindings[action], macPlatform)
    ? 'Raccourci à corriger'
    : shortcutDisplayLabel(bindings[action], macPlatform);
}

/** Canonical storage shape; legacy symbol chords keep the produced character, not its Shift key. */
export function normalizeStoredShortcut(value: string): string | null {
  const parts = shortcutDisplayParts(value.toLowerCase());
  const key = parts.at(-1);
  if (
    !key ||
    (Array.from(key).length !== 1 &&
      !/^(arrow(left|right|up|down)|enter|escape|backspace|delete|tab|home|end|pageup|pagedown|f([1-9]|1\d|2[0-4]))$/u.test(
        key,
      ))
  )
    return null;
  const modifiers = parts.slice(0, -1);
  const order = ['primary', 'control', 'meta', 'alt', 'shift'];
  if (new Set(modifiers).size !== modifiers.length || modifiers.some((part) => !order.includes(part)))
    return null;
  const shiftedSymbol = key.length === 1 && key !== ' ' && !/[\p{L}\p{N}]/u.test(key);
  return [
    ...order.filter((part) => modifiers.includes(part) && !(part === 'shift' && shiftedSymbol)),
    key,
  ].join('+');
}

export type ShortcutConflict =
  | { readonly kind: 'binding'; readonly action: EditableShortcutAction }
  | { readonly kind: 'reserved'; readonly label: string };

export const RESERVED_SHORTCUTS = [
  ...reservedShortcutDefinitions(isMacShortcutPlatform()),
  ...['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'].map((shortcut) => ({
    shortcut,
    scope: 'viewport' as const,
    label: 'Classement',
  })),
];

function scopesOverlap(left: ShortcutScope, right: ShortcutScope): boolean {
  if (left === 'global' || right === 'global' || left === right) return true;
  return left === 'viewport' || right === 'viewport';
}

export function systemShortcutLabel(shortcut: string, macPlatform = isMacShortcutPlatform()): string | null {
  const key = shortcut.toLowerCase();
  if (macPlatform) {
    if (key === 'primary+q' || key === 'primary+alt+q') return 'Quitter l’application';
    if (key === 'primary+m' || key === 'primary+alt+m') return 'Réduire la fenêtre';
    if (key === 'primary+w' || key === 'primary+alt+w') return 'Fermer la fenêtre';
    if (key === 'primary+h' || key === 'primary+alt+h') return 'Masquer l’application';
    if (
      key === 'primary+tab' ||
      key === 'primary+shift+tab' ||
      key === 'primary+ ' ||
      key === 'primary+alt+escape'
    )
      return 'Commande système macOS';
  } else {
    if (key.split('+').includes('meta')) return 'Commande système Windows';
    if (key === 'alt+f4') return 'Fermer la fenêtre';
    if (key === 'alt+tab' || key === 'alt+shift+tab' || key === 'alt+ ' || key === 'primary+alt+delete')
      return 'Commande système Windows';
  }
  return null;
}

export function shortcutConflict(
  bindings: ShortcutBindings,
  action: EditableShortcutAction,
  shortcut: string,
  macPlatform = isMacShortcutPlatform(),
): ShortcutConflict | null {
  const normalized = shortcut.toLowerCase();
  const systemLabel = systemShortcutLabel(normalized, macPlatform);
  if (systemLabel) return { kind: 'reserved', label: systemLabel };
  for (const candidate of EDITABLE_SHORTCUT_ACTIONS) {
    if (
      candidate !== action &&
      scopesOverlap(EDITABLE_SHORTCUT_REGISTRY[action].scope, EDITABLE_SHORTCUT_REGISTRY[candidate].scope) &&
      bindings[candidate].toLowerCase() === normalized
    ) {
      return { kind: 'binding', action: candidate };
    }
  }
  const actionScope = EDITABLE_SHORTCUT_REGISTRY[action].scope;
  const reservedShortcuts = [
    ...reservedShortcutDefinitions(macPlatform),
    ...RESERVED_SHORTCUTS.filter((item) => item.label === 'Classement'),
    ...EDITABLE_SHORTCUT_ACTIONS.filter((candidate) => candidate !== action).flatMap((candidate) => {
      const definition = EDITABLE_SHORTCUT_REGISTRY[candidate];
      return definition.aliases.map((binding) => ({
        shortcut: binding,
        label: definition.label,
        scope: definition.scope,
      }));
    }),
  ];
  for (const reserved of reservedShortcuts) {
    if (reserved.shortcut === normalized && scopesOverlap(actionScope, reserved.scope)) {
      return { kind: 'reserved', label: reserved.label };
    }
  }
  return null;
}

export function fixedShortcutMatches(
  event: ShortcutKeyboardEvent & { readonly repeat?: boolean },
  action: FixedShortcutAction,
): boolean {
  if (event.repeat && !FIXED_SHORTCUT_REGISTRY[action].repeat) return false;
  return fixedShortcutKeys(action, isMacShortcutPlatform()).some((key) => shortcutMatches(event, key));
}

export function editableShortcutMatches(
  event: ShortcutKeyboardEvent & { readonly repeat?: boolean },
  bindings: ShortcutBindings,
  action: EditableShortcutAction,
): boolean {
  const definition = EDITABLE_SHORTCUT_REGISTRY[action];
  if (event.repeat && !definition.repeat) return false;
  if (definition.aliases.some((key) => shortcutMatches(event, key))) return true;
  return (
    shortcutConflict(bindings, action, bindings[action]) === null && shortcutMatches(event, bindings[action])
  );
}
