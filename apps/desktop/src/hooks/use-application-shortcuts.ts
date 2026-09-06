import type {
  AssetClassification,
  BrowseAsset,
  GridDirection,
  LayoutMode,
  RotationDirection,
} from '@infinite-viewer/contracts';
import { useEffect, useEffectEvent } from 'react';

import {
  classificationShortcutFromKey,
  eventBlocksApplicationShortcut,
  targetIsViewport,
} from '../keyboard-shortcuts';
import { shortcutMatches, type ShortcutBindings } from '../shortcut-bindings';

type ShortcutActionResult = void | Promise<unknown>;

interface UseApplicationShortcutsOptions {
  readonly commandPaletteOpen: boolean;
  readonly preferencesOpen: boolean;
  readonly cropDraftActive: boolean;
  readonly layoutMode: LayoutMode;
  readonly focusSession: 'none' | 'preview' | 'persistent';
  readonly focusInspect: 'fit' | 'actual';
  readonly renameActive: boolean;
  readonly selectedLocationKey: string | null;
  readonly selectedAssetCount: number;
  readonly selectedContentAssets: ReadonlyArray<BrowseAsset>;
  readonly shortcutBindings: ShortcutBindings;
  readonly onSetCommandPaletteOpen: (open: boolean) => void;
  readonly onSetPreferencesOpen: (open: boolean) => void;
  readonly onToggleDiagnosticConsole: () => void;
  readonly onDiscardCrop: () => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onEnterPreview: () => void;
  readonly onExitFocus: () => void;
  readonly onSetFocusInspect: (mode: 'fit' | 'actual') => void;
  readonly onApplyCrop: () => ShortcutActionResult;
  readonly onRotate: (direction: RotationDirection) => ShortcutActionResult;
  readonly onClassificationChange: (
    changes: Partial<Omit<AssetClassification, 'assetId'>>,
  ) => ShortcutActionResult;
  readonly onSelectAll: () => void;
  readonly onNavigateFocus: (delta: number) => void;
  readonly onNavigateFocusBoundary: (boundary: 'first' | 'last') => void;
  readonly onMoveSelection: (delta: number, extend: boolean) => void;
  readonly onMoveSelectionToBoundary: (boundary: 'first' | 'last', extend: boolean) => void;
  readonly onNavigateGrid: (direction: GridDirection, extend: boolean) => void;
  readonly onRevealSelection: () => void;
  readonly onZoom: (direction: -1 | 1) => void;
  readonly onUndoCanvas: () => void;
  readonly onRedoCanvas: () => void;
}

