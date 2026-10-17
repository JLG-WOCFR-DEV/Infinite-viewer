import {
  BOARD_PUBLICATION_EVENT,
  BOARD_PUBLICATION_READ,
  BoardCameraPublicationSchema,
  type BoardCameraPublication,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Effect, Either, Schema } from 'effect';

const available = () => typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
export async function readBoardCameraPublication(): Promise<BoardCameraPublication | null> {
  if (!available()) return null;
  return Effect.runPromise(
    Effect.tryPromise(() => invoke<unknown>(BOARD_PUBLICATION_READ)).pipe(
      Effect.flatMap(Schema.decodeUnknown(Schema.NullOr(BoardCameraPublicationSchema))),
    ),
  );
}
export async function subscribeBoardCameraPublication(
  onNotice: (notice: BoardCameraPublication) => void,
): Promise<() => void> {
  if (!available()) return () => undefined;
  return Effect.runPromise(
    Effect.tryPromise(() =>
      listen<unknown>(BOARD_PUBLICATION_EVENT, ({ payload }) => {
        const decoded = Schema.decodeUnknownEither(BoardCameraPublicationSchema)(payload);
        if (Either.isRight(decoded)) onNotice(decoded.right);
      }),
    ),
  );
}
