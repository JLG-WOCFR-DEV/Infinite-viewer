import { Effect } from 'effect';
import { SourceManagement } from '../source-management';
import {
  chooseSourceFolders,
  prepareSourceFolders,
  listChosenSources,
  removeChosenSource,
  discardFolderGrant,
} from './source-query-service';
import { scanSource, cancelSourceScans } from './source-scan-service';

export function createNativeSourceManagement(): SourceManagement {
  return new SourceManagement({
    list: () => Effect.runPromise(listChosenSources()),
    choose: () => Effect.runPromise(chooseSourceFolders()),
    prepare: (id) => Effect.runPromise(prepareSourceFolders(id)),
    remove: (id) => Effect.runPromise(removeChosenSource(id)),
    discard: (id) => Effect.runPromise(discardFolderGrant(id)),
    scan: (grant, onProgress, signal) =>
      Effect.runPromise(
        scanSource(
          { rootId: grant.rootId, folderGrantId: grant.folderGrantId, scanId: crypto.randomUUID() },
          onProgress,
        ).pipe(
          Effect.map(({ result }) => result),
          Effect.onInterrupt(() => cancelSourceScans(grant.rootId).pipe(Effect.ignore)),
        ),
        { signal },
      ),
  });
}
