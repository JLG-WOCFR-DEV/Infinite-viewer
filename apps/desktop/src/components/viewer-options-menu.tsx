import { Menu } from '@base-ui/react/menu';
import type { ThemeMode } from '@infinite-viewer/contracts';
import { chromeMetrics, viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Ellipsis, Moon, PanelsTopLeft, Scan, Sun } from 'lucide-react';
import { useRef } from 'react';

import type { InterfaceMode } from '../stores/use-ui-store';

interface ViewerOptionsMenuProps {
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly onResetCamera: () => void;
  readonly onOpenTrashHistory?: (() => void) | undefined;
  readonly onSetTheme: (theme: ThemeMode) => void;
  readonly onToggleInterfaceMode: () => void;
}

const styles = stylex.create({
  root: { display: 'contents' },
  trigger: {
    width: chromeMetrics.controlSize,
    height: chromeMetrics.controlSize,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surfaceRaised, color: viewerTokens.text },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
    ':is([data-popup-open])': { backgroundColor: viewerTokens.surfaceSelected, color: viewerTokens.text },
  },
  positioner: { zIndex: 80, transition: 'none', animation: 'none' },
  popup: {
    width: chromeMetrics.menuWidth,
    padding: 4,
    transition: 'none',
    animation: 'none',
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeBody,
    boxShadow: `0 8px 24px ${viewerTokens.shadow}`,
    outline: 'none',
  },
  item: {
    width: '100%',
    minHeight: chromeMetrics.controlSize,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: 'inherit',
    font: 'inherit',
    textAlign: 'left',
    cursor: 'default',
    outline: 'none',
    transition: 'none',
    animation: 'none',
    ':is([data-highlighted])': {
      backgroundColor: viewerTokens.surfaceSelected,
      boxShadow: `inset 0 0 0 2px ${viewerTokens.focus}`,
    },
  },
});

export function ViewerOptionsMenu({
  interfaceMode,
  theme,
  onResetCamera,
  onOpenTrashHistory,
  onSetTheme,
  onToggleInterfaceMode,
}: ViewerOptionsMenuProps) {
  const portalRef = useRef<HTMLDivElement | null>(null);

  return (
    <div ref={portalRef} {...stylex.props(styles.root)}>
      <Menu.Root>
        <Menu.Trigger
          data-testid="viewer-options-trigger"
          aria-label="Options d’affichage"
          {...stylex.props(styles.trigger)}
        >
          <Ellipsis size={18} strokeWidth={1.7} aria-hidden="true" />
        </Menu.Trigger>
        <Menu.Portal container={portalRef}>
          <Menu.Positioner side="bottom" align="end" sideOffset={8} {...stylex.props(styles.positioner)}>
            <Menu.Popup data-testid="viewer-options-menu" {...stylex.props(styles.popup)}>
              {interfaceMode === 'gallery' ? (
                <Menu.Item
                  data-testid="camera-reset"
                  nativeButton
                  render={<button type="button" aria-label="Ajuster la vue" />}
                  onClick={onResetCamera}
                  {...stylex.props(styles.item)}
                >
                  <Scan size={16} strokeWidth={1.7} aria-hidden="true" /> Ajuster la vue
                </Menu.Item>
              ) : null}
              <Menu.Item
                data-testid="interface-mode-toggle"
                nativeButton
                render={
                  <button
                    type="button"
                    aria-label={interfaceMode === 'spatial' ? 'Interface galerie' : 'Interface spatiale'}
                  />
                }
                onClick={onToggleInterfaceMode}
                {...stylex.props(styles.item)}
              >
                <PanelsTopLeft size={16} strokeWidth={1.7} aria-hidden="true" />
                {interfaceMode === 'spatial' ? 'Interface galerie' : 'Interface spatiale'}
              </Menu.Item>
              <Menu.Item
                data-testid="theme-toggle"
                nativeButton
                render={
                  <button
                    type="button"
                    aria-label={theme === 'dark' ? 'Passer en mode clair' : 'Passer en mode sombre'}
                  />
                }
                onClick={() => onSetTheme(theme === 'dark' ? 'light' : 'dark')}
                {...stylex.props(styles.item)}
              >
                {theme === 'dark' ? (
                  <Sun size={16} aria-hidden="true" />
                ) : (
                  <Moon size={16} aria-hidden="true" />
                )}
                {theme === 'dark' ? 'Passer en mode clair' : 'Passer en mode sombre'}
              </Menu.Item>
              {onOpenTrashHistory ? (
                <Menu.Item
                  data-testid="trash-history-open"
                  onClick={onOpenTrashHistory}
                  {...stylex.props(styles.item)}
                >
                  Historique de corbeille
                </Menu.Item>
              ) : null}
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
    </div>
  );
}
