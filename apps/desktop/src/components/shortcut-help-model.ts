import { shortcutDisplayLabel, type ShortcutBindings } from '../shortcut-bindings';

export interface ShortcutHelpRow {
  readonly id: string;
  readonly label: string;
  readonly keys: string;
}

export interface ShortcutHelpGroup {
  readonly id: string;
  readonly title: string;
  readonly rows: ReadonlyArray<ShortcutHelpRow>;
}

export function isShortcutHelpEvent(
  event: Pick<KeyboardEvent, 'altKey' | 'ctrlKey' | 'key' | 'metaKey'>,
): boolean {
  return event.key === '?' && !event.altKey && !event.ctrlKey && !event.metaKey;
}

function row(id: string, label: string, keys: string): ShortcutHelpRow {
  return { id, label, keys };
}

export function shortcutHelpGroups(
  bindings: ShortcutBindings,
  macPlatform: boolean,
): ReadonlyArray<ShortcutHelpGroup> {
  const keys = (shortcut: string) => shortcutDisplayLabel(shortcut, macPlatform);
  return [
    {
      id: 'navigation',
      title: 'Navigation',
      rows: [
        row('photo', 'Ouvrir en Photo', keys(bindings.enterFocus)),
        row('previous', 'Image précédente', keys(bindings.previousImage)),
        row('next', 'Image suivante', keys(bindings.nextImage)),
        row('compare', 'Comparer', keys('c')),
        row('preview', 'Aperçu Photo', 'Espace'),
        row('select-all', 'Sélectionner tout', keys('primary+a')),
      ],
    },
    {
      id: 'display',
      title: 'Affichage',
      rows: [
        row('fit', 'Ajuster', keys('primary+0')),
        row('actual', '100 %', keys('primary+1')),
        row('toggle-inspect', 'Ajuster / 100 %', keys('z')),
        row('zoom-in', 'Agrandir', keys(bindings.zoomIn)),
        row('zoom-out', 'Réduire', keys(bindings.zoomOut)),
        row('fullscreen', 'Plein écran', macPlatform ? '⌃⌘F' : 'F11'),
        row('inspector', 'Informations', keys('i')),
        row('slideshow', 'Diaporama', keys('s')),
      ],
    },
    {
      id: 'file',
      title: 'Fichier',
      rows: [
        row('reveal', 'Révéler dans le dossier', keys('primary+alt+r')),
        row('copy-path', 'Copier le chemin', keys('primary+alt+c')),
        row('trash', 'Mettre à la corbeille', keys('primary+backspace')),
        row('undo-trash', 'Annuler la corbeille', keys('primary+z')),
      ],
    },
    {
      id: 'interface',
      title: 'Interface',
      rows: [
        row('palette', 'Palette de commandes', keys('primary+k')),
        row('preferences', 'Préférences', keys('primary+,')),
        row('help', 'Aide des raccourcis', '?'),
        row('close', 'Fermer', keys('escape')),
        row('rating', 'Classement', '0–9'),
      ],
    },
  ];
}
