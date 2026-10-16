import { useEffect, useEffectEvent } from 'react';

import {
  beginExclusiveCommand,
  isNativeMenuAction,
  nativeMenuSyncPayload,
  NATIVE_MENU_EVENT,
  NATIVE_MENU_SYNC_COMMAND,
  type NativeMenuAction,
  type NativeMenuActionPayload,
  type NativeMenuAvailabilityContext,
} from '../native-menu-model';
import { isMacShortcutPlatform, type ShortcutBindings } from '../shortcut-bindings';

export interface NativeMenuHandlers {
  readonly onOpenImage: () => unknown;
  readonly onOpenFolder: () => unknown;
  readonly onFind: () => void;
  readonly onSetPreferencesOpen: (open: boolean) => void;
  readonly preferencesOpen: boolean;
  readonly onToggleDiagnosticConsole: () => void;
  readonly onRevealInFileManager: () => unknown;
  readonly onCopySelectionPath: () => unknown;
  readonly onMoveToTrash: () => unknown;
  readonly onUndoTrash: () => unknown;
  readonly onResetCamera: () => void;
  readonly onSetFocusInspect: (mode: 'fit' | 'fill' | 'actual') => void;
  readonly onToggleInspector: () => void;
  readonly onToggleShortcutHelp: () => void;
  readonly onEnterFocus: () => void;
  readonly onNavigateFocus: (delta: number) => void;
  readonly onClassificationChange: (intent: { readonly toggleFavorite: true }) => unknown;
  readonly onRotate: (direction: 'clockwise' | 'counterclockwise') => unknown;
  readonly onZoom: (direction: -1 | 1) => void;
  readonly onToggleSlideshow: () => void;
}

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

const REPEATABLE_MENU_ACTIONS = new Set<NativeMenuAction>([
  'zoomIn',
  'zoomOut',
  'previousImage',
  'nextImage',
]);

export function dispatchNativeMenuAction(action: NativeMenuAction, handlers: NativeMenuHandlers): void {
  if (!REPEATABLE_MENU_ACTIONS.has(action) && !beginExclusiveCommand(action)) return;
  switch (action) {
    case 'openImage':
      void handlers.onOpenImage();
      return;
    case 'openFolder':
      void handlers.onOpenFolder();
      return;
    case 'find':
      handlers.onFind();
      return;
    case 'preferences':
      handlers.onSetPreferencesOpen(!handlers.preferencesOpen);
      return;
    case 'diagnostics':
      handlers.onToggleDiagnosticConsole();
      return;
    case 'reveal':
      void handlers.onRevealInFileManager();
      return;
    case 'copyPath':
      void handlers.onCopySelectionPath();
      return;
    case 'trash':
      void handlers.onMoveToTrash();
      return;
    case 'undoTrash':
      void handlers.onUndoTrash();
      return;
    case 'fit':
      handlers.onResetCamera();
      return;
    case 'actual':
      handlers.onSetFocusInspect('actual');
      return;
    case 'fill':
      handlers.onSetFocusInspect('fill');
      return;
    case 'inspector':
      handlers.onToggleInspector();
      return;
    case 'help':
      handlers.onToggleShortcutHelp();
      return;
    case 'enterFocus':
      handlers.onEnterFocus();
      return;
    case 'previousImage':
      handlers.onNavigateFocus(-1);
      return;
    case 'nextImage':
      handlers.onNavigateFocus(1);
      return;
    case 'toggleFavorite':
      void handlers.onClassificationChange({ toggleFavorite: true });
      return;
    case 'rotateClockwise':
      void handlers.onRotate('clockwise');
      return;
    case 'rotateCounterclockwise':
      void handlers.onRotate('counterclockwise');
      return;
    case 'zoomIn':
      handlers.onZoom(1);
      return;
    case 'zoomOut':
      handlers.onZoom(-1);
      return;
    case 'slideshow':
      handlers.onToggleSlideshow();
  }
}

export function useNativeApplicationMenu(
  context: NativeMenuAvailabilityContext,
  bindings: ShortcutBindings,
  handlers: NativeMenuHandlers,
): void {
  const handleAction = useEffectEvent((payload: NativeMenuActionPayload) => {
    if (!isNativeMenuAction(payload.action)) return;
    dispatchNativeMenuAction(payload.action, handlers);
  });

  useEffect(() => {
    if (!hasTauriRuntime()) return undefined;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void import('@tauri-apps/api/event').then(({ listen }) => {
      if (disposed) return;
      void listen<NativeMenuActionPayload>(NATIVE_MENU_EVENT, ({ payload }) => {
        handleAction(payload);
      }).then((stopListening) => {
        if (disposed) stopListening();
        else unlisten = stopListening;
      });
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const { commandPaletteOpen, layoutMode, modalOpen, rootAvailable, selectedCount, shortcutHelpOpen } =
    context;

  useEffect(() => {
    if (!hasTauriRuntime()) return;
    const items = nativeMenuSyncPayload(
      { commandPaletteOpen, layoutMode, modalOpen, rootAvailable, selectedCount, shortcutHelpOpen },
      bindings,
      isMacShortcutPlatform(),
    );
    void import('@tauri-apps/api/core').then(({ invoke }) => {
      void invoke(NATIVE_MENU_SYNC_COMMAND, { items });
    });
  }, [bindings, commandPaletteOpen, layoutMode, modalOpen, rootAvailable, selectedCount, shortcutHelpOpen]);
}
