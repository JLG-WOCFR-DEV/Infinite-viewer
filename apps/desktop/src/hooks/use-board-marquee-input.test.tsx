// @vitest-environment jsdom
import { act, createElement, useEffect, useRef } from 'react';
import type { BoardGestureResult, ViewportSyncResult } from '@infinite-viewer/contracts';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { useViewportInput } from './use-viewport-input';
import { applyBoardGesture, readBoardGestureContext } from '../services/board-gesture-service';
import { applyViewportInput } from '../services/viewport-service';

vi.mock('../services/board-gesture-service', () => ({
  applyBoardGesture: vi.fn<typeof applyBoardGesture>(),
  readBoardGestureContext: vi.fn<typeof readBoardGestureContext>(),
}));
vi.mock('../services/viewport-service', () => ({ applyViewportInput: vi.fn<typeof applyViewportInput>() }));
const context = { boardId: 'd0000000-0000-4000-8000-000000000001', revision: 2 };
const commit = vi.fn<(result: BoardGestureResult) => void>();
const sync = vi.fn<(result: ViewportSyncResult) => void>();
let root: Root | null = null;
let container: HTMLDivElement;
let consume: () => boolean;
function Surface() {
  const ref = useRef<HTMLButtonElement>(null);
  const input = useViewportInput({
    targetRef: ref,
    boardContext: context,
    layoutMode: 'canvas',
    onRendererStateChange: sync,
    onBoardGestureCommit: commit,
  });
  useEffect(() => {
    consume = input.consumeSuppressedClick;
  }, [input.consumeSuppressedClick]);
  return (
    <button type="button" ref={ref} data-testid="surface">
      Test viewport
    </button>
  );
}
async function mount() {
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
  await act(async () => root?.render(createElement(Surface)));
  const surface = container.querySelector<HTMLElement>('[data-testid="surface"]');
  if (!surface) throw new Error('Missing surface');
  vi.spyOn(surface, 'getBoundingClientRect').mockReturnValue(new DOMRect(10, 20, 500, 300));
  return surface;
}
function pointer(surface: HTMLElement, type: string, x: number, y: number, options: MouseEventInit = {}) {
  surface.dispatchEvent(
    Object.assign(
      new MouseEvent(type, {
        bubbles: true,
        cancelable: true,
        clientX: x,
        clientY: y,
        button: 0,
        ...options,
      }),
      { pointerId: 7 },
    ),
  );
}
beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal(
    'requestAnimationFrame',
    vi.fn(() => 1),
  );
  vi.stubGlobal('cancelAnimationFrame', vi.fn());
  vi.mocked(readBoardGestureContext).mockResolvedValue({ ...context, scopeGeneration: 4 });
  vi.mocked(applyBoardGesture).mockResolvedValue({ active: false, document: null });
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  container?.remove();
  vi.unstubAllGlobals();
});

it('finishes outside the surface when pointer capture is unavailable', async () => {
  const surface = await mount();
  pointer(surface, 'pointerdown', 40, 50);
  window.dispatchEvent(
    Object.assign(new MouseEvent('pointermove', { clientX: 600, clientY: 90 }), { pointerId: 7 }),
  );
  window.dispatchEvent(
    Object.assign(new MouseEvent('pointerup', { clientX: 620, clientY: 100 }), { pointerId: 7 }),
  );
  await vi.waitFor(() => expect(commit).toHaveBeenCalledOnce());
  expect(vi.mocked(applyBoardGesture).mock.calls.at(-2)?.[0].action).toEqual({
    type: 'update',
    x: 610,
    y: 80,
    dtMs: 0,
  });
  expect(consume()).toBe(true);
});

it('suppresses the click when only the release reveals displacement', async () => {
  const surface = await mount();
  pointer(surface, 'pointerdown', 40, 50);
  pointer(surface, 'pointerup', 80, 90);
  await vi.waitFor(() => expect(commit).toHaveBeenCalledOnce());
  expect(consume()).toBe(true);
});

it.each([
  [{}, 'replace', false],
  [{ shiftKey: true }, 'add', false],
  [{ metaKey: true }, 'toggle', false],
  [{ ctrlKey: true, shiftKey: true }, 'toggle', false],
  [{ button: 1 }, 'replace', true],
] as const)(
  'transports modifier intent and final outside coordinates for %j',
  async (modifiers, mode, pan) => {
    const surface = await mount();
    pointer(surface, 'pointerdown', 40, 50, modifiers);
    pointer(surface, 'pointermove', 35, 80, modifiers);
    pointer(surface, 'pointerup', -10, 90, modifiers);
    await vi.waitFor(() => expect(commit).toHaveBeenCalledOnce());
    const calls = vi.mocked(applyBoardGesture).mock.calls.map(([payload]) => payload);
    expect(calls[0]?.action).toEqual({ type: 'begin', x: 30, y: 30, pan, selectionMode: mode });
    expect(calls.at(-2)?.action).toEqual({ type: 'update', x: -20, y: 70, dtMs: 0 });
    expect(calls.at(-1)?.action.type).toBe('end');
    expect(new Set(calls.map((payload) => payload.interactionId)).size).toBe(1);
    expect(consume()).toBe(true);
  },
);

it.each(['escape', 'focus', 'blur', 'wheel', 'capture'] as const)(
  'cancels on %s and suppresses the trailing click',
  async (reason) => {
    const surface = await mount();
    pointer(surface, 'pointerdown', 40, 50);
    pointer(surface, 'pointermove', 80, 90);
    await vi.waitFor(() => expect(applyBoardGesture).toHaveBeenCalled());
    if (reason === 'escape')
      surface.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    if (reason === 'blur') window.dispatchEvent(new Event('blur'));
    if (reason === 'wheel')
      surface.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: true, deltaY: 120 }));
    if (reason === 'capture') pointer(surface, 'lostpointercapture', 80, 90);
    let escapePrevented = false;
    if (reason === 'focus') {
      const input = document.createElement('input');
      container.append(input);
      input.focus();
      const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
      input.dispatchEvent(escape);
      escapePrevented = escape.defaultPrevented;
    }
    pointer(surface, 'pointerup', 80, 90);
    await vi.waitFor(() =>
      expect(vi.mocked(applyBoardGesture).mock.calls.at(-1)?.[0].action.type).toBe('cancel'),
    );
    expect(vi.mocked(applyBoardGesture).mock.calls.some(([payload]) => payload.action.type === 'end')).toBe(
      false,
    );
    expect(commit).not.toHaveBeenCalled();
    expect(consume()).toBe(true);
    expect(escapePrevented).toBe(false);
  },
);
