import { IconButton } from '@infinite-viewer/ui';
import * as stylex from '@stylexjs/stylex';
import { Scan, Scaling } from 'lucide-react';

import type { FocusInspect } from '../stores/use-ui-store';

interface FocusInspectControlsProps {
  readonly inspect: FocusInspect;
  readonly onFit: () => void;
  readonly onActualSize: () => void;
}

const styles = stylex.create({
  root: {
    display: 'flex',
    alignItems: 'center',
    gap: 2,
    minInlineSize: 0,
    margin: 0,
    padding: 0,
    borderWidth: 0,
    borderStyle: 'none',
  },
});

export function FocusInspectControls({ inspect, onFit, onActualSize }: FocusInspectControlsProps) {
  return (
    <fieldset {...stylex.props(styles.root)} aria-label="Inspection de l’image">
      <IconButton
        data-testid="focus-fit"
        label="Ajuster"
        icon={<Scan size={16} strokeWidth={1.7} />}
        active={inspect === 'fit'}
        onClick={onFit}
      />
      <IconButton
        data-testid="focus-actual-size"
        label="100 %"
        icon={<Scaling size={16} strokeWidth={1.7} />}
        active={inspect === 'actual'}
        onClick={onActualSize}
      />
    </fieldset>
  );
}
