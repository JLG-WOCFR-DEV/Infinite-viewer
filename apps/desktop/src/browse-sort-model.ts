import { DEFAULT_BROWSE_SORT, type BrowseSort, type BrowseSortField } from '@infinite-viewer/contracts';

export const BROWSE_SORT_FIELDS = [
  'name',
  'modified',
  'captured',
  'size',
  'rating',
] as const satisfies ReadonlyArray<BrowseSortField>;

export const BROWSE_SORT_FIELD_LABELS: Readonly<Record<BrowseSortField, string>> = {
  name: 'Nom',
  modified: 'Date fichier',
  captured: 'Prise de vue',
  size: 'Taille',
  rating: 'Note',
};

export function defaultBrowseSortDirection(field: BrowseSortField): BrowseSort['direction'] {
  return field === 'name' ? 'asc' : 'desc';
}

export function nextBrowseSort(current: BrowseSort, field: BrowseSortField): BrowseSort {
  if (current.field === field) {
    return { field, direction: current.direction === 'asc' ? 'desc' : 'asc' };
  }
  return { field, direction: defaultBrowseSortDirection(field) };
}

function isBrowseSortField(value: unknown): value is BrowseSortField {
  return (
    value === 'name' || value === 'modified' || value === 'captured' || value === 'size' || value === 'rating'
  );
}

export function parseBrowseSort(value: unknown): BrowseSort {
  if (!value || typeof value !== 'object') return DEFAULT_BROWSE_SORT;
  const field = Reflect.get(value, 'field');
  const direction = Reflect.get(value, 'direction');
  if (!isBrowseSortField(field) || (direction !== 'asc' && direction !== 'desc')) {
    return DEFAULT_BROWSE_SORT;
  }
  return { field, direction };
}

export function parseBrowseSortByRoot(value: unknown): Readonly<Record<string, BrowseSort>> {
  if (!value || typeof value !== 'object') return {};
  const parsed: Record<string, BrowseSort> = {};
  for (const rootId of Reflect.ownKeys(value)) {
    if (typeof rootId !== 'string' || rootId.length === 0 || rootId.length > 80) continue;
    parsed[rootId] = parseBrowseSort(Reflect.get(value, rootId));
    if (Object.keys(parsed).length >= 64) break;
  }
  return parsed;
}

export function browseSortForRoot(
  sorts: Readonly<Record<string, BrowseSort>>,
  rootId: string | null,
): BrowseSort {
  if (!rootId) return DEFAULT_BROWSE_SORT;
  return sorts[rootId] ?? DEFAULT_BROWSE_SORT;
}
