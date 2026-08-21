import { create } from 'zustand';

import type { DiagnosticViewportProbe } from '../diagnostics/diagnostic-report';
import {
  appendDiagnosticEntry,
  countDiagnosticLevels,
  type DiagnosticEntry,
  type DiagnosticLevel,
} from '../diagnostics/diagnostic-log';

interface DiagnosticLogState {
  readonly entries: ReadonlyArray<DiagnosticEntry>;
  readonly nextId: number;
  readonly probe: DiagnosticViewportProbe | null;
  readonly record: (level: DiagnosticLevel, source: string, message: string, atMs?: number) => void;
  readonly setProbe: (probe: DiagnosticViewportProbe) => void;
  readonly clear: () => void;
}

export const useDiagnosticLogStore = create<DiagnosticLogState>((set) => ({
  entries: [],
  nextId: 1,
  probe: null,
  record: (level, source, message, atMs = Date.now()) =>
    set((state) => {
      const next = appendDiagnosticEntry(state.entries, { atMs, level, source, message }, state.nextId);
      return next;
    }),
  setProbe: (probe) => set({ probe }),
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
