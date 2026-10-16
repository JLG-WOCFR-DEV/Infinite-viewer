import {
  EDITABLE_SHORTCUT_ACTIONS,
  EDITABLE_SHORTCUT_REGISTRY,
  FIXED_SHORTCUT_ACTIONS,
  FIXED_SHORTCUT_REGISTRY,
  fixedShortcutKeys,
} from '../shortcut-registry';
import { shortcutConflict, shortcutDisplayLabel, type ShortcutBindings } from '../shortcut-bindings';
import type { LayoutMode } from '@infinite-viewer/contracts';
import { shortcutAvailableInLayout } from '../shortcut-search';

export interface ShortcutHelpRow {
  readonly id: string;
  readonly label: string;
  readonly keys: string;
}

export interface ShortcutHelpGroup {
  readonly id: string;
  readonly title: string;
  readonly rows: ReadonlyArray<ShortcutHelpRow>;
}

export function isShortcutHelpEvent(
  event: Pick<KeyboardEvent, 'altKey' | 'ctrlKey' | 'key' | 'metaKey'>,
): boolean {
  return event.key === '?' && !event.altKey && !event.ctrlKey && !event.metaKey;
}

function row(id: string, label: string, keys: string): ShortcutHelpRow {
  return { id, label, keys };
}

export function shortcutHelpGroups(
  bindings: ShortcutBindings,
  macPlatform: boolean,
  layoutMode?: LayoutMode,
): ReadonlyArray<ShortcutHelpGroup> {
  const result: ShortcutHelpGroup[] = [
    { id: 'navigation', title: 'Navigation', rows: [] },
    { id: 'display', title: 'Affichage', rows: [] },
    { id: 'file', title: 'Fichier', rows: [] },
    { id: 'interface', title: 'Interface', rows: [] },
  ];
  const rowsBySection = new Map(result.map((group) => [group.id, [] as ShortcutHelpRow[]]));
  for (const action of EDITABLE_SHORTCUT_ACTIONS) {
    if (layoutMode && !shortcutAvailableInLayout(action, layoutMode)) continue;
    const definition = EDITABLE_SHORTCUT_REGISTRY[action];
    const binding = bindings[action];
    const conflict = shortcutConflict(bindings, action, binding, macPlatform);
    const keys = conflict
      ? 'À corriger dans les préférences'
      : [...new Set([binding, ...definition.aliases])]
          .map((key) => shortcutDisplayLabel(key, macPlatform))
          .join(' / ');
    rowsBySection.get(definition.helpSection)?.push(row(definition.helpId, definition.label, keys));
  }
  for (const action of FIXED_SHORTCUT_ACTIONS) {
    if (layoutMode && !shortcutAvailableInLayout(action, layoutMode)) continue;
    const definition = FIXED_SHORTCUT_REGISTRY[action];
    if (action === 'preview' && layoutMode === 'focus') {
      rowsBySection.get('navigation')?.push(row('playback', 'Lecture / pause · image animée', 'Espace'));
      continue;
    }
    const key = fixedShortcutKeys(action, macPlatform)[0];
    if (key)
      rowsBySection
        .get(definition.helpSection)
        ?.push(row(definition.helpId, definition.label, shortcutDisplayLabel(key, macPlatform)));
  }
  rowsBySection
    .get('file')
    ?.push(
      row('rating', 'Note — 0 efface la note', '0–5'),
      row('labels', 'Couleur — rouge, jaune, vert, bleu', '6 / 7 / 8 / 9'),
    );
  return result.map((group) => ({ ...group, rows: rowsBySection.get(group.id) ?? [] }));
}
