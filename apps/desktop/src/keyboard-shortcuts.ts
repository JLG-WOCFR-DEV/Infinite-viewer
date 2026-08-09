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
