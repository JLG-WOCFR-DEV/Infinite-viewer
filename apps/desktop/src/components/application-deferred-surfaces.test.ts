// @vitest-environment jsdom
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { DeferredSurfacePreload } from './application-deferred-surfaces';

let root: Root | null;
let container: HTMLDivElement;
async function render(preload: () => void) {
  await act(async () => root?.render(createElement(DeferredSurfacePreload, { preload })));
}
async function unmount() {
  const mounted = root;
  if (!mounted) return;
  await act(async () => mounted.unmount());
  root = null;
}
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  vi.stubGlobal('requestIdleCallback', undefined);
  vi.stubGlobal('cancelIdleCallback', undefined);
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await unmount();
  container.remove();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it('waits for an idle slot instead of loading chunks during the first render', async () => {
  const request = vi.fn<typeof requestIdleCallback>(() => 41);
  vi.stubGlobal('requestIdleCallback', request);
  vi.stubGlobal('cancelIdleCallback', vi.fn<typeof cancelIdleCallback>());
  const preload = vi.fn<() => void>();
  await render(preload);
  expect(preload).not.toHaveBeenCalled();
  const callback = request.mock.calls[0]?.[0];
  expect(callback).toBeTypeOf('function');
  callback?.({ didTimeout: false, timeRemaining: () => 10 });
  expect(preload).toHaveBeenCalledOnce();
});

it('cancels a pending idle preload when its surface unmounts', async () => {
  const cancel = vi.fn<typeof cancelIdleCallback>();
  vi.stubGlobal(
    'requestIdleCallback',
    vi.fn<typeof requestIdleCallback>(() => 42),
  );
  vi.stubGlobal('cancelIdleCallback', cancel);
  await render(vi.fn<() => void>());
  await unmount();
  expect(cancel).toHaveBeenCalledWith(42);
});

it('defers chunk loading to a timer when idle callbacks are unavailable', async () => {
  const preload = vi.fn<() => void>();
  await render(preload);
  expect(preload).not.toHaveBeenCalled();
  vi.runOnlyPendingTimers();
  expect(preload).toHaveBeenCalledOnce();
});

it('does not start a fallback preload after its surface unmounts', async () => {
  const preload = vi.fn<() => void>();
  await render(preload);
  await unmount();
  vi.runOnlyPendingTimers();
  expect(preload).not.toHaveBeenCalled();
});
