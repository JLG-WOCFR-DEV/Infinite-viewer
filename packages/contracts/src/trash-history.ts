import { Schema } from 'effect';
export const TRASH_HISTORY_COMMANDS = {
  read: 'photo_read_trash_history',
  apply: 'photo_apply_trash_history_action',
} as const;
export const TrashHistoryStateSchema = Schema.Literal(
  'prepared',
  'moved',
  'trashed',
  'restoring',
  'restored',
  'cancelled',
);
export const TrashHistoryFailureSchema = Schema.Literal(
  'source-unavailable',
  'receipt-unavailable',
  'identity-changed',
  'catalogue-unavailable',
);
export const TrashHistoryActionSchema = Schema.Literal('recover', 'restore', 'forget');
export type TrashHistoryAction = typeof TrashHistoryActionSchema.Type;
export const TrashHistoryEntrySchema = Schema.Struct({
  operationId: Schema.UUID,
  fileName: Schema.String.pipe(Schema.minLength(1), Schema.maxLength(1024)),
  state: TrashHistoryStateSchema,
  failureCode: Schema.NullOr(TrashHistoryFailureSchema),
  updatedAtMs: Schema.Number.pipe(Schema.int(), Schema.nonNegative()),
});
export type TrashHistoryEntry = typeof TrashHistoryEntrySchema.Type;
const Count = Schema.Number.pipe(Schema.int(), Schema.nonNegative());
export const TrashHistoryPageSchema = Schema.Struct({
  supported: Schema.Boolean,
  entries: Schema.Array(TrashHistoryEntrySchema).pipe(Schema.maxItems(20)),
  nextCursor: Schema.NullOr(Schema.UUID),
  total: Count,
  pending: Count,
  active: Count,
  capacity: Count,
  terminalCapacity: Count,
});
export type TrashHistoryPage = typeof TrashHistoryPageSchema.Type;
export const TrashHistoryActionRequestSchema = Schema.Struct({
  operationId: Schema.UUID,
  action: TrashHistoryActionSchema,
});
export const TrashHistoryActionResultSchema = Schema.Struct({
  applied: Schema.Boolean,
  restored: Schema.Boolean,
});
