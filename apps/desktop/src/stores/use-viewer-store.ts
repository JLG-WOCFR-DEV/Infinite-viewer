import type { ViewerSnapshot } from '@infinite-viewer/contracts';
import { create } from 'zustand';

interface ViewerStore {
  readonly snapshot: ViewerSnapshot | null;
  readonly publicationRevision: number;
  readonly acceptSnapshot: (snapshot: ViewerSnapshot, publicationRevision: number) => boolean;
  readonly retireSnapshot: (publicationRevision: number) => boolean;
}

export const useViewerStore = create<ViewerStore>((set, get) => ({
  snapshot: null,
  publicationRevision: 0,
  acceptSnapshot: (snapshot, publicationRevision) => {
    if (!Number.isSafeInteger(publicationRevision) || publicationRevision <= get().publicationRevision)
      return false;
    set({ snapshot, publicationRevision });
    return true;
  },
  retireSnapshot: (publicationRevision) => {
    if (!Number.isSafeInteger(publicationRevision) || publicationRevision < get().publicationRevision)
      return false;
    set({ snapshot: null, publicationRevision });
    return true;
  },
}));
