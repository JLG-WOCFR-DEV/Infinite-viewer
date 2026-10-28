import {
  BOARD_SESSION_COMMANDS,
  BOARD_SESSION_EVENT,
  BoardSessionActionSchema,
  BoardSessionActionFailureSchema,
  BoardSessionConfirmationSchema,
  BoardSessionStatusSchema,
  BoardSessionIdentitySchema,
  BoardSessionRefreshSchema,
  sameSessionInstallation,
  sameSessionTarget,
  type BoardSessionAction,
  type BoardSessionActionFailure,
  type BoardSessionIdentity,
  type BoardSessionStatus,
} from '@infinite-viewer/contracts';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Effect, Either, Schema } from 'effect';
import { isE2EMode } from '../e2e-mode';

export class BoardSessionError extends Error {
  constructor(readonly reason: BoardSessionActionFailure) {
    super(reason);
  }
}
interface Adapter {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
  subscribe: (receive: (value: unknown) => void) => Promise<() => void>;
}
let adapter: Adapter | null = null;
const native = () => typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
export const boardSessionAvailable = () => native() || adapter !== null;
export function installBoardSessionE2EAdapter(value: Adapter) {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    throw new Error('Session fixtures require an E2E build.');
  if (!native()) adapter = value;
}
const strict = { onExcessProperty: 'error' } as const;
function failure(cause: unknown) {
  const decoded = Schema.decodeUnknownEither(BoardSessionActionFailureSchema)(cause);
  return new BoardSessionError(Either.isRight(decoded) ? decoded.right : 'unavailable');
}
function call<A, I>(command: string, args: Record<string, unknown>, schema: Schema.Schema<A, I>) {
  return Effect.tryPromise({
    try: () =>
      native()
        ? invoke<unknown>(command, args)
        : adapter
          ? adapter.invoke(command, args)
          : Promise.reject('unavailable'),
    catch: failure,
  }).pipe(
    Effect.flatMap((value) => Schema.decodeUnknown(schema, strict)(value)),
    Effect.mapError((cause) =>
      cause instanceof BoardSessionError ? cause : new BoardSessionError('unavailable'),
    ),
  );
}
async function run<A, E>(effect: Effect.Effect<A, E>): Promise<A> {
  const result = await Effect.runPromise(Effect.either(effect));
  if (Either.isLeft(result)) throw result.left;
  return result.right;
}
export const readBoardSessionStatus = () =>
  run(call(BOARD_SESSION_COMMANDS.read, {}, BoardSessionStatusSchema));
export const actOnBoardSession = (request: BoardSessionAction) =>
  run(
    Schema.decodeUnknown(
      BoardSessionActionSchema,
      strict,
    )(request).pipe(
      Effect.flatMap((validated) =>
        call(BOARD_SESSION_COMMANDS.action, { request: validated }, BoardSessionConfirmationSchema),
      ),
      Effect.filterOrFail(
        (reply) =>
          sameSessionInstallation(reply.target, request.target) &&
          (request.kind === 'recover' || sameSessionTarget(reply.target, request.target)),
        () => new BoardSessionError('unavailable'),
      ),
    ),
  );
export const refreshBoardSession = (identity: BoardSessionIdentity) =>
  run(
    Schema.decodeUnknown(
      BoardSessionIdentitySchema,
      strict,
    )(identity).pipe(
      Effect.flatMap((validated) =>
        call(BOARD_SESSION_COMMANDS.refresh, { identity: validated }, BoardSessionRefreshSchema),
      ),
      Effect.filterOrFail(
        (reply) => sameSessionInstallation(identity, reply.identity),
        () => new BoardSessionError('unavailable'),
      ),
    ),
  );
export function subscribeBoardSession(receive: (status: BoardSessionStatus | null) => void) {
  const accept = (value: unknown) => {
    const decoded = Schema.decodeUnknownEither(Schema.NullOr(BoardSessionStatusSchema), strict)(value);
    // A malformed status cannot leave a previously displayed Saved result authoritative.
    receive(Either.isRight(decoded) ? decoded.right : null);
  };
  return run(
    Effect.tryPromise({
      try: () =>
        native()
          ? listen<unknown>(BOARD_SESSION_EVENT, ({ payload }) => accept(payload))
          : adapter
            ? adapter.subscribe(accept)
            : Promise.reject('unavailable'),
      catch: failure,
    }),
  );
}
