import { describe, expect, it } from 'vitest';

import { classificationShortcutFromKey, descriptorBlocksApplicationShortcut } from './keyboard-shortcuts';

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

  it('allows shortcuts from the viewport surface', () => {
    expect(
      descriptorBlocksApplicationShortcut({ tagName: 'main', role: 'listbox', contentEditable: false }),
    ).toBe(false);
  });
});

describe('classificationShortcutFromKey', () => {
  it('maps ratings, standard colour labels and favorite without stealing rotation R', () => {
    expect(classificationShortcutFromKey('0')).toEqual({ kind: 'rating', rating: 0 });
    expect(classificationShortcutFromKey('5')).toEqual({ kind: 'rating', rating: 5 });
    expect(classificationShortcutFromKey('6')).toEqual({ kind: 'label', label: 'red' });
    expect(classificationShortcutFromKey('7')).toEqual({ kind: 'label', label: 'yellow' });
    expect(classificationShortcutFromKey('8')).toEqual({ kind: 'label', label: 'green' });
    expect(classificationShortcutFromKey('9')).toEqual({ kind: 'label', label: 'blue' });
    expect(classificationShortcutFromKey('f')).toEqual({ kind: 'favorite' });
    expect(classificationShortcutFromKey('F')).toEqual({ kind: 'favorite' });
    expect(classificationShortcutFromKey('r')).toBeNull();
    expect(classificationShortcutFromKey('R')).toBeNull();
  });

  it('maps physical digit keys independently of the active keyboard layout', () => {
    expect(classificationShortcutFromKey('%', 'Digit5')).toEqual({ kind: 'rating', rating: 5 });
    expect(classificationShortcutFromKey('-', 'Digit6')).toEqual({ kind: 'label', label: 'red' });
    expect(classificationShortcutFromKey('5', 'Numpad5')).toEqual({ kind: 'rating', rating: 5 });
  });
});
