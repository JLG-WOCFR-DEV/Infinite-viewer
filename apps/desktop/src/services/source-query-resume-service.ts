import { Effect, Either, Schema } from 'effect';
import {
  SOURCE_QUERY_RESUME_KEY,
  SourceQueryResumeSchema,
  type SourceQueryResume,
} from '../source-query-resume';

export type SourceQueryResumeStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

export function readSourceQueryResume(storage: SourceQueryResumeStorage) {
  return Effect.gen(function* () {
    const raw = yield* Effect.try(() => storage.getItem(SOURCE_QUERY_RESUME_KEY));
    if (raw === null) return null;
    const parsed = yield* Effect.try((): unknown => JSON.parse(raw));
    const decoded = Schema.decodeUnknownEither(SourceQueryResumeSchema)(parsed);
    return Either.isRight(decoded) ? decoded.right : null;
  }).pipe(Effect.catchAll(() => Effect.succeed(null)));
}

export function writeSourceQueryResume(
  storage: SourceQueryResumeStorage,
  bookmark: SourceQueryResume | null,
) {
  return Effect.gen(function* () {
    const validated = yield* Schema.decodeUnknown(Schema.NullOr(SourceQueryResumeSchema))(bookmark);
    yield* Effect.try(() => {
      if (validated) storage.setItem(SOURCE_QUERY_RESUME_KEY, JSON.stringify(validated));
      else storage.removeItem(SOURCE_QUERY_RESUME_KEY);
    });
  });
}
