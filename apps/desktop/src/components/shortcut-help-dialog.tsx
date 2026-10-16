import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { Dialog } from '@base-ui/react/dialog';
import {
  viewerLightTheme,
  viewerShadcnDarkTheme,
  viewerShadcnLightTheme,
  viewerTokens,
} from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { CircleHelp, X } from 'lucide-react';

import type { ShortcutBindings } from '../shortcut-bindings';
import type { ThemeStyle } from '../stores/use-ui-store';
import { shortcutHelpGroups } from './shortcut-help-model';

interface ShortcutHelpDialogProps {
  readonly open: boolean;
  readonly theme: ThemeMode;
  readonly themeStyle: ThemeStyle;
  readonly layoutMode: LayoutMode;
  readonly shortcutBindings: ShortcutBindings;
  readonly onOpenChange: (open: boolean) => void;
}

const styles = stylex.create({
  backdrop: {
    position: 'fixed',
    inset: 0,
    zIndex: 180,
    backgroundColor: 'rgb(0 0 0 / 30%)',
  },
  popup: {
    position: 'fixed',
    inset: '50% auto auto 50%',
    zIndex: 181,
    width: 'min(560px, calc(100vw - 40px))',
    maxHeight: 'min(640px, calc(100vh - 40px))',
    transform: 'translate(-50%, -50%)',
    overflow: 'hidden',
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    outline: 'none',
  },
  root: {
    display: 'grid',
    gridTemplateRows: '52px minmax(0, 1fr)',
    maxHeight: 'min(640px, calc(100vh - 40px))',
  },
  header: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    padding: '0 14px',
    borderBottomWidth: 1,
    borderBottomStyle: 'solid',
    borderBottomColor: viewerTokens.border,
  },
  mark: {
    width: 28,
    height: 28,
    display: 'grid',
    placeItems: 'center',
    color: viewerTokens.textMuted,
  },
  headingGroup: {
    minWidth: 0,
    flex: 1,
  },
  title: {
    margin: 0,
    fontSize: viewerTokens.fontSizeHeading,
    fontWeight: 600,
  },
  description: {
    margin: 0,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
  },
  close: {
    width: 28,
    height: 28,
    display: 'grid',
    placeItems: 'center',
    borderWidth: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
  },
  body: {
    overflow: 'auto',
    padding: '10px 14px 16px',
  },
  group: {
    marginBottom: 12,
  },
  groupTitle: {
    margin: '0 0 6px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 600,
    letterSpacing: '0.04em',
    textTransform: 'uppercase',
  },
  row: {
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) auto',
    alignItems: 'center',
    gap: 12,
    minHeight: 26,
  },
  label: {
    overflow: 'hidden',
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeBody,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  keys: {
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    whiteSpace: 'nowrap',
  },
});

export function ShortcutHelpDialog({
  open,
  theme,
  themeStyle,
  layoutMode,
  shortcutBindings,
  onOpenChange,
}: ShortcutHelpDialogProps) {
  const macPlatform = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform);
  const groups = shortcutHelpGroups(shortcutBindings, macPlatform, layoutMode);
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop {...stylex.props(styles.backdrop)} />
        <Dialog.Popup
          data-testid="shortcut-help"
          {...stylex.props(
            styles.popup,
            themeStyle === 'macos' && theme === 'light' && viewerLightTheme,
            themeStyle === 'shadcn' && theme === 'dark' && viewerShadcnDarkTheme,
            themeStyle === 'shadcn' && theme === 'light' && viewerShadcnLightTheme,
          )}
        >
          <div {...stylex.props(styles.root)}>
            <header {...stylex.props(styles.header)}>
              <span {...stylex.props(styles.mark)} aria-hidden="true">
                <CircleHelp size={16} />
              </span>
              <div {...stylex.props(styles.headingGroup)}>
                <Dialog.Title {...stylex.props(styles.title)}>
                  Raccourcis ·{' '}
                  {layoutMode === 'focus'
                    ? 'Photo'
                    : layoutMode === 'compare'
                      ? 'Comparaison'
                      : layoutMode === 'canvas'
                        ? 'Canvas'
                        : 'Grille'}
                </Dialog.Title>
                <Dialog.Description {...stylex.props(styles.description)}>
                  Les touches personnalisées suivent Préférences › Raccourcis.
                </Dialog.Description>
              </div>
              <Dialog.Close aria-label="Fermer l’aide des raccourcis" {...stylex.props(styles.close)}>
                <X size={16} aria-hidden="true" />
              </Dialog.Close>
            </header>
            <div {...stylex.props(styles.body)}>
              {groups.map((group) => (
                <section key={group.id} {...stylex.props(styles.group)}>
                  <h3 {...stylex.props(styles.groupTitle)}>{group.title}</h3>
                  {group.rows.map((entry) => (
                    <div key={entry.id} {...stylex.props(styles.row)}>
                      <span {...stylex.props(styles.label)}>{entry.label}</span>
                      <kbd {...stylex.props(styles.keys)}>{entry.keys}</kbd>
                    </div>
                  ))}
                </section>
              ))}
            </div>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
