import { Effect } from 'effect';
import { SourceQuerySession } from '../source-query-session';
import { browseSourceQuery, readSourceQuery } from './source-query-service';

export function createNativeSourceQuerySession(): SourceQuerySession {
  return new SourceQuerySession({
    read: (queryId) => Effect.runPromise(readSourceQuery(queryId)),
    page: (request) => Effect.runPromise(browseSourceQuery(request)),
  });
}
