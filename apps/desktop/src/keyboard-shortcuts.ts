const INTERACTIVE_TAGS = new Set(['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA']);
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

export function targetIsViewport(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest('[data-testid="atlas-viewport"]') !== null;
}

export type ClassificationShortcut =
  | { readonly kind: 'rating'; readonly rating: 0 | 1 | 2 | 3 | 4 | 5 }
  | { readonly kind: 'favorite' }
  | { readonly kind: 'label'; readonly label: 'yellow' | 'red' | 'blue' | 'green' };

export function classificationShortcutFromKey(key: string): ClassificationShortcut | null {
  if (key === '0') return { kind: 'rating', rating: 0 };
  if (key === '1') return { kind: 'rating', rating: 1 };
  if (key === '2') return { kind: 'rating', rating: 2 };
  if (key === '3') return { kind: 'rating', rating: 3 };
  if (key === '4') return { kind: 'rating', rating: 4 };
  if (key === '5') return { kind: 'rating', rating: 5 };
  if (key === '6') return { kind: 'label', label: 'red' };
  if (key === '7') return { kind: 'label', label: 'yellow' };
  if (key === '8') return { kind: 'label', label: 'green' };
  if (key === '9') return { kind: 'label', label: 'blue' };
  switch (key.toLowerCase()) {
    case 'f':
      return { kind: 'favorite' };
    default:
      return null;
  }
}
