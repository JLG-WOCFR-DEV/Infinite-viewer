import type { LayoutMode, PhotoInspectInfo } from '@infinite-viewer/contracts';

const LAYOUT_MODE_LABELS = {
  focus: 'Photo',
  grid: 'Grille',
  compare: 'Comparer',
  canvas: 'Canvas',
} as const satisfies Record<LayoutMode, string>;

export function layoutModeLabel(layoutMode: LayoutMode): string {
  return LAYOUT_MODE_LABELS[layoutMode];
}

export function formatFileSize(bytes: number): string {
  if (bytes <= 0) return '—';
  if (bytes < 1024) return `${bytes.toLocaleString('fr-FR')} o`;
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toLocaleString('fr-FR', { maximumFractionDigits: 1 })} Ko`;
  }
  return `${(bytes / (1024 * 1024)).toLocaleString('fr-FR', { maximumFractionDigits: 1 })} Mo`;
}

export function formatTakenAt(value: string | null): string {
  if (!value) return '—';
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/u.exec(value);
  if (!match) return value;
  return `${match[3]}/${match[2]}/${match[1]} ${match[4]}:${match[5]}`;
}

export function formatModifiedAt(value: number | null): string {
  if (value === null) return '—';
  return new Date(value).toLocaleString('fr-FR', {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export function inspectField(value: string | null | undefined): string {
  return value && value.length > 0 ? value : '—';
}

export function captureMetadataRows(info: PhotoInspectInfo | null) {
  if (!info) return [];
  return [
    { label: 'Prise de vue', value: formatTakenAt(info.takenAt), testId: 'inspector-taken-at' },
    { label: 'Appareil', value: inspectField(info.camera), testId: 'inspector-camera' },
    { label: 'Objectif', value: inspectField(info.lens) },
    { label: 'Focale', value: inspectField(info.focalLength) },
    { label: 'Ouverture', value: inspectField(info.aperture) },
    { label: 'Vitesse', value: inspectField(info.shutter) },
    { label: 'ISO', value: inspectField(info.iso) },
    { label: 'Profil', value: inspectField(info.colorProfile) },
    { label: 'Fichier', value: formatFileSize(info.fileSizeBytes), testId: 'inspector-file-size' },
    { label: 'Modifié', value: formatModifiedAt(info.modifiedAtMs) },
  ].filter(({ value }) => value !== '—');
}

export function hasCaptureFields(info: PhotoInspectInfo | null): boolean {
  if (!info) return false;
  return Boolean(
    info.takenAt ||
    info.camera ||
    info.lens ||
    info.focalLength ||
    info.aperture ||
    info.shutter ||
    info.iso ||
    info.colorProfile ||
    info.fileSizeBytes > 0,
  );
}
