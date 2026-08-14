import { create } from 'zustand';

import {
  appendDiagnosticEntry,
  countDiagnosticLevels,
  type DiagnosticEntry,
  type DiagnosticLevel,
} from '../diagnostics/diagnostic-log';

interface DiagnosticLogState {
  readonly entries: ReadonlyArray<DiagnosticEntry>;
  readonly nextId: number;
  readonly record: (level: DiagnosticLevel, source: string, message: string, atMs?: number) => void;
  readonly clear: () => void;
}

export const useDiagnosticLogStore = create<DiagnosticLogState>((set) => ({
  entries: [],
  nextId: 1,
  record: (level, source, message, atMs = Date.now()) =>
    set((state) => {
      const next = appendDiagnosticEntry(state.entries, { atMs, level, source, message }, state.nextId);
      return next;
    }),
  clear: () => set({ entries: [] }),
}));

export function recordDiagnostic(level: DiagnosticLevel, source: string, message: string): void {
  useDiagnosticLogStore.getState().record(level, source, message);
}

export function diagnosticLevelCounts(entries: ReadonlyArray<DiagnosticEntry>): {
  readonly errors: number;
  readonly warnings: number;
} {
  return countDiagnosticLevels(entries);
}