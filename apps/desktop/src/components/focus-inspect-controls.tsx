import { IconButton } from '@infinite-viewer/ui';
import * as stylex from '@stylexjs/stylex';
import { Maximize, Scan, Scaling, Eye, EyeOff, Grid2X2, Pipette } from 'lucide-react';

import { editableShortcutDisplayLabel, isMacShortcutPlatform } from '../shortcut-bindings';
import { useUiStore, type FocusInspect } from '../stores/use-ui-store';

interface FocusInspectControlsProps {
  readonly inspect: FocusInspect;
  readonly onFit: () => void;
  readonly onActualSize: () => void;
  readonly onFill: () => void;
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

export function FocusInspectControls({ inspect, onFit, onFill, onActualSize }: FocusInspectControlsProps) {
  const bindings = useUiStore((state) => state.shortcutBindings);
  const imageOnly = useUiStore((state) => state.photoZen || state.inspectImmersive);
  const togglePhotoZen = useUiStore((state) => state.togglePhotoZen);
  const pixelGrid = useUiStore((state) => state.pixelGrid);
  const colorPicker = useUiStore((state) => state.colorPicker);
  const togglePixelGrid = useUiStore((state) => state.togglePixelGrid);
  const toggleColorPicker = useUiStore((state) => state.toggleColorPicker);
  const macPlatform = isMacShortcutPlatform();
  const fitShortcut = editableShortcutDisplayLabel(bindings, 'fit', macPlatform);
  const fillShortcut = editableShortcutDisplayLabel(bindings, 'fill', macPlatform);
  const actualShortcut = editableShortcutDisplayLabel(bindings, 'actual', macPlatform);
  const toggleShortcut = editableShortcutDisplayLabel(bindings, 'toggleInspect', macPlatform);
  return (
    <fieldset {...stylex.props(styles.root)} aria-label="Inspection de l’image">
      <IconButton
        data-testid="focus-fit"
        label={`Ajuster (${fitShortcut}, ${toggleShortcut} bascule)`}
        icon={<Scan size={16} strokeWidth={1.7} />}
        active={inspect === 'fit'}
        onClick={onFit}
      />
      <IconButton
        data-testid="focus-fill"
        label={`Remplir (${fillShortcut})`}
        icon={<Maximize size={16} strokeWidth={1.7} />}
        active={inspect === 'fill'}
        onClick={onFill}
      />
      <IconButton
        data-testid="focus-actual-size"
        label={`100 % (${actualShortcut}, ${toggleShortcut} bascule)`}
        icon={<Scaling size={16} strokeWidth={1.7} />}
        active={inspect === 'actual'}
        onClick={onActualSize}
      />
      <IconButton
        data-testid="focus-image-only"
        label={`${imageOnly ? 'Restaurer l’interface' : 'Image seule'} (${editableShortcutDisplayLabel(bindings, 'photoZen', macPlatform)})`}
        icon={imageOnly ? <Eye size={16} strokeWidth={1.7} /> : <EyeOff size={16} strokeWidth={1.7} />}
        active={imageOnly}
        onClick={togglePhotoZen}
      />
      <IconButton
        data-testid="focus-pixel-grid"
        label={`Grille des pixels affichés · zoom ≥ 8× (${editableShortcutDisplayLabel(bindings, 'pixelGrid', macPlatform)})`}
        icon={<Grid2X2 size={16} strokeWidth={1.7} />}
        active={pixelGrid}
        onClick={togglePixelGrid}
      />
      <IconButton
        data-testid="focus-color-picker"
        label={`Pipette HEX / RGB · cliquer sur l’image (${editableShortcutDisplayLabel(bindings, 'colorPicker', macPlatform)})`}
        icon={<Pipette size={16} strokeWidth={1.7} />}
        active={colorPicker}
        onClick={toggleColorPicker}
      />
    </fieldset>
  );
}
