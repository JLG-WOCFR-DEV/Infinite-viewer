import type { BrowseAsset, ThemeMode } from '@infinite-viewer/contracts';
import {
  viewerLightTheme,
  viewerShadcnDarkTheme,
  viewerShadcnLightTheme,
  viewerTokens,
} from '@infinite-viewer/ui/tokens.stylex';
import { Dialog } from '@base-ui/react/dialog';
import * as stylex from '@stylexjs/stylex';
import { Command, Image } from 'lucide-react';
import { useEffect, useEffectEvent, useRef } from 'react';

import { MIN_LIBRARY_SEARCH_LENGTH, type LibrarySearchState } from '../hooks/use-library-search';
import type { ThemeStyle } from '../stores/use-ui-store';
import type { PaletteCommand } from './command-palette-model';

interface CommandPaletteProps {
  readonly open: boolean;
  readonly theme: ThemeMode;
  readonly themeStyle: ThemeStyle;
  readonly query: string;
  readonly commands: ReadonlyArray<PaletteCommand>;
  readonly rootAvailable: boolean;
  readonly librarySearch: LibrarySearchState;
  readonly onOpenChange: (open: boolean) => void;
  readonly onQueryChange: (query: string) => void;
  readonly onRunCommand: (command: PaletteCommand) => void;
  readonly onOpenAsset: (asset: BrowseAsset) => void;
}

