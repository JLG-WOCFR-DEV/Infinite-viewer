import { Data } from 'effect';

export class SourceQueryNotFoundError extends Data.TaggedError('SourceQueryNotFoundError')<{
  readonly queryId: string;
  readonly cause: unknown;
}> {
  override get message(): string {
    return 'Ce regroupement n’existe plus dans le catalogue.';
  }
}

/** The current native read command returns strings. Only its exact, owner-matching missing-query error is terminal. */
export function sourceQueryReadFailure(queryId: string, cause: unknown): Error {
  if (
    typeof cause === 'string' &&
    cause.toLowerCase() === `source query ${queryId.toLowerCase()} does not exist`
  ) {
    return new SourceQueryNotFoundError({ queryId, cause });
  }
  return new Error('La requête des sources n’a pas pu aboutir.', { cause });
}
