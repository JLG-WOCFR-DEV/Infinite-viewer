import { Menu } from '@base-ui/react/menu';
import type { SourceScanDepth, SourceScanSettings } from '@infinite-viewer/contracts';
import { chromeMetrics, viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Check, Ellipsis, RefreshCw } from 'lucide-react';
import { useRef } from 'react';

export interface SourceScanScopeControl {
  readonly settings: SourceScanSettings | null;
  readonly loading: boolean;
  readonly busy: boolean;
  readonly error: string | null;
  readonly change: (depth: SourceScanDepth) => Promise<void>;
  readonly retry: () => void;
}

interface SourceScanOptionsProps {
  readonly sourceName: string;
  readonly disabled: boolean;
  readonly scope: SourceScanScopeControl | null;
  readonly sourceId?: string;
  readonly settingsDisabled?: boolean;
  readonly onRemove?: () => void;
}

const styles = stylex.create({
  host: { display: 'contents' },
  trigger: {
    width: 28,
    height: chromeMetrics.controlSize,
    display: 'grid',
    placeItems: 'center',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surface, color: viewerTokens.text },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: -2 },
    ':is([data-popup-open])': { backgroundColor: viewerTokens.surfaceSelected, color: viewerTokens.text },
    ':disabled': { opacity: 0.4, cursor: 'default' },
  },
  positioner: { zIndex: 80 },
  popup: {
    width: 260,
    maxWidth: 'calc(100vw - 24px)',
    padding: 4,
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeBody,
    boxShadow: `0 8px 24px ${viewerTokens.shadow}`,
    outline: 'none',
  },
  compactPopup: { width: 200 },
  item: {
    minHeight: chromeMetrics.controlSize,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    color: 'inherit',
    backgroundColor: 'transparent',
    font: 'inherit',
    outline: 'none',
    cursor: 'default',
    ':is([data-highlighted])': {
      backgroundColor: viewerTokens.surfaceSelected,
      boxShadow: `inset 0 0 0 2px ${viewerTokens.focus}`,
    },
    ':is([data-disabled])': { opacity: 0.5 },
  },
  mark: { width: 16, height: 16, flexShrink: 0, display: 'grid', placeItems: 'center' },
  note: {
    margin: '6px 8px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.4,
  },
  error: { color: viewerTokens.danger },
});

export function SourceScanOptions({
  sourceName,
  disabled,
  scope,
  sourceId,
  settingsDisabled = false,
  onRemove,
}: SourceScanOptionsProps) {
  const portalRef = useRef<HTMLDivElement | null>(null);
  return (
    <div ref={portalRef} {...stylex.props(styles.host)}>
      <Menu.Root>
        <Menu.Trigger
          data-testid={scope ? 'source-scan-options' : `source-options-${sourceId}`}
          aria-label={`Options du dossier ${sourceName}`}
          title={`Options du dossier ${sourceName}`}
          disabled={disabled}
          {...stylex.props(styles.trigger)}
        >
          <Ellipsis size={16} strokeWidth={1.7} aria-hidden="true" />
        </Menu.Trigger>
        <Menu.Portal container={portalRef}>
          <Menu.Positioner side="right" align="start" sideOffset={8} {...stylex.props(styles.positioner)}>
            <Menu.Popup
              data-testid={scope ? 'source-scan-menu' : `source-menu-${sourceId}`}
              {...stylex.props(styles.popup, !scope && styles.compactPopup)}
            >
              {scope ? (
                <>
                  <Menu.CheckboxItem
                    data-testid="source-scan-recursive"
                    checked={scope.settings?.depth === 'recursive'}
                    disabled={settingsDisabled || !scope.settings || scope.loading || scope.busy}
                    onCheckedChange={(checked) => void scope.change(checked ? 'recursive' : 'direct')}
                    {...stylex.props(styles.item)}
                  >
                    <span {...stylex.props(styles.mark)}>
                      <Menu.CheckboxItemIndicator>
                        <Check size={14} strokeWidth={2} aria-hidden="true" />
                      </Menu.CheckboxItemIndicator>
                    </span>
                    Analyser les sous-dossiers
                  </Menu.CheckboxItem>
                  <p {...stylex.props(styles.note)}>
                    {scope.loading
                      ? 'Chargement de la portée…'
                      : !scope.settings && !scope.error
                        ? 'L’analyse nécessite l’application native.'
                        : 'Le changement relance l’analyse. Les images déjà indexées restent dans le catalogue.'}
                  </p>
                  {scope.error ? (
                    <>
                      <p role="alert" {...stylex.props(styles.note, styles.error)}>
                        {scope.error}
                      </p>
                      <Menu.Item
                        data-testid="source-scan-retry"
                        nativeButton
                        render={<button type="button" aria-label="Réessayer la lecture de la portée" />}
                        onClick={scope.retry}
                        {...stylex.props(styles.item)}
                      >
                        <RefreshCw size={14} aria-hidden="true" /> Réessayer
                      </Menu.Item>
                    </>
                  ) : null}
                </>
              ) : null}
              {onRemove ? (
                <Menu.Item
                  data-testid={`source-remove-${sourceId}`}
                  nativeButton
                  render={
                    <button type="button" aria-label={`Retirer le dossier ${sourceName} des sources`} />
                  }
                  onClick={onRemove}
                  {...stylex.props(styles.item)}
                >
                  Retirer des sources
                </Menu.Item>
              ) : null}
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
    </div>
  );
}
