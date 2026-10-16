import type { LayoutMode } from '@infinite-viewer/contracts';

import {
  shortcutConflict,
  shortcutToMenuAccelerator,
  type EditableShortcutAction,
  type ShortcutBindings,
} from './shortcut-bindings';
import {
  EDITABLE_SHORTCUT_REGISTRY,
  FIXED_SHORTCUT_REGISTRY,
  fixedShortcutKeys,
  type FixedShortcutAction,
} from './shortcut-registry';

export const NATIVE_MENU_EVENT = 'native-menu://action';
export const NATIVE_MENU_SYNC_COMMAND = 'native_menu_sync';
export const NATIVE_MENU_SNAPSHOT_COMMAND = 'native_menu_snapshot';

export const NATIVE_MENU_ACTIONS = [
  'openImage',
  'openFolder',
  'find',
  'preferences',
  'diagnostics',
  'reveal',
  'copyPath',
  'trash',
  'undoTrash',
  'fit',
  'fill',
  'actual',
  'inspector',
  'help',
  'enterFocus',
  'previousImage',
  'nextImage',
  'toggleFavorite',
  'rotateClockwise',
  'rotateCounterclockwise',
  'zoomIn',
  'zoomOut',
  'slideshow',
] as const;

export type NativeMenuAction = (typeof NATIVE_MENU_ACTIONS)[number];

const NATIVE_MENU_ACTION_SET = new Set<string>(NATIVE_MENU_ACTIONS);
const ACTIONS_WITHOUT_ACCELERATOR = new Set<NativeMenuAction>(['undoTrash']);
const ACTIONS_NEEDING_SELECTION = new Set<NativeMenuAction>([
  'reveal',
  'copyPath',
  'trash',
  'enterFocus',
  'toggleFavorite',
  'rotateClockwise',
  'rotateCounterclockwise',
  'slideshow',
]);
const FILE_DIALOG_ACTIONS = new Set<NativeMenuAction>(['openImage', 'openFolder', 'find']);

export interface NativeMenuAvailabilityContext {
  readonly rootAvailable: boolean;
  readonly selectedCount: number;
  readonly layoutMode: LayoutMode;
  readonly modalOpen: boolean;
  readonly commandPaletteOpen: boolean;
  readonly shortcutHelpOpen: boolean;
}

export interface NativeMenuItemUpdate {
  readonly id: NativeMenuAction;
  readonly enabled: boolean;
  readonly accelerator: string | null;
}

export interface NativeMenuActionPayload {
  readonly action: string;
}

const EXCLUSIVE_WINDOW_MS = 80;
let lastExclusive: { action: string; atMs: number } | null = null;

function nowMs(): number {
  return typeof performance === 'undefined' ? Date.now() : performance.now();
}

export function resetExclusiveCommandForTests(): void {
  lastExclusive = null;
}

export function beginExclusiveCommand(action: string, atMs = nowMs()): boolean {
  if (
    lastExclusive !== null &&
    lastExclusive.action === action &&
    atMs - lastExclusive.atMs < EXCLUSIVE_WINDOW_MS
  ) {
    return false;
  }
  lastExclusive = { action, atMs };
  return true;
}

export function isNativeMenuAction(action: string): action is NativeMenuAction {
  return NATIVE_MENU_ACTION_SET.has(action);
}

export function nativeMenuActionEnabled(
  action: NativeMenuAction,
  context: NativeMenuAvailabilityContext,
): boolean {
  if (FILE_DIALOG_ACTIONS.has(action) && (context.modalOpen || context.commandPaletteOpen)) {
    return false;
  }
  if (ACTIONS_NEEDING_SELECTION.has(action) && (!context.rootAvailable || context.selectedCount <= 0)) {
    return false;
  }
  if (action === 'actual' || action === 'fill') return context.layoutMode === 'focus';
  if (action === 'previousImage' || action === 'nextImage') {
    return context.layoutMode === 'focus' || context.layoutMode === 'compare';
  }
  if (action === 'undoTrash') return context.layoutMode === 'focus';
  if (action === 'slideshow') return context.selectedCount > 0 && context.layoutMode !== 'compare';
  if (action === 'enterFocus') return context.selectedCount > 0 && context.layoutMode !== 'focus';
  return true;
}

function isEditableMenuAction(
  action: NativeMenuAction,
): action is Extract<NativeMenuAction, EditableShortcutAction> {
  return Object.hasOwn(EDITABLE_SHORTCUT_REGISTRY, action);
}

function isFixedMenuAction(
  action: NativeMenuAction,
): action is Extract<NativeMenuAction, FixedShortcutAction> {
  return Object.hasOwn(FIXED_SHORTCUT_REGISTRY, action);
}

function bindingForAction(
  action: NativeMenuAction,
  bindings: ShortcutBindings,
  macPlatform: boolean,
): string | null {
  if (ACTIONS_WITHOUT_ACCELERATOR.has(action)) return null;
  if (isEditableMenuAction(action)) {
    const binding = bindings[action];
    if (shortcutConflict(bindings, action, binding, macPlatform)) return null;
    return binding;
  }
  if (isFixedMenuAction(action)) {
    return fixedShortcutKeys(action, macPlatform)[0] ?? null;
  }
  return null;
}

export function nativeMenuAcceleratorForAction(
  action: NativeMenuAction,
  bindings: ShortcutBindings,
  macPlatform: boolean,
): string | null {
  const binding = bindingForAction(action, bindings, macPlatform);
  return binding ? shortcutToMenuAccelerator(binding) : null;
}

export function nativeMenuSyncPayload(
  context: NativeMenuAvailabilityContext,
  bindings: ShortcutBindings,
  macPlatform: boolean,
): ReadonlyArray<NativeMenuItemUpdate> {
  return NATIVE_MENU_ACTIONS.map((id) => ({
    id,
    enabled: nativeMenuActionEnabled(id, context),
    accelerator: nativeMenuAcceleratorForAction(id, bindings, macPlatform),
  }));
}
