export interface GridCatalogIdentitySnapshot {
  readonly total: number;
  readonly items: ReadonlyArray<{ readonly locationKey: string }>;
}

/**
 * A native grid snapshot is accepted only when it is the open library.
 * Two catalogues can share a count, so the total alone cannot prove identity.
 */
export function gridSnapshotMatchesOpenLibrary(
  snapshot: GridCatalogIdentitySnapshot,
  libraryTotal: number,
  residentLocationKeys: ReadonlyArray<string>,
): boolean {
  if (snapshot.total !== libraryTotal || snapshot.items.length !== snapshot.total) return false;
  if (residentLocationKeys.length === 0) return false;
  const resident = new Set(residentLocationKeys);
  return snapshot.items.some((item) => resident.has(item.locationKey));
}
