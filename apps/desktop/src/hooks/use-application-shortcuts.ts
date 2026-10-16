import type { GridDirection, LayoutMode, RotationDirection } from '@infinite-viewer/contracts';
import { useEffect, useEffectEvent } from 'react';

import {
  classificationShortcutFromKey,
  eventBlocksApplicationShortcut,
  eventBlocksEditableShortcut,
  targetIsViewport,
} from '../keyboard-shortcuts';
import { beginExclusiveCommand } from '../native-menu-model';
import {
  editableShortcutMatches,
  fixedShortcutMatches,
  shortcutFromKeyboardEvent,
  shortcutMatches,
  systemShortcutLabel,
  type ShortcutBindings,
} from '../shortcut-bindings';
import type { ClassificationIntent } from './use-asset-classification-editor';

type ShortcutActionResult = void | Promise<unknown>;

interface UseApplicationShortcutsOptions {
  readonly enabled?: boolean;
  readonly commandPaletteOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly cropDraftActive: boolean;
  readonly layoutMode: LayoutMode;
  readonly focusSession: 'none' | 'preview' | 'persistent';
  readonly focusInspect: 'fit' | 'fill' | 'actual';
  readonly photoZen: boolean;
  readonly colorPicker: boolean;
  readonly renameActive: boolean;
  readonly selectedLocationKey: string | null;
  readonly selectedAssetCount: number;
  readonly shortcutBindings: ShortcutBindings;
  readonly onOpenImage: () => ShortcutActionResult;
  readonly onOpenFolder: () => ShortcutActionResult;
  readonly onFind: () => void;
  readonly onSetCommandPaletteOpen: (open: boolean) => void;
  readonly onSetPreferencesOpen: (open: boolean) => void;
  readonly onToggleDiagnosticConsole: () => void;
  readonly onDiscardCrop: () => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onEnterPreview: () => void;
  readonly onExitFocus: () => void;
  readonly onSetFocusInspect: (mode: 'fit' | 'fill' | 'actual') => void;
  readonly onPan: (direction: 'up' | 'down' | 'left' | 'right') => void;
  readonly onOpenRename: () => void;
  readonly onStartCrop: () => void;
  readonly onTogglePhotoZen: () => void;
  readonly onTogglePixelGrid: () => void;
  readonly onToggleColorPicker: () => void;
  readonly onToggleFilmstrip: () => void;
  readonly onCyclePhotoBackground: () => void;
  readonly onApplyCrop: () => ShortcutActionResult;
  readonly onRotate: (direction: RotationDirection) => ShortcutActionResult;
  readonly onClassificationChange: (intent: ClassificationIntent) => ShortcutActionResult;
  readonly onSelectAll: () => void;
  readonly onNavigateFocus: (delta: number) => void;
  readonly onNavigateFocusBoundary: (boundary: 'first' | 'last') => void;
  readonly onMoveSelection: (delta: number, extend: boolean) => void;
  readonly onMoveSelectionToBoundary: (boundary: 'first' | 'last', extend: boolean) => void;
  readonly onNavigateGrid: (direction: GridDirection, extend: boolean) => void;
  readonly onRevealSelection: () => void;
  readonly onZoom: (direction: -1 | 1) => void;
  /** ⌘0: Ajuster in Photo, default density in Grid, home view elsewhere. */
  readonly onResetCamera: () => void;
  readonly onUndoCanvas: () => void;
  readonly onRedoCanvas: () => void;
  readonly onToggleNativeFullscreen: () => ShortcutActionResult;
  readonly onRevealInFileManager: () => ShortcutActionResult;
  readonly onCopySelectionPath: () => ShortcutActionResult;
  readonly onMoveToTrash: () => ShortcutActionResult;
  readonly onUndoTrash: () => ShortcutActionResult;
  readonly onToggleInspector: () => void;
  readonly slideshowPlaying: boolean;
  readonly onToggleSlideshow: () => void;
  readonly shortcutHelpOpen: boolean;
  readonly onToggleShortcutHelp: () => void;
}

