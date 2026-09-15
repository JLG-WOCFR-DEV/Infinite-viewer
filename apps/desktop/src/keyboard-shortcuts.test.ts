import { describe, expect, it } from 'vitest';

import {
  classificationShortcutFromKey,
  descriptorBlocksApplicationShortcut,
  descriptorIsEditable,
  isNativeFullscreenShortcut,
  resolveDoubleClickInspect,
} from './keyboard-shortcuts';

describe('application keyboard shortcut targeting', () => {
  it.each(['button', 'input', 'select', 'textarea'])('does not steal keys from a %s', (tagName) => {
    expect(descriptorBlocksApplicationShortcut({ tagName, role: null, contentEditable: false })).toBe(true);
  });

  it('does not steal keys from editable and ARIA controls', () => {
    expect(descriptorBlocksApplicationShortcut({ tagName: 'div', role: null, contentEditable: true })).toBe(
      true,
    );
    expect(
      descriptorBlocksApplicationShortcut({ tagName: 'div', role: 'slider', contentEditable: false }),
    ).toBe(true);
  });

  it('does not steal keys from a search textbox or rename field', () => {
    expect(
      descriptorBlocksApplicationShortcut({ tagName: 'input', role: 'textbox', contentEditable: false }),
    ).toBe(true);
    expect(
      descriptorBlocksApplicationShortcut({ tagName: 'div', role: 'textbox', contentEditable: false }),
    ).toBe(true);
  });

  it('lets the viewport listbox keep arrow and select-all shortcuts', () => {
    expect(
      descriptorBlocksApplicationShortcut({ tagName: 'main', role: 'listbox', contentEditable: false }),
    ).toBe(false);
  });

  it('treats fields as editable without treating chrome buttons as editors', () => {
    expect(descriptorIsEditable({ tagName: 'button', role: null, contentEditable: false })).toBe(false);
    expect(descriptorIsEditable({ tagName: 'input', role: null, contentEditable: false })).toBe(true);
    expect(descriptorIsEditable({ tagName: 'div', role: 'textbox', contentEditable: false })).toBe(true);
    expect(descriptorIsEditable({ tagName: 'div', role: null, contentEditable: true })).toBe(true);
  });
});

describe('classificationShortcutFromKey', () => {
  it('maps ratings and standard colour labels without stealing configurable actions', () => {
    expect(classificationShortcutFromKey('0')).toEqual({ kind: 'rating', rating: 0 });
    expect(classificationShortcutFromKey('5')).toEqual({ kind: 'rating', rating: 5 });
    expect(classificationShortcutFromKey('6')).toEqual({ kind: 'label', label: 'red' });
    expect(classificationShortcutFromKey('7')).toEqual({ kind: 'label', label: 'yellow' });
    expect(classificationShortcutFromKey('8')).toEqual({ kind: 'label', label: 'green' });
    expect(classificationShortcutFromKey('9')).toEqual({ kind: 'label', label: 'blue' });
    expect(classificationShortcutFromKey('f')).toBeNull();
    expect(classificationShortcutFromKey('r')).toBeNull();
    expect(classificationShortcutFromKey('R')).toBeNull();
  });

  it('toggles Photo double-click between 100 % and Ajuster', () => {
    expect(resolveDoubleClickInspect('fit')).toBe('actual');
    expect(resolveDoubleClickInspect('actual')).toBe('fit');
  });

  it('recognizes F11 and Control+Command+F as native fullscreen', () => {
    expect(isNativeFullscreenShortcut({ key: 'F11', ctrlKey: false, metaKey: false })).toBe(true);
    expect(isNativeFullscreenShortcut({ key: 'f', ctrlKey: true, metaKey: true })).toBe(true);
    expect(isNativeFullscreenShortcut({ key: 'f', ctrlKey: false, metaKey: true })).toBe(false);
    expect(isNativeFullscreenShortcut({ key: 'f', ctrlKey: false, metaKey: false })).toBe(false);
  });

  it('maps physical digit keys independently of the active keyboard layout', () => {
    expect(classificationShortcutFromKey('%', 'Digit5')).toEqual({ kind: 'rating', rating: 5 });
    expect(classificationShortcutFromKey('-', 'Digit6')).toEqual({ kind: 'label', label: 'red' });
    expect(classificationShortcutFromKey('5', 'Numpad5')).toEqual({ kind: 'rating', rating: 5 });
  });
});