const styles = stylex.create({
  backdrop: {
    position: 'fixed',
    inset: 0,
    zIndex: 200,
    backgroundColor: 'rgb(0 0 0 / 30%)',
  },
  palette: {
    position: 'fixed',
    top: 'min(16vh, 148px)',
    left: '50%',
    zIndex: 201,
    width: 'min(620px, calc(100vw - 40px))',
    overflow: 'hidden',
    transform: 'translateX(-50%)',
    border: `1px solid ${viewerTokens.border}`,
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.chrome,
  },
  header: {
    height: 50,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    padding: '0 14px',
    borderBottom: `1px solid ${viewerTokens.border}`,
    color: viewerTokens.textMuted,
    ':focus-within': {
      borderBottomColor: viewerTokens.focus,
    },
  },
  input: {
    minWidth: 0,
    flex: 1,
    appearance: 'none',
    border: 0,
    outline: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeHeading,
    '::placeholder': {
      color: viewerTokens.textMuted,
    },
  },
  escape: {
    minWidth: 28,
    height: 24,
    padding: 0,
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    ':hover': {
      backgroundColor: viewerTokens.surfaceSelected,
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: 0,
      backgroundColor: viewerTokens.surfaceSelected,
      color: viewerTokens.text,
    },
  },
  list: {
    maxHeight: 360,
    overflowY: 'auto',
    padding: 4,
  },
  groupLabel: {
    margin: '9px 8px 4px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 700,
    letterSpacing: '0.09em',
    textTransform: 'uppercase',
  },
  command: {
    width: '100%',
    minHeight: 36,
    display: 'grid',
    gridTemplateColumns: '24px minmax(0, 1fr) auto',
    alignItems: 'center',
    gap: 8,
    padding: '0 8px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.surfaceSelected,
    },
    ':focus-visible': {
      outline: 0,
      backgroundColor: viewerTokens.surfaceSelected,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
  },
  commandIcon: {
    color: viewerTokens.textMuted,
  },
  commandMeta: {
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
  },
  resultText: {
    minWidth: 0,
    display: 'grid',
    gap: 2,
  },
  resultName: {
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  resultPath: {
    overflow: 'hidden',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  searchStatus: {
    minHeight: 64,
    display: 'grid',
    placeItems: 'center',
    padding: 16,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    textAlign: 'center',
  },
  empty: {
    padding: 28,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeBody,
    textAlign: 'center',
  },
});

export function CommandPalette({
  open,
  theme,
  themeStyle,
  query,
  commands,
  rootAvailable,
  librarySearch,
  onOpenChange,
  onQueryChange,
  onRunCommand,
  onOpenAsset,
}: CommandPaletteProps) {
  const inputRef = useRef<HTMLInputElement>(null);
  const searchActive = query.trim().length >= MIN_LIBRARY_SEARCH_LENGTH;
  const closeFromEscape = useEffectEvent(() => onOpenChange(false));

  useEffect(() => {
    if (!open) return undefined;
    const handleEscapeCapture = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.isComposing) return;
      event.preventDefault();
      closeFromEscape();
    };
    window.addEventListener('keydown', handleEscapeCapture, true);
    return () => window.removeEventListener('keydown', handleEscapeCapture, true);
  }, [open]);

  if (!open) return null;

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop {...stylex.props(styles.backdrop)} />
        <Dialog.Popup
          data-testid="command-palette"
          aria-label="Palette de commandes"
          initialFocus={inputRef}
          {...stylex.props(
            styles.palette,
            themeStyle === 'macos' && theme === 'light' && viewerLightTheme,
            themeStyle === 'shadcn' && theme === 'dark' && viewerShadcnDarkTheme,
            themeStyle === 'shadcn' && theme === 'light' && viewerShadcnLightTheme,
          )}
        >
          <div {...stylex.props(styles.header)}>
            <Command size={16} strokeWidth={1.7} aria-hidden="true" />
            <input
              data-testid="command-palette-input"
              ref={inputRef}
              value={query}
              onChange={(event) => onQueryChange(event.currentTarget.value)}
              placeholder="Rechercher une image ou une commande…"
              aria-label="Rechercher une image ou une commande"
              {...stylex.props(styles.input)}
            />
            <Dialog.Close aria-label="Fermer la palette de commandes" {...stylex.props(styles.escape)}>
              Esc
            </Dialog.Close>
          </div>
          <div {...stylex.props(styles.list)}>
            {commands.length > 0 ? (
              <>
                <p {...stylex.props(styles.groupLabel)}>Commandes</p>
                {commands.map((command) => (
                  <button
                    key={command.id}
                    type="button"
                    data-testid={`command-${command.id}`}
                    {...stylex.props(styles.command)}
                    disabled={command.disabled}
                    onClick={() => onRunCommand(command)}
                  >
                    <span {...stylex.props(styles.commandIcon)}>{command.icon}</span>
                    <span>{command.label}</span>
                    <span {...stylex.props(styles.commandMeta)}>{command.meta}</span>
                  </button>
                ))}
              </>
            ) : null}
            {searchActive ? (
              <div data-testid="library-search-results" aria-live="polite">
                <p {...stylex.props(styles.groupLabel)}>Images</p>
                {!rootAvailable ? (
                  <div {...stylex.props(styles.searchStatus)}>
                    Ajoutez d’abord un dossier pour rechercher dans la bibliothèque.
                  </div>
                ) : librarySearch.status === 'error' ? (
                  <div role="alert" {...stylex.props(styles.searchStatus)}>
                    {librarySearch.error}
                  </div>
                ) : librarySearch.status === 'success' && librarySearch.page?.assets.length === 0 ? (
                  <div {...stylex.props(styles.searchStatus)}>
                    Aucune image trouvée. Essayez un nom de fichier ou un dossier.
                  </div>
                ) : librarySearch.status === 'success' && librarySearch.page ? (
                  librarySearch.page.assets.map((asset) => (
                    <button
                      key={asset.locationKey}
                      type="button"
                      data-testid="library-search-result"
                      {...stylex.props(styles.command)}
                      onClick={() => onOpenAsset(asset)}
                    >
                      <Image size={15} aria-hidden="true" {...stylex.props(styles.commandIcon)} />
                      <span {...stylex.props(styles.resultText)}>
                        <span {...stylex.props(styles.resultName)}>{asset.fileName}</span>
                        <span {...stylex.props(styles.resultPath)}>{asset.relativePath}</span>
                      </span>
                      <span {...stylex.props(styles.commandMeta)}>
                        {asset.width && asset.height
                          ? `${asset.width.toLocaleString('fr-FR')} × ${asset.height.toLocaleString('fr-FR')}`
                          : asset.mediaType}
                      </span>
                    </button>
                  ))
                ) : (
                  <div {...stylex.props(styles.searchStatus)}>Recherche…</div>
                )}
              </div>
            ) : commands.length === 0 ? (
              <div {...stylex.props(styles.empty)}>
                Saisissez au moins {MIN_LIBRARY_SEARCH_LENGTH} caractères pour rechercher une image.
              </div>
            ) : null}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
