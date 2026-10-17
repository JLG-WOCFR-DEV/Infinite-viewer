import { Schema } from 'effect';

export const ApplicationCloseSnapshotSchema = Schema.Struct({
  revision: Schema.String.pipe(
    Schema.pattern(/^(0|[1-9][0-9]{0,19})$/),
    Schema.filter((v) => BigInt(v) <= 18446744073709551615n),
  ),
  requestId: Schema.NullOr(Schema.UUID),
  target: Schema.NullOr(Schema.Literal('window', 'application')),
  phase: Schema.Literal('idle', 'decision', 'draining', 'recovering', 'prepared', 'closing', 'failed'),
  error: Schema.NullOr(Schema.String.pipe(Schema.maxLength(512))),
}).pipe(
  Schema.filter((v) => {
    const active = v.phase !== 'idle' && v.phase !== 'failed';
    return active
      ? v.requestId !== null && v.target !== null && v.error === null
      : v.requestId === null && v.target === null;
  }),
);
export type ApplicationCloseSnapshot = typeof ApplicationCloseSnapshotSchema.Type;
export const APPLICATION_CLOSE_EVENT = 'application://close-state';
