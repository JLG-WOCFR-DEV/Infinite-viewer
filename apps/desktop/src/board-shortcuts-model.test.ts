import { expect, it } from 'vitest';
import { boardShortcut } from './board-shortcuts-model';
const key = (value: string, flags = {}) =>
  boardShortcut({ key: value, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...flags });
it('reserves undo/redo and semantic fit without inheriting source file shortcuts', () => {
  expect(key('z', { metaKey: true })).toBe('undo');
  expect(key('Z', { ctrlKey: true, shiftKey: true })).toBe('redo');
  expect(key('Home')).toBe('fit');
  expect(key('Home', { shiftKey: true })).toBe('fitSelected');
  expect(key('a', { metaKey: true })).toBe('selectAll');
  expect(key('a', { ctrlKey: true, shiftKey: true })).toBe('clearSelection');
  expect(key('Escape')).toBe('close');
  expect(key('Delete')).toBeNull();

  expect(key('z', { metaKey: true, altKey: true })).toBeNull();
});

it('uses explicit Alt Shift size shortcuts and keeps other arrow/modifier combinations free', () => {
  expect(key('ArrowUp', { altKey: true, shiftKey: true })).toBe('growSelection');
  expect(key('ArrowDown', { altKey: true, shiftKey: true })).toBe('shrinkSelection');
  expect(key('ArrowUp')).toBeNull();
  expect(key('ArrowUp', { altKey: true })).toBeNull();
  expect(key('ArrowUp', { altKey: true, shiftKey: true, metaKey: true })).toBeNull();
});
