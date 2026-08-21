import type { AssetLabel } from '@infinite-viewer/contracts';

export const ASSET_LABELS: ReadonlyArray<{ readonly value: AssetLabel; readonly label: string }> = [
  { value: 'yellow', label: 'Jaune' },
  { value: 'red', label: 'Rouge' },
  { value: 'blue', label: 'Bleu' },
  { value: 'green', label: 'Vert' },
];
