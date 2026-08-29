import type {
  AssetClassification,
  BrowseAsset,
  LayoutMode,
  RotationDirection,
} from '@infinite-viewer/contracts';
import { useEffect, useEffectEvent } from 'react';

import {
  classificationShortcutFromKey,
  eventBlocksApplicationShortcut,
  targetIsViewport,
} from '../keyboard-shortcuts';

type ShortcutActionResult = void | Promise<unknown>;

interface UseApplicationShortcutsOptions {
  readonly commandPaletteOpen: boolean;
  readonly cropDraftActive: boolean;
  readonly layoutMode: LayoutMode;
  readonly renameActive: boolean;
  readonly selectedLocationKey: string | null;
  readonly selectedAssetCount: number;
  readonly selectedContentAssets: ReadonlyArray<BrowseAsset>;
  readonly onSetCommandPaletteOpen: (open: boolean) => void;
  readonly onToggleDiagnosticConsole: () => void;
  readonly onDiscardCrop: () => void;
  readonly onEnterCompare: () => void;
  readonly onExitCompare: () => void;
  readonly onEnterFocus: () => void;
  readonly onExitFocus: () => void;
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
  readonly onRevealSelection: () => void;
}

export function useApplicationShortcuts({
  commandPaletteOpen,
  cropDraftActive,
  layoutMode,
  renameActive,
  selectedLocationKey,
  selectedAssetCount,
  selectedContentAssets,
  onSetCommandPaletteOpen,
  onToggleDiagnosticConsole,
  onDiscardCrop,
  onEnterCompare,
  onExitCompare,
  onEnterFocus,
  onExitFocus,
  onApplyCrop,
  onRotate,
  onClassificationChange,
  onSelectAll,
  onNavigateFocus,
  onNavigateFocusBoundary,
  onMoveSelection,
  onMoveSelectionToBoundary,
  onRevealSelection,
}: UseApplicationShortcutsOptions) {
  const handleKeyDown = useEffectEvent((event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing || renameActive) return;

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
      event.key === 'Enter' &&
      !commandPaletteOpen &&
      selectedLocationKey &&
      targetIsViewport(event.target)
    ) {
      event.preventDefault();
      onEnterFocus();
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
      event.key.toLowerCase() === 'r' &&
      selectedAssetCount > 0
    ) {
      event.preventDefault();
      void onRotate(event.shiftKey ? 'counterclockwise' : 'clockwise');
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
        } else if (shortcut.kind === 'favorite') {
          const favorite = selectedContentAssets.every((asset) => asset.favorite);
          void onClassificationChange({ favorite: !favorite });
        } else {
          const labelled = selectedContentAssets.every((asset) => asset.label === shortcut.label);
          void onClassificationChange({ label: labelled ? null : shortcut.label });
        }
        return;
      }
    }

    if (event.defaultPrevented || commandPaletteOpen || !targetIsViewport(event.target)) return;
    if (modifier && event.key.toLowerCase() === 'a') {
      event.preventDefault();
      if (layoutMode !== 'compare') onSelectAll();
      return;
    }
    if (modifier || event.altKey) return;

    if (layoutMode === 'focus') {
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
    if (layoutMode === 'compare') {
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
