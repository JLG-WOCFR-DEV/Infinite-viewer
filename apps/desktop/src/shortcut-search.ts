import type { LayoutMode } from '@infinite-viewer/contracts';

import { shortcutDisplayLabel } from './shortcut-bindings';
import {
  EDITABLE_SHORTCUT_ACTIONS,
  EDITABLE_SHORTCUT_REGISTRY,
  type ShortcutBindings,
} from './shortcut-registry';

function searchText(value: string): string {
  return value.normalize('NFD').replace(/\p{M}/gu, '').toLocaleLowerCase('fr');
}

export function searchShortcutActions(query: string, bindings: ShortcutBindings, macPlatform: boolean) {
  const terms = searchText(query.trim()).split(/\s+/u).filter(Boolean);
  return EDITABLE_SHORTCUT_ACTIONS.filter((action) => {
    const definition = EDITABLE_SHORTCUT_REGISTRY[action];
    const text = searchText(
      `${definition.label} ${definition.hint} ${shortcutDisplayLabel(bindings[action], macPlatform)}`,
    );
    return terms.every((term) => text.includes(term));
  });
}

/** Keep the help aligned with the actual handlers, including Photo-only inspection commands. */
export function shortcutAvailableInLayout(action: string, layout: LayoutMode): boolean {
  switch (action) {
    case 'actual':
    case 'toggleInspect':
    case 'fill':
    case 'photoZen':
    case 'filmstrip':
    case 'pixelGrid':
    case 'colorPicker':
    case 'background':
    case 'panUp':
    case 'panDown':
    case 'panLeft':
    case 'panRight':
    case 'undoTrash':
      return layout === 'focus';
    case 'previousImage':
    case 'nextImage':
    case 'firstImage':
    case 'lastImage':
      return layout === 'focus' || layout === 'compare';
    case 'undoCanvas':
    case 'redoCanvas':
      return layout === 'canvas';
    case 'enterFocus':
      return layout !== 'focus' && layout !== 'compare';
    case 'selectAll':
      return layout !== 'compare';
    default:
      return true;
  }
}
