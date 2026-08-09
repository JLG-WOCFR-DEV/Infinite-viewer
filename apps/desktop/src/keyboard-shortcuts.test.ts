import { describe, expect, it } from 'vitest';

import { descriptorBlocksApplicationShortcut } from './keyboard-shortcuts';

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
