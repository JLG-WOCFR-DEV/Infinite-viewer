// @vitest-environment jsdom
import { act, createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import type { NoteTextNotice } from '@infinite-viewer/contracts';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { readNoteTextNotice, subscribeNoteTextNotice } from '../services/note-text-service';
import { useNoteTextNotice } from './use-note-text-notice';

vi.mock('../services/note-text-service', () => ({
  readNoteTextNotice: vi.fn<typeof readNoteTextNotice>(),
  subscribeNoteTextNotice: vi.fn<typeof subscribeNoteTextNotice>(),
}));
const first = 'd0000000-0000-4000-8000-000000000001';
const second = 'd0000000-0000-4000-8000-000000000002';
let root: Root;
let container: HTMLDivElement;
let listeners: Array<(notice: NoteTextNotice) => void>;
let unsubscribe: ReturnType<typeof vi.fn<() => void>>;
function Surface({ boardId, revision }: { boardId: string; revision: number }) {
  return <span>{useNoteTextNotice(boardId, revision)}</span>;
}
async function render(boardId = first, revision = 1) {
  await act(async () => root.render(createElement(Surface, { boardId, revision })));
}
beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT', true);
  container = document.createElement('div');
  document.body.append(container);
  root = createRoot(container);
  listeners = [];
  unsubscribe = vi.fn<() => void>();
  vi.mocked(subscribeNoteTextNotice).mockImplementation((listener) => {
    listeners.push(listener);
    return Promise.resolve(unsubscribe);
  });
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.unstubAllGlobals();
});

it('keeps a newer native event when the initial read resolves late', async () => {
  const read = Promise.withResolvers<NoteTextNotice>();
  vi.mocked(readNoteTextNotice).mockReturnValue(read.promise);
  await render();
  await act(async () => listeners[0]?.({ boardId: first, revision: 1, notice: 'reduced' }));
  await act(async () => read.resolve({ boardId: first, revision: 1, notice: 'clear' }));
  expect(container.textContent).toBe('reduced');
});
it('rejects events and pending reads from a departed document or revision', async () => {
  const old = Promise.withResolvers<NoteTextNotice>();
  vi.mocked(readNoteTextNotice)
    .mockReturnValueOnce(old.promise)
    .mockResolvedValue({ boardId: second, revision: 2, notice: 'clear' });
  await render();
  await render(second, 2);
  await act(async () => {
    listeners[0]?.({ boardId: first, revision: 1, notice: 'unavailable' });
    listeners[1]?.({ boardId: second, revision: 1, notice: 'unavailable' });
    old.resolve({ boardId: first, revision: 1, notice: 'reduced' });
  });
  expect(container.textContent).toBe('clear');
  expect(unsubscribe).toHaveBeenCalledOnce();
  await act(async () => listeners[1]?.({ boardId: second, revision: 2, notice: 'unavailable' }));
  expect(container.textContent).toBe('unavailable');
});
it('releases a subscription that finishes after unmount and does not read', async () => {
  const subscription = Promise.withResolvers<() => void>();
  vi.mocked(subscribeNoteTextNotice).mockReturnValue(subscription.promise);
  await render();
  await act(async () => root.unmount());
  await act(async () => subscription.resolve(unsubscribe));
  expect(unsubscribe).toHaveBeenCalledOnce();
  expect(readNoteTextNotice).not.toHaveBeenCalled();
});