export function useApplicationShortcuts({
  commandPaletteOpen,
  preferencesOpen,
  cropDraftActive,
  layoutMode,
  focusSession,
  focusInspect,
  renameActive,
  selectedLocationKey,
  selectedAssetCount,
  selectedContentAssets,
  shortcutBindings,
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
  onUndoCanvas,
  onRedoCanvas,
}: UseApplicationShortcutsOptions) {
  const handleKeyDown = useEffectEvent((event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing) return;
    // Base UI owns keyboard input while a menu is open, including its initial focus handoff.
    if (document.querySelector('[role="menu"][data-open]')) return;

    if (shortcutMatches(event, 'primary+,')) {
      event.preventDefault();
      onSetPreferencesOpen(!preferencesOpen);
      return;
    }
    if (preferencesOpen || renameActive) return;

    const modifier = event.metaKey || event.ctrlKey;
    if (modifier && event.key.toLowerCase() === 'k') {
      event.preventDefault();
      onSetCommandPaletteOpen(!commandPaletteOpen);
      return;
    }
    if (event.altKey && modifier && event.key.toLowerCase() === 'j') {
      event.preventDefault();
      onToggleDiagnosticConsole();
      return;
    }
    if (event.key === 'Escape') {
      if (cropDraftActive) {
        event.preventDefault();
        onDiscardCrop();
        return;
      }
      if (commandPaletteOpen) {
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
    if (eventBlocksApplicationShortcut(event)) return;
    if (
      event.key === ' ' &&
      !event.repeat &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      targetIsViewport(event.target) &&
      selectedLocationKey
    ) {
      event.preventDefault();
      if (layoutMode === 'focus' && focusSession === 'preview') onExitFocus();
      else if (layoutMode !== 'focus') onEnterPreview();
      return;
    }
    if (layoutMode === 'canvas' && shortcutMatches(event, 'primary+shift+z')) {
      event.preventDefault();
      onRedoCanvas();
      return;
    }
    if (layoutMode === 'canvas' && shortcutMatches(event, 'primary+z')) {
      event.preventDefault();
      onUndoCanvas();
      return;
    }
    if (
      !commandPaletteOpen &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      event.key.toLowerCase() === 'c' &&
      targetIsViewport(event.target) &&
      (layoutMode === 'compare' || (selectedAssetCount >= 2 && selectedAssetCount <= 6))
    ) {
      event.preventDefault();
      if (layoutMode === 'compare') onExitCompare();
      else onEnterCompare();
      return;
    }
    if (cropDraftActive && event.key === 'Enter') {
      event.preventDefault();
      return;
    }
    if (
      shortcutMatches(event, shortcutBindings.enterFocus) &&
      !commandPaletteOpen &&
      selectedLocationKey &&
      targetIsViewport(event.target)
    ) {
      event.preventDefault();
      onEnterFocus();
      return;
    }

    if (
      !event.defaultPrevented &&
      event.key === 'Enter' &&
      cropDraftActive &&
      !commandPaletteOpen &&
      targetIsViewport(event.target)
    ) {
      event.preventDefault();
      void onApplyCrop();
      return;
    }

    if (
      !event.defaultPrevented &&
      !commandPaletteOpen &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      targetIsViewport(event.target) &&
      (shortcutMatches(event, shortcutBindings.rotateClockwise) ||
        shortcutMatches(event, shortcutBindings.rotateCounterclockwise)) &&
      selectedAssetCount > 0
    ) {
      event.preventDefault();
      void onRotate(
        shortcutMatches(event, shortcutBindings.rotateCounterclockwise) ? 'counterclockwise' : 'clockwise',
      );
      return;
    }

    if (
      !event.defaultPrevented &&
      !commandPaletteOpen &&
      targetIsViewport(event.target) &&
      selectedContentAssets.length > 0 &&
      shortcutMatches(event, shortcutBindings.toggleFavorite)
    ) {
      event.preventDefault();
      const favorite = selectedContentAssets.every((asset) => asset.favorite);
      void onClassificationChange({ favorite: !favorite });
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
      if (shortcut && selectedContentAssets.length > 0) {
        event.preventDefault();
        if (shortcut.kind === 'rating') {
          void onClassificationChange({ rating: shortcut.rating });
        } else {
          const labelled = selectedContentAssets.every((asset) => asset.label === shortcut.label);
          void onClassificationChange({ label: labelled ? null : shortcut.label });
        }
        return;
      }
    }

    if (event.defaultPrevented || commandPaletteOpen || !targetIsViewport(event.target)) return;
    if (shortcutMatches(event, shortcutBindings.zoomIn)) {
      event.preventDefault();
      onZoom(1);
      return;
    }
    if (shortcutMatches(event, shortcutBindings.zoomOut)) {
      event.preventDefault();
      onZoom(-1);
      return;
    }
    if (modifier && event.key.toLowerCase() === 'a') {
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
    if (modifier || event.altKey) return;

    if (layoutMode === 'focus') {
      if (shortcutMatches(event, shortcutBindings.previousImage)) {
        event.preventDefault();
        onNavigateFocus(-1);
        return;
      }
      if (shortcutMatches(event, shortcutBindings.nextImage)) {
        event.preventDefault();
        onNavigateFocus(1);
        return;
      }
      switch (event.key) {
        case 'ArrowUp':
          event.preventDefault();
          onNavigateFocus(-1);
          return;
        case 'ArrowDown':
          event.preventDefault();
          onNavigateFocus(1);
          return;
        case 'Home':
          event.preventDefault();
          onNavigateFocusBoundary('first');
          return;
        case 'End':
          event.preventDefault();
          onNavigateFocusBoundary('last');
          return;
        default:
          return;
      }
    }
    if (layoutMode === 'compare') {
      if (shortcutMatches(event, shortcutBindings.previousImage)) {
        event.preventDefault();
        onNavigateFocus(-1);
        return;
      }
      if (shortcutMatches(event, shortcutBindings.nextImage)) {
        event.preventDefault();
        onNavigateFocus(1);
        return;
      }
      switch (event.key) {
        case 'ArrowLeft':
        case 'ArrowUp':
          event.preventDefault();
          onNavigateFocus(-1);
          return;
        case 'ArrowRight':
        case 'ArrowDown':
          event.preventDefault();
          onNavigateFocus(1);
          return;
        case 'Home':
          event.preventDefault();
          onNavigateFocusBoundary('first');
          return;
        case 'End':
          event.preventDefault();
          onNavigateFocusBoundary('last');
          return;
        default:
          return;
      }
    }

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
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, []);
}
