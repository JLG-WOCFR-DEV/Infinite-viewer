import type { ReactNode } from 'react';

export interface PaletteCommand {
  readonly id: string;
  readonly label: string;
  readonly group: string;
  readonly meta: string;
  readonly icon: ReactNode;
  readonly disabled?: boolean;
  readonly run: () => void;
}
