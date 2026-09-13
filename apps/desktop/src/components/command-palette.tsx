import type { BrowseAsset, ThemeMode } from '@infinite-viewer/contracts';
import {
  viewerLightTheme,
  viewerShadcnDarkTheme,
  viewerShadcnLightTheme,
  viewerTokens,
} from '@infinite-viewer/ui/tokens.stylex';
import { Autocomplete } from '@base-ui/react/autocomplete';
import { Dialog } from '@base-ui/react/dialog';
import * as stylex from '@stylexjs/stylex';
import { Command, Image } from 'lucide-react';
import { useEffect, useEffectEvent, useMemo, useRef, useState } from 'react';

import { MIN_LIBRARY_SEARCH_LENGTH, type LibrarySearchState } from '../hooks/use-library-search';
import type { ThemeStyle } from '../stores/use-ui-store';
import {
  assetToListItem,
  commandToListItem,
  groupPaletteItems,
  type PaletteCommand,
  type PaletteGroup,
  type PaletteListItem,
} from './command-palette-model';

const EMPTY_PALETTE_ASSETS: ReadonlyArray<BrowseAsset> = [];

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
    color: viewerTokens.text,
    textAlign: 'left',
    cursor: 'pointer',
    backgroundColor: {
      default: 'transparent',
      ':hover': viewerTokens.surfaceSelected,
      ':is([data-highlighted])': viewerTokens.surfaceSelected,
    },
    ':focus-visible': {
      outline: 0,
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
  announcement: {
    minHeight: 20,
    padding: '4px 12px 0',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
  },
});

function paletteGroups(
  commands: ReadonlyArray<PaletteCommand>,
  query: string,
  assets: ReadonlyArray<BrowseAsset>,
): ReadonlyArray<PaletteGroup> {
  const commandItems = commands.map(commandToListItem);
  const groupedCommands =
    query.trim().length > 0
      ? groupPaletteItems(commandItems)
      : commandItems.length > 0
        ? [{ value: 'Suggestions', items: commandItems }]
        : [];
  return assets.length > 0
    ? [...groupedCommands, { value: 'Images', items: assets.map(assetToListItem) }]
    : groupedCommands;
}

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
  const [highlighted, setHighlighted] = useState<PaletteListItem | null>(null);
  const searchActive = query.trim().length >= MIN_LIBRARY_SEARCH_LENGTH;
  const closeFromEscape = useEffectEvent(() => onOpenChange(false));
  const assets =
    searchActive && librarySearch.status === 'success'
      ? (librarySearch.page?.assets ?? EMPTY_PALETTE_ASSETS)
      : EMPTY_PALETTE_ASSETS;
  const groups = useMemo(() => paletteGroups(commands, query, assets), [assets, commands, query]);
  const items = useMemo(() => groups.flatMap((group) => [...group.items]), [groups]);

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

  const runItem = (item: PaletteListItem) => {
    if (item.disabled) return;
    if (item.command) onRunCommand(item.command);
    else if (item.asset) onOpenAsset(item.asset);
  };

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
          <Autocomplete.Root
            inline
            open
            autoHighlight="always"
            keepHighlight
            mode="none"
            items={items}
            filteredItems={items}
            value={query}
            itemToStringValue={(item) => item.label}
            onValueChange={(value, details) => {
              if (details.reason === 'input-change' || details.reason === 'none') onQueryChange(value);
            }}
            onItemHighlighted={(item) => {
              setHighlighted((current) => {
                if ((current?.id ?? null) === (item?.id ?? null)) return current;
                return item ?? null;
              });
            }}
          >
            <div {...stylex.props(styles.header)}>
              <Command size={16} strokeWidth={1.7} aria-hidden="true" />
              <Autocomplete.Input
                data-testid="command-palette-input"
                ref={inputRef}
                placeholder="Rechercher une image ou une commande…"
                aria-label="Rechercher une image ou une commande"
                {...stylex.props(styles.input)}
              />
              <Dialog.Close aria-label="Fermer la palette de commandes" {...stylex.props(styles.escape)}>
                Esc
              </Dialog.Close>
            </div>
            <Autocomplete.Status {...stylex.props(styles.announcement)}>
              {highlighted
                ? highlighted.disabled
                  ? `${highlighted.label} indisponible`
                  : highlighted.label
                : groups.length === 0
                  ? query.trim()
                    ? 'Aucune commande ni image.'
                    : `Saisissez au moins ${MIN_LIBRARY_SEARCH_LENGTH} caractères pour rechercher une image.`
                  : `${groups.reduce((count, group) => count + group.items.length, 0)} résultat(s)`}
            </Autocomplete.Status>
            <div {...stylex.props(styles.list)}>
              <Autocomplete.Empty>
                <div {...stylex.props(styles.empty)}>
                  {query.trim()
                    ? 'Aucune commande ni image.'
                    : `Saisissez au moins ${MIN_LIBRARY_SEARCH_LENGTH} caractères pour rechercher une image.`}
                </div>
              </Autocomplete.Empty>
              <Autocomplete.List>
                {groups.map((group) => (
                  <Autocomplete.Group key={group.value} items={[...group.items]}>
                    <Autocomplete.GroupLabel {...stylex.props(styles.groupLabel)}>
                      {group.value}
                    </Autocomplete.GroupLabel>
                    {group.items.map((item) => (
                      <Autocomplete.Item
                        key={item.id}
                        value={item}
                        disabled={item.disabled}
                        data-testid={
                          item.command
                            ? `command-${item.command.id}`
                            : item.asset
                              ? 'library-search-result'
                              : undefined
                        }
                        {...stylex.props(styles.command)}
                        onClick={() => runItem(item)}
                      >
                        {item.command ? (
                          <>
                            <span {...stylex.props(styles.commandIcon)}>{item.command.icon}</span>
                            <span>{item.command.label}</span>
                            <span {...stylex.props(styles.commandMeta)}>{item.command.meta}</span>
                          </>
                        ) : item.asset ? (
                          <>
                            <Image size={15} aria-hidden="true" {...stylex.props(styles.commandIcon)} />
                            <span {...stylex.props(styles.resultText)}>
                              <span {...stylex.props(styles.resultName)}>{item.asset.fileName}</span>
                              <span {...stylex.props(styles.resultPath)}>{item.asset.relativePath}</span>
                            </span>
                            <span {...stylex.props(styles.commandMeta)}>
                              {item.asset.width && item.asset.height
                                ? `${item.asset.width.toLocaleString('fr-FR')} × ${item.asset.height.toLocaleString('fr-FR')}`
                                : item.asset.mediaType}
                            </span>
                          </>
                        ) : null}
                      </Autocomplete.Item>
                    ))}
                  </Autocomplete.Group>
                ))}
              </Autocomplete.List>
              {searchActive ? (
                <div data-testid="library-search-results">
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
                  ) : librarySearch.status === 'loading' || librarySearch.status === 'idle' ? (
                    <div {...stylex.props(styles.searchStatus)}>Recherche…</div>
                  ) : null}
                </div>
              ) : null}
            </div>
          </Autocomplete.Root>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