export function useApplicationShortcuts({
  enabled = true,
  commandPaletteOpen,
  preferencesOpen,
  cropDraftActive,
  layoutMode,
  focusSession,
  focusInspect,
  photoZen,
  colorPicker,
  renameActive,
  selectedLocationKey,
  selectedAssetCount,
  shortcutBindings,
  onOpenImage,
  onOpenFolder,
  onFind,
  onSetCommandPaletteOpen,
  onSetPreferencesOpen,
  onToggleDiagnosticConsole,
  onDiscardCrop,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onEnterPreview,
  onExitFocus,
  onSetFocusInspect,
  onPan,
  onOpenRename,
  onStartCrop,
  onTogglePhotoZen,
  onTogglePixelGrid,
  onToggleColorPicker,
  onToggleFilmstrip,
  onCyclePhotoBackground,
  onApplyCrop,
  onRotate,
  onClassificationChange,
  onSelectAll,
  onNavigateFocus,
  onNavigateFocusBoundary,
  onMoveSelection,
  onMoveSelectionToBoundary,
  onNavigateGrid,
  onRevealSelection,
  onZoom,
  onResetCamera,
  onUndoCanvas,
  onRedoCanvas,
  onToggleNativeFullscreen,
  onRevealInFileManager,
  onCopySelectionPath,
  onMoveToTrash,
  onUndoTrash,
  onToggleInspector,
  slideshowPlaying,
  onToggleSlideshow,
  shortcutHelpOpen,
  onToggleShortcutHelp,
}: UseApplicationShortcutsOptions) {
  const handleKeyDown = useEffectEvent((event: KeyboardEvent) => {
    if (!enabled || event.defaultPrevented || event.isComposing) return;
    const inputShortcut = shortcutFromKeyboardEvent(event);
    if (!inputShortcut || systemShortcutLabel(inputShortcut)) return;
    // Base UI owns keyboard input while a menu is open, including its initial focus handoff.
    if (document.querySelector('[role="menu"][data-open]')) return;

    if (fixedShortcutMatches(event, 'preferences')) {
      event.preventDefault();
      if (beginExclusiveCommand('preferences')) onSetPreferencesOpen(!preferencesOpen);
      return;
    }
    if (preferencesOpen || renameActive) return;

    if (!commandPaletteOpen && !shortcutHelpOpen) {
      if (fixedShortcutMatches(event, 'openImage')) {
        event.preventDefault();
        if (beginExclusiveCommand('openImage')) void onOpenImage();
        return;
      }
      if (fixedShortcutMatches(event, 'openFolder')) {
        event.preventDefault();
        if (beginExclusiveCommand('openFolder')) void onOpenFolder();
        return;
      }
      if (fixedShortcutMatches(event, 'find')) {
        event.preventDefault();
        if (beginExclusiveCommand('find')) onFind();
        return;
      }
    }

    const modifier = event.metaKey || event.ctrlKey;
    if (fixedShortcutMatches(event, 'palette')) {
      event.preventDefault();
      onSetCommandPaletteOpen(!commandPaletteOpen);
      return;
    }
    if (fixedShortcutMatches(event, 'diagnostics')) {
      event.preventDefault();
      if (beginExclusiveCommand('diagnostics')) onToggleDiagnosticConsole();
      return;
    }
    if (commandPaletteOpen) return;
    // Editors own Escape. Chrome buttons do not: Focus/Compare still dismiss.
    if (fixedShortcutMatches(event, 'close')) {
      if (eventBlocksEditableShortcut(event)) return;
      if (cropDraftActive) {
        event.preventDefault();
        onDiscardCrop();
        return;
      }
      if (shortcutHelpOpen) {
        event.preventDefault();
        onToggleShortcutHelp();
        return;
      }
      if (slideshowPlaying) {
        event.preventDefault();
        onToggleSlideshow();
        return;
      }
      if (layoutMode === 'focus' && colorPicker) {
        event.preventDefault();
        onToggleColorPicker();
        return;
      }
      if (layoutMode === 'focus' && photoZen) {
        event.preventDefault();
        onTogglePhotoZen();
        return;
      }
      if (layoutMode === 'focus' && focusInspect === 'actual') {
        event.preventDefault();
        onSetFocusInspect('fit');
        return;
      }
      if (layoutMode === 'focus') {
        event.preventDefault();
        onExitFocus();
        return;
      }
      if (layoutMode === 'compare') {
        event.preventDefault();
        onExitCompare();
        return;
      }
    }
    // Inspect shortcuts are chrome-wide in Photo: Z / ⌘0 / ⌘1 must work after a
    // toolbar button took focus, the same way Escape leaves Photo from those controls.
    // Editable fields keep the letters so rename and search are not stolen.
    if (!eventBlocksEditableShortcut(event)) {
      if (!event.repeat && fixedShortcutMatches(event, 'help')) {
        event.preventDefault();
        if (beginExclusiveCommand('help')) onToggleShortcutHelp();
        return;
      }
      if (shortcutHelpOpen) return;
      if (fixedShortcutMatches(event, 'fullscreen')) {
        event.preventDefault();
        void onToggleNativeFullscreen();
        return;
      }
      if (fixedShortcutMatches(event, 'reveal') && selectedLocationKey) {
        event.preventDefault();
        if (beginExclusiveCommand('reveal')) void onRevealInFileManager();
        return;
      }
      if (fixedShortcutMatches(event, 'copyPath') && selectedLocationKey) {
        event.preventDefault();
        if (beginExclusiveCommand('copyPath')) void onCopySelectionPath();
        return;
      }
      if (fixedShortcutMatches(event, 'trash') && selectedLocationKey) {
        event.preventDefault();
        if (beginExclusiveCommand('trash')) void onMoveToTrash();
        return;
      }
      if (layoutMode === 'focus' && fixedShortcutMatches(event, 'undoTrash')) {
        event.preventDefault();
        if (beginExclusiveCommand('undoTrash')) void onUndoTrash();
        return;
      }
      if (editableShortcutMatches(event, shortcutBindings, 'fit')) {
        event.preventDefault();
        if (beginExclusiveCommand('fit')) onResetCamera();
        return;
      }
      if (layoutMode === 'focus' && editableShortcutMatches(event, shortcutBindings, 'actual')) {
        event.preventDefault();
        if (beginExclusiveCommand('actual')) onSetFocusInspect('actual');
        return;
      }
      if (layoutMode === 'focus') {
        if (editableShortcutMatches(event, shortcutBindings, 'pixelGrid')) {
          event.preventDefault();
          onTogglePixelGrid();
          return;
        }
        if (editableShortcutMatches(event, shortcutBindings, 'colorPicker')) {
          event.preventDefault();
          onToggleColorPicker();
          return;
        }
        if (selectedAssetCount > 0 && editableShortcutMatches(event, shortcutBindings, 'rename')) {
          event.preventDefault();
          onOpenRename();
          return;
        }
        if (editableShortcutMatches(event, shortcutBindings, 'fill')) {
          event.preventDefault();
          onSetFocusInspect('fill');
          return;
        }
        if (editableShortcutMatches(event, shortcutBindings, 'photoZen')) {
          event.preventDefault();
          onTogglePhotoZen();
          return;
        }
        if (editableShortcutMatches(event, shortcutBindings, 'filmstrip')) {
          event.preventDefault();
          onToggleFilmstrip();
          return;
        }
        if (editableShortcutMatches(event, shortcutBindings, 'background')) {
          event.preventDefault();
          onCyclePhotoBackground();
          return;
        }
      }
      if (
        layoutMode === 'focus' &&
        !event.repeat &&
        editableShortcutMatches(event, shortcutBindings, 'toggleInspect')
      ) {
        event.preventDefault();
        onSetFocusInspect(focusInspect === 'actual' ? 'fit' : 'actual');
        return;
      }
      if (!event.repeat && editableShortcutMatches(event, shortcutBindings, 'inspector')) {
        event.preventDefault();
        if (beginExclusiveCommand('inspector')) onToggleInspector();
        return;
      }
      if (
        !event.repeat &&
        editableShortcutMatches(event, shortcutBindings, 'slideshow') &&
        selectedLocationKey
      ) {
        event.preventDefault();
        if (beginExclusiveCommand('slideshow')) onToggleSlideshow();
        return;
      }
    }
    if (eventBlocksApplicationShortcut(event)) return;
    if (targetIsViewport(event.target) && selectedAssetCount > 0) {
      if (editableShortcutMatches(event, shortcutBindings, 'rename')) {
        event.preventDefault();
        onOpenRename();
        return;
      }
      if (editableShortcutMatches(event, shortcutBindings, 'crop')) {
        event.preventDefault();
        if (!cropDraftActive) onStartCrop();
        return;
      }
    }
    if (fixedShortcutMatches(event, 'preview') && targetIsViewport(event.target) && selectedLocationKey) {
      event.preventDefault();
      if (layoutMode === 'focus' && focusSession === 'preview') onExitFocus();
      else if (layoutMode !== 'focus') onEnterPreview();
      return;
    }
    if (layoutMode === 'canvas' && fixedShortcutMatches(event, 'redoCanvas')) {
      event.preventDefault();
      onRedoCanvas();
      return;
    }
    if (layoutMode === 'canvas' && fixedShortcutMatches(event, 'undoCanvas')) {
      event.preventDefault();
      onUndoCanvas();
      return;
    }
    if (
      !commandPaletteOpen &&
      editableShortcutMatches(event, shortcutBindings, 'compare') &&
      targetIsViewport(event.target) &&
      (layoutMode === 'compare' || (selectedAssetCount >= 2 && selectedAssetCount <= 6))
    ) {
      event.preventDefault();
      if (layoutMode === 'compare') onExitCompare();
      else onEnterCompare();
      return;
    }
    if (cropDraftActive && event.key === 'Enter') {
      if (!shortcutMatches(event, 'enter') || !targetIsViewport(event.target)) return;
      event.preventDefault();
      if (!event.repeat) void onApplyCrop();
      return;
    }
    if (
      editableShortcutMatches(event, shortcutBindings, 'enterFocus') &&
      !commandPaletteOpen &&
      selectedLocationKey &&
      targetIsViewport(event.target)
    ) {
      event.preventDefault();
      if (beginExclusiveCommand('enterFocus')) onEnterFocus();
      return;
    }

    if (
      !event.defaultPrevented &&
      !commandPaletteOpen &&
      targetIsViewport(event.target) &&
      (editableShortcutMatches(event, shortcutBindings, 'rotateClockwise') ||
        editableShortcutMatches(event, shortcutBindings, 'rotateCounterclockwise')) &&
      selectedAssetCount > 0
    ) {
      event.preventDefault();
      const counterclockwise = editableShortcutMatches(event, shortcutBindings, 'rotateCounterclockwise');
      if (beginExclusiveCommand(counterclockwise ? 'rotateCounterclockwise' : 'rotateClockwise')) {
        void onRotate(counterclockwise ? 'counterclockwise' : 'clockwise');
      }
      return;
    }

    if (
      !event.defaultPrevented &&
      !commandPaletteOpen &&
      targetIsViewport(event.target) &&
      selectedLocationKey !== null &&
      editableShortcutMatches(event, shortcutBindings, 'toggleFavorite')
    ) {
      event.preventDefault();
      if (beginExclusiveCommand('toggleFavorite')) void onClassificationChange({ toggleFavorite: true });
      return;
    }

    if (
      !event.defaultPrevented &&
      !commandPaletteOpen &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      targetIsViewport(event.target)
    ) {
      const shortcut = classificationShortcutFromKey(event.key, event.code);
      if (shortcut && selectedLocationKey !== null) {
        event.preventDefault();
        if (shortcut.kind === 'rating') {
          void onClassificationChange({ rating: shortcut.rating });
        } else {
          void onClassificationChange({ toggleLabel: shortcut.label });
        }
        return;
      }
    }

    if (event.defaultPrevented || commandPaletteOpen || !targetIsViewport(event.target)) return;
    if (editableShortcutMatches(event, shortcutBindings, 'zoomIn')) {
      event.preventDefault();
      onZoom(1);
      return;
    }
    if (editableShortcutMatches(event, shortcutBindings, 'zoomOut')) {
      event.preventDefault();
      onZoom(-1);
      return;
    }
    if (fixedShortcutMatches(event, 'selectAll')) {
      event.preventDefault();
      if (layoutMode !== 'compare') onSelectAll();
      return;
    }
    if (
      layoutMode === 'grid' &&
      modifier &&
      !event.altKey &&
      (event.key === 'ArrowUp' || event.key === 'ArrowDown')
    ) {
      event.preventDefault();
      onNavigateGrid(event.key === 'ArrowUp' ? 'first' : 'last', event.shiftKey);
      onRevealSelection();
      return;
    }
    // Configured commands include their modifier contract. Only the fixed navigation below
    // rejects modifiers; doing so before matching made saved primary/alt bindings inert.
    if (layoutMode === 'focus' || layoutMode === 'compare') {
      if (editableShortcutMatches(event, shortcutBindings, 'firstImage')) {
        event.preventDefault();
        onNavigateFocusBoundary('first');
        return;
      }
      if (editableShortcutMatches(event, shortcutBindings, 'lastImage')) {
        event.preventDefault();
        onNavigateFocusBoundary('last');
        return;
      }
      if (layoutMode === 'focus') {
        for (const [action, direction] of [
          ['panUp', 'up'],
          ['panDown', 'down'],
          ['panLeft', 'left'],
          ['panRight', 'right'],
        ] as const) {
          if (editableShortcutMatches(event, shortcutBindings, action)) {
            event.preventDefault();
            onPan(direction);
            return;
          }
        }
      }
      if (editableShortcutMatches(event, shortcutBindings, 'previousImage')) {
        event.preventDefault();
        onNavigateFocus(-1);
        return;
      }
      if (editableShortcutMatches(event, shortcutBindings, 'nextImage')) {
        event.preventDefault();
        onNavigateFocus(1);
        return;
      }
      if (modifier || event.altKey) return;
      switch (event.key) {
        case 'ArrowUp':
          event.preventDefault();
          onNavigateFocus(-1);
          return;
        case 'ArrowDown':
          event.preventDefault();
          onNavigateFocus(1);
          return;
        default:
          return;
      }
    }
    if (modifier || event.altKey) return;

    const extend = event.shiftKey;
    if (layoutMode === 'grid') {
      const direction: GridDirection | null =
        event.key === 'ArrowLeft'
          ? 'previous'
          : event.key === 'ArrowRight'
            ? 'next'
            : event.key === 'ArrowUp'
              ? 'up'
              : event.key === 'ArrowDown'
                ? 'down'
                : event.key === 'PageUp'
                  ? 'pageUp'
                  : event.key === 'PageDown'
                    ? 'pageDown'
                    : event.key === 'Home'
                      ? 'first'
                      : event.key === 'End'
                        ? 'last'
                        : null;
      if (direction) {
        event.preventDefault();
        onNavigateGrid(direction, extend);
        onRevealSelection();
      }
      return;
    }
    switch (event.key) {
      case 'ArrowLeft':
      case 'ArrowUp':
        event.preventDefault();
        onMoveSelection(-1, extend);
        onRevealSelection();
        break;
      case 'ArrowRight':
      case 'ArrowDown':
        event.preventDefault();
        onMoveSelection(1, extend);
        onRevealSelection();
        break;
      case 'Home':
        event.preventDefault();
        onMoveSelectionToBoundary('first', extend);
        onRevealSelection();
        break;
      case 'End':
        event.preventDefault();
        onMoveSelectionToBoundary('last', extend);
        onRevealSelection();
        break;
      default:
        break;
    }
  });

  useEffect(() => {
    const handleTooltipEscape = (event: KeyboardEvent) => {
      // Base UI tooltips stop and prevent Escape, even when propagation is
      // explicitly allowed. A passive hint must not trap Photo/slideshow exit.
      // Run the same editor, menu and modal ownership guards before dismissal.
      if (
        event.key === 'Escape' &&
        document.querySelector('[data-base-ui-tooltip-trigger][data-popup-open]')
      ) {
        handleKeyDown(event);
      }
    };
    window.addEventListener('keydown', handleTooltipEscape, true);
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('keydown', handleTooltipEscape, true);
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, []);
}
