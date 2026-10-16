import { describe, expect, it } from 'vitest';
import { Effect } from 'effect';
import { SourceQueryNotFoundError, sourceQueryReadFailure } from './source-query-error';
import { runSourceQueryEffect } from './services/source-query-service';

const QUERY = '00000000-0000-4000-8000-000000000001';
const OTHER = '00000000-0000-4000-8000-000000000002';

describe('native missing-query classification', () => {
  it('classifies only the exact missing owner and keeps unrelated failures recoverable', () => {
    const cause = `source query ${QUERY} does not exist`;
    const missing = sourceQueryReadFailure(QUERY, cause);
    expect(missing).toBeInstanceOf(SourceQueryNotFoundError);
    expect(missing).toMatchObject({ queryId: QUERY, cause });
    for (const value of [
      'database is locked',
      `source query ${OTHER} does not exist`,
      `${cause}: another failure`,
      { message: cause },
    ]) {
      const error = sourceQueryReadFailure(QUERY, value);
      expect(error).not.toBeInstanceOf(SourceQueryNotFoundError);
      expect(error.cause).toBe(value);
    }
  });

  it('keeps the terminal owner error intact across the Effect-to-Promise boundary', async () => {
    const failure = sourceQueryReadFailure(QUERY, `source query ${QUERY} does not exist`);
    await expect(runSourceQueryEffect(Effect.fail(failure))).rejects.toBe(failure);
    await expect(runSourceQueryEffect(Effect.succeed(QUERY))).resolves.toBe(QUERY);
  });
});
