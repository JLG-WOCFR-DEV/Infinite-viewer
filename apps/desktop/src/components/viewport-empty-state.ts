import type { BrowseClassificationFilter } from '@infinite-viewer/contracts';

import { browseClassificationFilterIsActive } from '../services/library-service';

export type EmptyViewportKind = 'home' | 'empty-folder' | 'empty-sources' | 'empty-collection' | 'no-results';

export interface EmptyViewportInput {
  readonly rootId: string | null;
  readonly sourceQueryId?: string | null;
  readonly catalogTotal: number;
  readonly filteredTotal: number;
  readonly collectionId: string | null;
  readonly filter: BrowseClassificationFilter;
}

export function resolveEmptyViewportKind(input: EmptyViewportInput): EmptyViewportKind | null {
  if (input.filteredTotal > 0) return null;
  if (input.rootId === null && !input.sourceQueryId) return 'home';
  if (input.collectionId !== null) return 'empty-collection';
  if (browseClassificationFilterIsActive(input.filter) && input.catalogTotal > 0) return 'no-results';
  return input.sourceQueryId ? 'empty-sources' : 'empty-folder';
}

export function describeActiveBrowseFilter(filter: BrowseClassificationFilter): string {
  const parts: string[] = [];
  if (filter.minimumRating !== null) {
    parts.push(`${filter.minimumRating}★ ou plus`);
  }
  if (filter.favoriteOnly) parts.push('favoris');
  if (filter.label !== null) parts.push(`étiquette ${filter.label}`);
  return parts.join(' · ');
}
