import type { RenameOperationReportEntry, RenamePreviewEntry } from '@infinite-viewer/contracts';
import { Effect, Either } from 'effect';

export type RenamePanelEntry = RenamePreviewEntry & { readonly sourceLabel?: string };
export type RenamePanelReportEntry = RenameOperationReportEntry & { readonly sourceLabel?: string };

export interface RenamePanelHistory {
  readonly operationId: string;
  readonly revision: string;
  readonly entryCount: number;
  readonly availableAction: 'undo' | 'resume' | 'reviewRoot' | 'reviewSourceQuery';
}

export interface RenamePanelReceipt {
  readonly operationId: string;
  readonly completedCount: number;
  readonly refresh: () => Promise<void>;
}

/** Display data and opaque actions. Native owner IDs and capabilities stay in the driver. */
export interface RenamePanelPreview {
  readonly operationId: string;
  readonly entryCount: number;
  readonly entries: ReadonlyArray<RenamePanelEntry>;
  readonly execute: Effect.Effect<RenamePanelReceipt, unknown>;
  readonly undo: Effect.Effect<RenamePanelPreview, unknown>;
}

export interface RenamePanelResumeReceipt {
  readonly state: 'completed' | 'rolledBack' | 'cancelled' | 'needsAttention';
  readonly refresh: () => Promise<void>;
}

export interface RenamePanelReport {
  readonly entryCount: number;
  readonly attentionRequired: boolean;
  readonly entries: ReadonlyArray<RenamePanelReportEntry>;
}

export interface RenamePanelDriver {
  readonly contextKey: string;
  readonly selectionCount: number;
  readonly refreshHint: string;
  readonly isCurrent: () => boolean;
  readonly preview: (template: string) => Effect.Effect<RenamePanelPreview, unknown>;
  readonly undo: (operationId: string, entryCount: number) => Effect.Effect<RenamePanelPreview, unknown>;
  readonly report: (operationId: string) => Effect.Effect<RenamePanelReport | null, unknown>;
  readonly prepareResume: (history: RenamePanelHistory) => Effect.Effect<string, unknown>;
  readonly resume: (
    history: RenamePanelHistory,
    token: string,
  ) => Effect.Effect<RenamePanelResumeReceipt, unknown>;
  readonly invalidateResume: (operationId: string) => Promise<void>;
  readonly executionLost: () => Promise<void>;
  readonly retryableExecution: (cause: unknown) => boolean;
  readonly retryableResume: (cause: unknown) => boolean;
  readonly invalidatingResume: (cause: unknown) => boolean;
}

export async function runRenamePanelEffect<A>(effect: Effect.Effect<A, unknown>): Promise<A> {
  const outcome = await Effect.runPromise(Effect.either(effect));
  if (Either.isLeft(outcome)) throw outcome.left;
  return outcome.right;
}
