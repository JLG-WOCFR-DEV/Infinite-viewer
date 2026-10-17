import {
  NoteTextNoticeSchema,
  VIEWPORT_COMMANDS,
  VIEWPORT_EVENTS,
  type NoteTextNotice,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Effect, Schema } from 'effect';

const hasRuntime = () => typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;

export async function readNoteTextNotice(): Promise<NoteTextNotice> {
  if (!hasRuntime()) return { boardId: null, revision: null, notice: 'clear' };
  return Effect.runPromise(
    Effect.tryPromise(() => invoke<unknown>(VIEWPORT_COMMANDS.noteTextStatus)).pipe(
      Effect.flatMap(Schema.decodeUnknown(NoteTextNoticeSchema)),
    ),
  );
}

export async function subscribeNoteTextNotice(
  onNotice: (notice: NoteTextNotice) => void,
): Promise<() => void> {
  if (!hasRuntime()) return () => undefined;
  return listen<unknown>(VIEWPORT_EVENTS.noteText, (event) => {
    let notice: NoteTextNotice;
    try {
      notice = Schema.decodeUnknownSync(NoteTextNoticeSchema)(event.payload);
    } catch {
      return;
    }
    onNotice(notice);
  });
}
