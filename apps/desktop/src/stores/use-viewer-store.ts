import type { ViewerSnapshot } from '@infinite-viewer/contracts';
import { create } from 'zustand';

interface ViewerStore {
  readonly snapshot: ViewerSnapshot | null;
  readonly setSnapshot: (snapshot: ViewerSnapshot | null) => void;
}

export const useViewerStore = create<ViewerStore>((set) => ({
  snapshot: null,
  setSnapshot: (snapshot) => set({ snapshot }),
}));
