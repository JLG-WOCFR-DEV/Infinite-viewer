export interface LibraryScanSummary {
  readonly discoveredCount: number;
  readonly skippedCount: number;
  readonly removedLocationCount: number;
  readonly recoveredFromScanId: string | null;
}

function formatCount(count: number, singular: string, plural: string): string {
  return `${count.toLocaleString('fr-FR')} ${count === 1 ? singular : plural}`;
}

export function formatScanSummary(summary: LibraryScanSummary): string {
  const parts = [formatCount(summary.discoveredCount, 'indexée', 'indexées')];
  if (summary.skippedCount > 0) {
    parts.push(formatCount(summary.skippedCount, 'ignorée', 'ignorées'));
  }
  if (summary.removedLocationCount > 0) {
    parts.push(formatCount(summary.removedLocationCount, 'disparue', 'disparues'));
  }
  if (summary.recoveredFromScanId !== null) {
    parts.push('reprise');
  }
  return parts.join(' · ');
}
