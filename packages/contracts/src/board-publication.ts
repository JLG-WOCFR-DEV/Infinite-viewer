import { Schema } from 'effect';
import { ViewportBoardSelectionResultSchema } from './viewport';

const Revision = Schema.Number.pipe(Schema.int(), Schema.between(0, Number.MAX_SAFE_INTEGER));
/** A native camera-only revision step; never a document mutation acknowledgement. */
export const BoardCameraPublicationSchema = Schema.Struct({
  boardId: Schema.UUID,
  previousRevision: Revision,
  revision: Revision,
  selection: Schema.NullOr(ViewportBoardSelectionResultSchema),
}).pipe(
  Schema.filter(
    (value) =>
      (value.revision === value.previousRevision || value.revision === value.previousRevision + 1) &&
      (value.selection === null ||
        (value.selection.boardId.toLowerCase() === value.boardId.toLowerCase() &&
          value.selection.revision === value.revision)),
  ),
);
export type BoardCameraPublication = typeof BoardCameraPublicationSchema.Type;
export const BOARD_PUBLICATION_EVENT = 'viewport://board-camera-saved';
export const BOARD_PUBLICATION_READ = 'viewport_board_camera_publication';
