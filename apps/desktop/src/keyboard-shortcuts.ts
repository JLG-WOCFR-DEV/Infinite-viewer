const INTERACTIVE_TAGS = new Set(['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA']);
const EDITABLE_TAGS = new Set(['INPUT', 'SELECT', 'TEXTAREA']);
const INTERACTIVE_ROLES = new Set([
  'button',
  'checkbox',
  'combobox',
  'link',
  'menuitem',
  'radio',
  'slider',
  'spinbutton',
  'switch',
  'tab',
  'textbox',
]);
const EDITABLE_ROLES = new Set(['combobox', 'slider', 'spinbutton', 'textbox']);

export interface ShortcutTargetDescriptor {
  readonly tagName: string;
  readonly role: string | null;
  readonly contentEditable: boolean;
}

export function descriptorBlocksApplicationShortcut({
  tagName,
  role,
  contentEditable,
}: ShortcutTargetDescriptor): boolean {
  return (
    contentEditable ||
    INTERACTIVE_TAGS.has(tagName.toUpperCase()) ||
    (role !== null && INTERACTIVE_ROLES.has(role))
  );
}

export function targetBlocksApplicationShortcut(target: EventTarget | null): boolean {
  let element = target instanceof HTMLElement ? target : null;
  while (element) {
    if (
      descriptorBlocksApplicationShortcut({
        tagName: element.tagName,
        role: element.getAttribute('role'),
        contentEditable: element.isContentEditable,
      })
    ) {
      return true;
    }
    element = element.parentElement;
  }
  return false;
}

export function eventBlocksApplicationShortcut(event: KeyboardEvent): boolean {
  const contexts = [event.target, document.activeElement, ...event.composedPath()];
  return contexts.some((context) => targetBlocksApplicationShortcut(context));
}

export function descriptorIsEditable({ tagName, role, contentEditable }: ShortcutTargetDescriptor): boolean {
  return (
    contentEditable || EDITABLE_TAGS.has(tagName.toUpperCase()) || (role !== null && EDITABLE_ROLES.has(role))
  );
}

export function targetIsEditable(target: EventTarget | null): boolean {
  let element = target instanceof HTMLElement ? target : null;
  while (element) {
    if (
      descriptorIsEditable({
        tagName: element.tagName,
        role: element.getAttribute('role'),
        contentEditable: element.isContentEditable,
      })
    ) {
      return true;
    }
    element = element.parentElement;
  }
  return false;
}

export function eventBlocksEditableShortcut(event: KeyboardEvent): boolean {
  const contexts = [event.target, document.activeElement, ...event.composedPath()];
  return contexts.some((context) => targetIsEditable(context));
}

export function targetIsViewport(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest('[data-testid="atlas-viewport"]') !== null;
}

/** Native window fullscreen: F11 everywhere, Control+Command+F on macOS (Preview / Finder). */
export function isNativeFullscreenShortcut(
  event: Pick<KeyboardEvent, 'ctrlKey' | 'key' | 'metaKey'>,
): boolean {
  if (event.key === 'F11') return true;
  return event.ctrlKey && event.metaKey && event.key.toLowerCase() === 'f';
}

export type ClassificationShortcut =
  | { readonly kind: 'rating'; readonly rating: 0 | 1 | 2 | 3 | 4 | 5 }
  | { readonly kind: 'label'; readonly label: 'yellow' | 'red' | 'blue' | 'green' };

export function classificationShortcutFromKey(key: string, code?: string): ClassificationShortcut | null {
  const digit = code?.match(/^Digit([0-9])$/)?.[1] ?? key;
  if (digit === '0') return { kind: 'rating', rating: 0 };
  if (digit === '1') return { kind: 'rating', rating: 1 };
  if (digit === '2') return { kind: 'rating', rating: 2 };
  if (digit === '3') return { kind: 'rating', rating: 3 };
  if (digit === '4') return { kind: 'rating', rating: 4 };
  if (digit === '5') return { kind: 'rating', rating: 5 };
  if (digit === '6') return { kind: 'label', label: 'red' };
  if (digit === '7') return { kind: 'label', label: 'yellow' };
  if (digit === '8') return { kind: 'label', label: 'green' };
  if (digit === '9') return { kind: 'label', label: 'blue' };
  return null;
}

/**
 * Photo double-click: inspect the pointed detail at 100 %, or fit again when already at 100 %.
 * Any zoom the user reached by wheel counts as "not fitted", so the first double-click goes to 100 %.
 */
export function resolveDoubleClickInspect(current: 'fit' | 'fill' | 'actual'): 'fit' | 'fill' | 'actual' {
  return current === 'actual' ? 'fit' : 'actual';
}
