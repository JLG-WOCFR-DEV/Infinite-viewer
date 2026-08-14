import { formatDiagnosticLine, type DiagnosticEntry } from './diagnostic-log';

export interface DiagnosticRuntimeSnapshot {
  readonly libraryStatus: string;
  readonly libraryTotal: number;
  readonly libraryError: string | null;
  readonly scanIssueCount: number;
  readonly selectedCount: number;
  readonly mediaHealth: string;
  readonly mediaAvailable: boolean;
  readonly mediaActiveJobs: number;
  readonly mediaQueuedJobs: number;
  readonly mediaCompletedJobs: number;
  readonly mediaFailedJobs: number;
  readonly mediaRestartCount: number;
  readonly rendererBackend: string;
  readonly rendererAdapter: string;
  readonly instanceCount: number;
  readonly lastFrameCpuMs: number;
}

export function formatDiagnosticReport(
  snapshot: DiagnosticRuntimeSnapshot,
  entries: ReadonlyArray<DiagnosticEntry>,
): string {
  const lines = [
    'Infinite Viewer — journal de diagnostic',
    `Horodatage ${new Date().toISOString()}`,
    `Catalogue ${snapshot.libraryStatus} · ${snapshot.libraryTotal} images · sélection ${snapshot.selectedCount}`,
    snapshot.libraryError ? `Erreur bibliothèque ${snapshot.libraryError}` : 'Erreur bibliothèque aucune',
    `Scan ${snapshot.scanIssueCount} avertissement(s)`,
    `Média ${snapshot.mediaHealth}${snapshot.mediaAvailable ? '' : ' (indisponible)'} · actifs ${snapshot.mediaActiveJobs} · file ${snapshot.mediaQueuedJobs} · ok ${snapshot.mediaCompletedJobs} · échecs ${snapshot.mediaFailedJobs} · relances ${snapshot.mediaRestartCount}`,
    `Renderer ${snapshot.rendererBackend} · ${snapshot.instanceCount} instances · CPU ${snapshot.lastFrameCpuMs.toFixed(2)} ms`,
    `Adaptateur ${snapshot.rendererAdapter || '(inconnu)'}`,
    '---',
    ...entries.map((entry) => formatDiagnosticLine(entry)),
  ];
  return `${lines.join('\n')}\n`;
}