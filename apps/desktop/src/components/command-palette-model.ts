import type { BrowseAsset, LayoutMode } from '@infinite-viewer/contracts';
import type { ReactNode } from 'react';

import { shortcutDisplayLabel, type ShortcutBindings } from '../shortcut-bindings';

export interface PaletteCommand {
  readonly id: string;
  readonly label: string;
  readonly group: string;
  readonly meta: string;
  readonly icon: ReactNode;
  readonly disabled?: boolean;
  readonly run: () => void;
}

export interface PaletteListItem {
  readonly id: string;
  readonly label: string;
  readonly group: string;
  readonly disabled: boolean;
  readonly command?: PaletteCommand;
  readonly asset?: BrowseAsset;
}

export interface PaletteGroup {
  readonly [key: string]: unknown;
  readonly value: string;
  readonly items: ReadonlyArray<PaletteListItem>;
}

export interface PaletteSuggestionContext {
  readonly rootAvailable: boolean;
  readonly layoutMode: LayoutMode;
}

export const PALETTE_ADVANCED_GROUP = 'Avancé';

export const PALETTE_GROUP_ORDER = [
  'Suggestions',
  'Bibliothèque',
  'Disposition',
  'Sélection',
  'Viewport',
  'Géométrie',
  'Interface',
  PALETTE_ADVANCED_GROUP,
  'Images',
] as const;

const HOME_SUGGESTION_IDS = ['open-image', 'open-folder', 'open-samples', 'theme'] as const;
const MAX_IDLE_SUGGESTIONS = 4;

export function suggestPaletteCommandIds(context: PaletteSuggestionContext): ReadonlyArray<string> {
  if (!context.rootAvailable) return HOME_SUGGESTION_IDS;
  return [
    context.layoutMode === 'focus' ? 'leave-focus' : 'focus',
    context.layoutMode === 'compare' ? 'leave-compare' : 'compare',
    'open-folder',
    context.layoutMode === 'canvas' ? 'grid' : 'canvas',
  ];
}

export function isPaletteCommandAvailable(
  id: string,
  context: {
    readonly selectedCount: number;
    readonly rootAvailable: boolean;
    readonly renameActive: boolean;
    readonly layoutMode: LayoutMode;
  },
): boolean {
  if (context.renameActive && (id === 'open-image' || id === 'open-folder' || id === 'open-samples')) {
    return false;
  }
  if (id === 'focus') return context.selectedCount > 0;
  if (id === 'rotate-clockwise' || id === 'rotate-counterclockwise') return context.selectedCount > 0;
  if (id === 'crop-original' || id === 'crop-square') return context.selectedCount > 0;
  if (id === 'rename-selection') return context.rootAvailable && context.selectedCount > 0;
  if (id === 'compare') return context.selectedCount >= 2 && context.selectedCount <= 6;
  if (id === 'select-all') return context.layoutMode !== 'compare';
  if (id === 'focus-actual-size') return context.layoutMode === 'focus';
  if (
    id === 'reveal-in-file-manager' ||
    id === 'copy-selection-path' ||
    id === 'open-default' ||
    id === 'open-with' ||
    id === 'move-to-trash'
  ) {
    return context.selectedCount > 0;
  }
  if (id === 'slideshow') return context.selectedCount > 0 && context.layoutMode !== 'compare';
  return true;
}

export function filterPaletteCommands(
  commands: ReadonlyArray<PaletteCommand>,
  query: string,
): ReadonlyArray<PaletteCommand> {
  const normalizedQuery = query.trim().toLocaleLowerCase('fr');
  if (!normalizedQuery) return commands;
  return commands.filter((command) =>
    `${command.label} ${command.group}`.toLocaleLowerCase('fr').includes(normalizedQuery),
  );
}

export function visiblePaletteCommands(
  commands: ReadonlyArray<PaletteCommand>,
  query: string,
  context: PaletteSuggestionContext,
): ReadonlyArray<PaletteCommand> {
  if (query.trim().length > 0) return filterPaletteCommands(commands, query);
  const suggested = new Set(suggestPaletteCommandIds(context));
  return commands.filter((command) => suggested.has(command.id)).slice(0, MAX_IDLE_SUGGESTIONS);
}

export function paletteShortcutMeta(id: string, bindings: ShortcutBindings, macPlatform: boolean): string {
  switch (id) {
    case 'focus':
      return shortcutDisplayLabel(bindings.enterFocus, macPlatform);
    case 'leave-focus':
      return shortcutDisplayLabel('escape', macPlatform);
    case 'compare':
    case 'leave-compare':
      return shortcutDisplayLabel('c', macPlatform);
    case 'rotate-clockwise':
      return shortcutDisplayLabel(bindings.rotateClockwise, macPlatform);
    case 'rotate-counterclockwise':
      return shortcutDisplayLabel(bindings.rotateCounterclockwise, macPlatform);
    case 'select-all':
      return shortcutDisplayLabel('primary+a', macPlatform);
    case 'reset-camera':
      return shortcutDisplayLabel('primary+0', macPlatform);
    case 'focus-actual-size':
      return shortcutDisplayLabel('primary+1', macPlatform);
    case 'diagnostic-console':
      return shortcutDisplayLabel('primary+alt+j', macPlatform);
    case 'toggle-fullscreen':
      return macPlatform ? '⌃⌘F' : 'F11';
    case 'reveal-in-file-manager':
      return shortcutDisplayLabel('primary+alt+r', macPlatform);
    case 'copy-selection-path':
      return shortcutDisplayLabel('primary+alt+c', macPlatform);
    case 'move-to-trash':
      return shortcutDisplayLabel('primary+backspace', macPlatform);
    case 'undo-trash':
      return shortcutDisplayLabel('primary+z', macPlatform);
    case 'inspector':
      return shortcutDisplayLabel('i', macPlatform);
    case 'slideshow':
      return shortcutDisplayLabel('s', macPlatform);
    case 'shortcut-help':
      return '?';
    default:
      return '';
  }
}

export function commandToListItem(command: PaletteCommand): PaletteListItem {
  return {
    id: `command:${command.id}`,
    label: command.label,
    group: command.group,
    disabled: command.disabled === true,
    command,
  };
}

export function assetToListItem(asset: BrowseAsset): PaletteListItem {
  return {
    id: `asset:${asset.locationKey}`,
    label: asset.fileName,
    group: 'Images',
    disabled: false,
    asset,
  };
}

export function groupPaletteItems(items: ReadonlyArray<PaletteListItem>): ReadonlyArray<PaletteGroup> {
  const grouped = new Map<string, PaletteListItem[]>();
  for (const item of items) {
    const existing = grouped.get(item.group);
    if (existing) existing.push(item);
    else grouped.set(item.group, [item]);
  }
  return PALETTE_GROUP_ORDER.flatMap((value) => {
    const itemsForGroup = grouped.get(value);
    return itemsForGroup ? [{ value, items: itemsForGroup }] : [];
  });
}
