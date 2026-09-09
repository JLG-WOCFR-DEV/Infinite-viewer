import { formatDiagnosticLine, type DiagnosticEntry } from './diagnostic-log';
import { formatDisplayedPreviewLine, type DiagnosticDisplayedPreview } from './displayed-preview';

export type { DiagnosticDisplayedPreview } from './displayed-preview';

export interface DiagnosticViewportProbe {
  readonly sceneRevision: number;
  readonly visibleCount: number;
  readonly overscanCount: number;
  readonly candidateCount: number;
  readonly assetCount: number;
  readonly displayed: DiagnosticDisplayedPreview | null;
}

export interface DiagnosticRuntimeSnapshot {
  readonly runtime: 'tauri' | 'browser';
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
  readonly rendererReady: boolean;
  readonly rendererBackend: string;
  readonly rendererAdapter: string;
  readonly instanceCount: number;
  readonly frameIndex: number;
  readonly lastFrameCpuMs: number;
  readonly probe: DiagnosticViewportProbe | null;
}

export function formatDiagnosticReport(
  snapshot: DiagnosticRuntimeSnapshot,
  entries: ReadonlyArray<DiagnosticEntry>,
): string {
  const lines = [
    'Infinite Viewer — journal de diagnostic',
    `Horodatage ${new Date().toISOString()}`,
    `Runtime ${snapshot.runtime === 'tauri' ? 'tauri (fenêtre native)' : 'navigateur (pas de GPU ni worker)'}`,
    `Catalogue ${snapshot.libraryStatus} · ${snapshot.libraryTotal} images · sélection ${snapshot.selectedCount}`,
    snapshot.libraryError ? `Erreur bibliothèque ${snapshot.libraryError}` : 'Erreur bibliothèque aucune',
    `Scan ${snapshot.scanIssueCount} avertissement(s)`,
    `Média ${snapshot.mediaHealth}${snapshot.mediaAvailable ? '' : ' (indisponible)'} · actifs ${snapshot.mediaActiveJobs} · file ${snapshot.mediaQueuedJobs} · ok ${snapshot.mediaCompletedJobs} · échecs ${snapshot.mediaFailedJobs} · relances ${snapshot.mediaRestartCount}`,
    `Renderer ${snapshot.rendererReady ? 'prêt' : 'pas prêt'} · ${snapshot.rendererBackend} · ${snapshot.instanceCount} instances · frame ${snapshot.frameIndex} · CPU ${snapshot.lastFrameCpuMs.toFixed(2)} ms`,
    `Adaptateur ${snapshot.rendererAdapter || '(inconnu)'}`,
    snapshot.probe
      ? `Visibilité scène ${snapshot.probe.sceneRevision} · visibles ${snapshot.probe.visibleCount} · overscan ${snapshot.probe.overscanCount} · candidats preview ${snapshot.probe.candidateCount} · assets fenêtre ${snapshot.probe.assetCount}`
      : 'Visibilité (pas encore sondée)',
    formatDisplayedPreviewLine(snapshot.probe?.displayed),
    '---',
    ...entries.map((entry) => formatDiagnosticLine(entry)),
  ];
  return `${lines.join('\n')}\n`;
}

export function diagnosticReportFileName(atMs = Date.now()): string {
  return `infinite-viewer-diagnostic-${atMs}.txt`;
}
