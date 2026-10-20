import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const bridge = vi.hoisted(() => {
  // Pure input tests may already have imported the hook with the real React runtime.
  vi.resetModules();
  return { cleanups: [] as Array<() => void> };
});
vi.mock('react', () => ({
  useRef: <T>(current: T) => ({ current }),
  useCallback: <T>(callback: T) => callback,
  useEffect: (effect: () => void | (() => void)) => {
    const cleanup = effect();
    if (cleanup) bridge.cleanups.push(cleanup);
  },
}));
vi.mock('../services/viewport-service', () => ({
  applyViewportInput: vi.fn<typeof import('../services/viewport-service').applyViewportInput>(),
}));

import { useViewportInput } from './use-viewport-input';

class PointerSurface extends EventTarget {
  readonly style = { cursor: '' };
  readonly focus = vi.fn<(options?: FocusOptions) => void>();
  readonly setPointerCapture = vi.fn<(pointerId: number) => void>();
  readonly releasePointerCapture = vi.fn<(pointerId: number) => void>();
  readonly getBoundingClientRect = () => ({ left: 10, top: 20 });
}

function pointer(type: string, button: number): Event {
  return Object.assign(new Event(type, { cancelable: true }), {
    button,
    pointerId: 1,
    clientX: 100,
    clientY: 100,
  });
}

function usePointerBridge(surface: PointerSurface) {
  return useViewportInput({
    // oxlint-disable-next-line typescript/no-unsafe-type-assertion -- Controlled DOM test double implements the pointer bridge methods exercised here; native E2E verifies the real element.
    targetRef: { current: surface as unknown as HTMLElement },
    colorPicking: true,
    onRendererStateChange: vi.fn<Parameters<typeof useViewportInput>[0]['onRendererStateChange']>(),
  });
}

beforeEach(() => {
  vi.stubGlobal(
    'requestAnimationFrame',
    vi.fn(() => 1),
  );
  vi.stubGlobal('cancelAnimationFrame', vi.fn<typeof cancelAnimationFrame>());
});
afterEach(() => {
  for (const cleanup of bridge.cleanups.splice(0)) cleanup();
  vi.unstubAllGlobals();
});

describe('Photo eyedropper pointer ownership', () => {
  it('keeps primary clicks for sampling without starting a camera drag', () => {
    const surface = new PointerSurface();
    const input = usePointerBridge(surface);
    const down = pointer('pointerdown', 0);
    surface.dispatchEvent(down);
    surface.dispatchEvent(pointer('pointermove', 0));
    surface.dispatchEvent(pointer('pointerup', 0));
    expect(surface.style.cursor).toBe('crosshair');
    expect(down.defaultPrevented).toBe(false);
    expect(surface.setPointerCapture).not.toHaveBeenCalled();
    expect(requestAnimationFrame).not.toHaveBeenCalled();
    expect(input.consumeSuppressedClick()).toBe(false);
  });

  it('retains middle-button pan and restores the eyedropper cursor on release', () => {
    const surface = new PointerSurface();
    usePointerBridge(surface);
    const down = pointer('pointerdown', 1);
    surface.dispatchEvent(down);
    expect(down.defaultPrevented).toBe(true);
    expect(surface.style.cursor).toBe('grabbing');
    expect(surface.setPointerCapture).toHaveBeenCalledWith(1);
    expect(requestAnimationFrame).toHaveBeenCalledOnce();
    surface.dispatchEvent(pointer('pointerup', 1));
    expect(surface.releasePointerCapture).toHaveBeenCalledWith(1);
    expect(surface.style.cursor).toBe('crosshair');
  });
});
