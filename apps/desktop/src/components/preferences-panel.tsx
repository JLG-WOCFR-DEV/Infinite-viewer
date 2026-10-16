import { Dialog } from '@base-ui/react/dialog';
import { Input } from '@base-ui/react/input';
import { Switch } from '@base-ui/react/switch';
import { Tabs } from '@base-ui/react/tabs';
import {
  viewerLightTheme,
  viewerShadcnDarkTheme,
  viewerShadcnLightTheme,
  viewerTokens,
} from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Command, Eye, HardDrive, Keyboard, Palette, SlidersHorizontal, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import {
  EDITABLE_SHORTCUT_ACTIONS,
  EDITABLE_SHORTCUT_REGISTRY,
  ZEIGER_SHORTCUT_BINDINGS,
} from '../shortcut-registry';

import {
  DEFAULT_SHORTCUT_BINDINGS,
  fixedShortcutDisplayLabel,
  shortcutConflict,
  shortcutDisplayLabel,
  shortcutFromKeyboardEvent,
  type EditableShortcutAction,
} from '../shortcut-bindings';
import { PHOTO_BACKGROUND_LABELS, PHOTO_BACKGROUNDS, type PhotoBackground } from '../photo-background-model';
import { searchShortcutActions } from '../shortcut-search';
import { WHEEL_ACTION_LABELS, WHEEL_ACTIONS } from '../wheel-action-model';
import { SLIDESHOW_INTERVALS_MS, slideshowIntervalLabel, type SlideshowIntervalMs } from '../slideshow-model';
import {
  MAX_FONT_SCALE,
  MIN_FONT_SCALE,
  type ChromePreset,
  chromePresetIsActive,
  type FontFamilyPreset,
  type PreviewCacheBudgetMib,
  type UiPreferences,
} from '../stores/use-ui-store';

const PREFERENCE_TABS = [
  ['appearance', 'Apparence', <Palette key="palette" size={15} />],
  ['interface', 'Interface', <Eye key="eye" size={15} />],
  ['controls', 'Contrôles', <SlidersHorizontal key="controls" size={15} />],
  ['storage', 'Stockage', <HardDrive key="storage" size={15} />],
  ['shortcuts', 'Raccourcis', <Keyboard key="keyboard" size={15} />],
] as const;

interface PreferencesPanelProps {
  readonly open: boolean;
  readonly preferences: UiPreferences;
  readonly onOpenChange: (open: boolean) => void;
  readonly onUpdate: (preferences: Partial<UiPreferences>) => void;
  readonly onSetShortcut: (action: EditableShortcutAction, shortcut: string) => void;
  readonly onApplyChromePreset: (preset: ChromePreset) => void;
  readonly onReset: () => void;
}

const shortcutLabels: ReadonlyArray<readonly [EditableShortcutAction, string, string]> =
  EDITABLE_SHORTCUT_ACTIONS.map((action) => [
    action,
    EDITABLE_SHORTCUT_REGISTRY[action].label,
    EDITABLE_SHORTCUT_REGISTRY[action].hint,
  ]);

const cacheBudgetLabels: ReadonlyArray<readonly [PreviewCacheBudgetMib, string]> = [
  [512, '512 MiB'],
  [2048, '2 GiB'],
  [8192, '8 GiB'],
];

const fontFamilyLabels: ReadonlyArray<readonly [FontFamilyPreset, string]> = [
  ['geist', 'Geist'],
  ['system', 'Système'],
  ['humanist', 'Humaniste'],
  ['mono', 'Mono'],
];

const styles = stylex.create({
  backdrop: {
    position: 'fixed',
    inset: 0,
    zIndex: 90,
    backgroundColor: 'rgb(0 0 0 / 46%)',
  },
  popup: {
    position: 'fixed',
    inset: '50% auto auto 50%',
    zIndex: 91,
    width: 'min(920px, calc(100vw - 40px))',
    height: 'min(720px, calc(100vh - 40px))',
    transform: 'translate(-50%, -50%)',
    overflow: 'hidden',
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusLarge,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    boxShadow: `0 24px 80px ${viewerTokens.shadow}`,
    outline: 'none',
  },
  root: {
    height: '100%',
    display: 'grid',
    gridTemplateRows: '72px minmax(0, 1fr) 52px',
  },
  header: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    padding: '0 20px',
    borderBottomWidth: 1,
    borderBottomStyle: 'solid',
    borderBottomColor: viewerTokens.border,
  },
  mark: {
    width: 32,
    height: 32,
    display: 'grid',
    placeItems: 'center',
    borderRadius: viewerTokens.radiusMedium,
    backgroundColor: viewerTokens.surfaceSelected,
    color: viewerTokens.accentInk,
  },
  headingGroup: { minWidth: 0 },
  title: { margin: 0, fontSize: viewerTokens.fontSizeTitle, fontWeight: 680, letterSpacing: '-0.015em' },
  description: { margin: '3px 0 0', color: viewerTokens.textMuted, fontSize: viewerTokens.fontSizeLabel },
  headerSpacer: { flex: 1 },
  close: {
    width: 32,
    height: 32,
    display: 'grid',
    placeItems: 'center',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surface, color: viewerTokens.text },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 2 },
  },
  tabs: { minHeight: 0, display: 'grid', gridTemplateColumns: '190px minmax(0, 1fr)' },
  tabList: {
    display: 'grid',
    alignContent: 'start',
    gap: 3,
    padding: 12,
    borderRightWidth: 1,
    borderRightStyle: 'solid',
    borderRightColor: viewerTokens.border,
    backgroundColor: viewerTokens.surface,
  },
  tab: {
    height: 36,
    display: 'flex',
    alignItems: 'center',
    gap: 9,
    padding: '0 10px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeBody,
    textAlign: 'left',
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surfaceRaised, color: viewerTokens.text },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: -2 },
  },
  activeTab: { backgroundColor: viewerTokens.surfaceSelected, color: viewerTokens.text, fontWeight: 650 },
  panel: { minWidth: 0, minHeight: 0, overflow: 'auto', padding: '22px 26px 36px' },
  panelTitle: { margin: 0, fontSize: viewerTokens.fontSizeTitle, fontWeight: 680, letterSpacing: '-0.02em' },
  panelIntro: {
    margin: '6px 0 22px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeBody,
    lineHeight: 1.5,
  },
  search: {
    boxSizing: 'border-box',
    width: '100%',
    minHeight: 34,
    margin: '6px 0 12px',
    padding: '6px 10px',
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surface,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeBody,
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
  },
  group: { marginTop: 22 },
  groupTitle: { margin: '0 0 7px', fontSize: viewerTokens.fontSizeBody, fontWeight: 650 },
  groupHint: {
    margin: '0 0 10px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.45,
  },
  segmented: {
    display: 'flex',
    gap: 4,
    width: 'fit-content',
    padding: 3,
    borderRadius: 8,
    backgroundColor: viewerTokens.surface,
  },
  segment: {
    minWidth: 118,
    height: 32,
    padding: '0 12px',
    border: 0,
    borderRadius: 6,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    cursor: 'pointer',
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 1 },
  },
  activeSegment: { backgroundColor: viewerTokens.surfaceRaised, color: viewerTokens.text, fontWeight: 650 },
  row: {
    minHeight: 52,
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) auto',
    alignItems: 'center',
    gap: 18,
    borderBottomWidth: 1,
    borderBottomStyle: 'solid',
    borderBottomColor: viewerTokens.border,
  },
  rowText: { minWidth: 0, padding: '9px 0' },
  rowLabel: { margin: 0, color: viewerTokens.text, fontSize: viewerTokens.fontSizeBody, fontWeight: 580 },
  rowHint: {
    margin: '3px 0 0',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.4,
  },
  switchRoot: {
    width: 38,
    height: 22,
    padding: 2,
    borderRadius: 999,
    backgroundColor: viewerTokens.surfaceRaised,
    cursor: 'pointer',
    transition: 'background-color 120ms ease',
    '@media (prefers-reduced-motion: reduce)': { transition: 'none' },
  },
  switchChecked: { backgroundColor: viewerTokens.accent },
  switchThumb: {
    display: 'block',
    width: 18,
    height: 18,
    borderRadius: 999,
    backgroundColor: viewerTokens.textMuted,
    transform: 'translateX(0)',
    transition: 'transform 120ms cubic-bezier(0.22, 1, 0.36, 1), background-color 120ms ease',
    '@media (prefers-reduced-motion: reduce)': { transition: 'none' },
  },
  switchThumbChecked: { backgroundColor: viewerTokens.accentText, transform: 'translateX(16px)' },
  slider: { width: 220, accentColor: viewerTokens.accent },
  sliderControl: { display: 'flex', alignItems: 'center', gap: 10 },
  sliderValue: {
    minWidth: 38,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    textAlign: 'right',
  },
  shortcut: {
    minWidth: 92,
    height: 30,
    padding: '0 10px',
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surface,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.surfaceRaised },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 2 },
  },
  recording: { borderColor: viewerTokens.accent, color: viewerTokens.accentInk },
  inlineError: { margin: '10px 0 0', color: viewerTokens.danger, fontSize: viewerTokens.fontSizeLabel },
  textAction: {
    minHeight: 30,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    textDecoration: 'underline',
    textUnderlineOffset: 3,
    cursor: 'pointer',
    ':hover': { color: viewerTokens.text },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 2 },
  },
  footer: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    padding: '0 18px',
    borderTopWidth: 1,
    borderTopStyle: 'solid',
    borderTopColor: viewerTokens.border,
  },
  saved: { color: viewerTokens.textMuted, fontSize: viewerTokens.fontSizeCaption },
  done: {
    minWidth: 92,
    height: 32,
    padding: '0 16px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.accent,
    color: viewerTokens.accentText,
    fontSize: viewerTokens.fontSizeLabel,
    fontWeight: 680,
    cursor: 'pointer',
    ':hover': { backgroundColor: viewerTokens.accentStrong },
    ':focus-visible': { outline: `2px solid ${viewerTokens.focus}`, outlineOffset: 2 },
  },
});

interface ToggleRowProps {
  readonly id: string;
  readonly label: string;
  readonly hint: string;
  readonly checked: boolean;
  readonly onCheckedChange: (checked: boolean) => void;
}

function ToggleRow({ id, label, hint, checked, onCheckedChange }: ToggleRowProps) {
  return (
    <div {...stylex.props(styles.row)}>
      <div {...stylex.props(styles.rowText)}>
        <p id={`${id}-label`} {...stylex.props(styles.rowLabel)}>
          {label}
        </p>
        <p id={`${id}-hint`} {...stylex.props(styles.rowHint)}>
          {hint}
        </p>
      </div>
      <Switch.Root
        id={id}
        data-testid={id}
        checked={checked}
        aria-labelledby={`${id}-label`}
        aria-describedby={`${id}-hint`}
        {...stylex.props(styles.switchRoot, checked && styles.switchChecked)}
        onCheckedChange={onCheckedChange}
      >
        <Switch.Thumb {...stylex.props(styles.switchThumb, checked && styles.switchThumbChecked)} />
      </Switch.Root>
    </div>
  );
}

function Segment({
  active,
  children,
  onClick,
  testId,
}: {
  readonly active: boolean;
  readonly children: string;
  readonly onClick: () => void;
  readonly testId?: string;
}) {
  return (
    <button
      type="button"
      data-testid={testId}
      aria-pressed={active}
      {...stylex.props(styles.segment, active && styles.activeSegment)}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

export function PreferencesPanel({
  open,
  preferences,
  onOpenChange,
  onUpdate,
  onSetShortcut,
  onApplyChromePreset,
  onReset,
}: PreferencesPanelProps) {
  const [tab, setTab] = useState('appearance');
  const [recording, setRecording] = useState<EditableShortcutAction | null>(null);
  const [shortcutError, setShortcutError] = useState<string | null>(null);
  const [shortcutQuery, setShortcutQuery] = useState('');
  const macPlatform = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform);
  const visibleShortcutActions = searchShortcutActions(
    shortcutQuery,
    preferences.shortcutBindings,
    macPlatform,
  );
  const shortcutIssues = EDITABLE_SHORTCUT_ACTIONS.flatMap((action) => {
    const conflict = shortcutConflict(
      preferences.shortcutBindings,
      action,
      preferences.shortcutBindings[action],
      macPlatform,
    );
    if (!conflict) return [];
    const reason =
      conflict.kind === 'reserved' ? conflict.label : EDITABLE_SHORTCUT_REGISTRY[conflict.action].label;
    return [{ action, label: EDITABLE_SHORTCUT_REGISTRY[action].label, reason }];
  });

  useEffect(() => {
    if (!recording) return undefined;
    const capture = (event: KeyboardEvent) => {
      const shortcut = shortcutFromKeyboardEvent(event);
      if (!shortcut) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.key === 'Escape') {
        setRecording(null);
        setShortcutError(null);
        return;
      }
      const conflict = shortcutConflict(preferences.shortcutBindings, recording, shortcut);
      if (conflict) {
        const label =
          conflict.kind === 'reserved'
            ? conflict.label
            : (shortcutLabels.find(([action]) => action === conflict.action)?.[1] ?? conflict.action);
        setShortcutError(`Déjà utilisé pour « ${label} ».`);
        return;
      }
      onSetShortcut(recording, shortcut);
      setRecording(null);
      setShortcutError(null);
    };
    window.addEventListener('keydown', capture, true);
    return () => window.removeEventListener('keydown', capture, true);
  }, [onSetShortcut, preferences.shortcutBindings, recording]);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop {...stylex.props(styles.backdrop)} />
        <Dialog.Popup
          data-testid="preferences-panel"
          {...stylex.props(
            styles.popup,
            preferences.themeStyle === 'macos' && preferences.theme === 'light' && viewerLightTheme,
            preferences.themeStyle === 'shadcn' && preferences.theme === 'dark' && viewerShadcnDarkTheme,
            preferences.themeStyle === 'shadcn' && preferences.theme === 'light' && viewerShadcnLightTheme,
          )}
          initialFocus={() => {
            const appearanceTab = document.querySelector('[data-testid="preferences-tab-appearance"]');
            return appearanceTab instanceof HTMLElement ? appearanceTab : true;
          }}
        >
          <div {...stylex.props(styles.root)}>
            <header {...stylex.props(styles.header)}>
              <span {...stylex.props(styles.mark)} aria-hidden="true">
                <Command size={16} />
              </span>
              <div {...stylex.props(styles.headingGroup)}>
                <Dialog.Title {...stylex.props(styles.title)}>Personnaliser Infinite Viewer</Dialog.Title>
                <Dialog.Description {...stylex.props(styles.description)}>
                  Chaque changement est enregistré automatiquement sur cet ordinateur.
                </Dialog.Description>
              </div>
              <span {...stylex.props(styles.headerSpacer)} />
              <Dialog.Close aria-label="Fermer les préférences" {...stylex.props(styles.close)}>
                <X size={16} aria-hidden="true" />
              </Dialog.Close>
            </header>

            <Tabs.Root
              value={tab}
              orientation="vertical"
              {...stylex.props(styles.tabs)}
              onValueChange={(value) => setTab(String(value))}
            >
              <Tabs.List aria-label="Sections des préférences" {...stylex.props(styles.tabList)}>
                {PREFERENCE_TABS.map(([value, label, icon]) => (
                  <Tabs.Tab
                    key={value}
                    value={value}
                    data-testid={`preferences-tab-${value}`}
                    {...stylex.props(styles.tab, tab === value && styles.activeTab)}
                  >
                    {icon}
                    {label}
                  </Tabs.Tab>
                ))}
              </Tabs.List>

              <Tabs.Panel value="appearance" {...stylex.props(styles.panel)}>
                <h2 {...stylex.props(styles.panelTitle)}>Apparence</h2>
                <p {...stylex.props(styles.panelIntro)}>
                  Choisissez une présence très macOS ou une lecture plus nette, sans détourner l’attention des
                  images.
                </p>
                <section {...stylex.props(styles.group)} aria-labelledby="theme-style-heading">
                  <h3 id="theme-style-heading" {...stylex.props(styles.groupTitle)}>
                    Style visuel
                  </h3>
                  <div {...stylex.props(styles.segmented)}>
                    <Segment
                      active={preferences.themeStyle === 'macos'}
                      testId="theme-style-macos"
                      onClick={() => onUpdate({ themeStyle: 'macos' })}
                    >
                      Neutre macOS
                    </Segment>
                    <Segment
                      active={preferences.themeStyle === 'shadcn'}
                      testId="theme-style-shadcn"
                      onClick={() => onUpdate({ themeStyle: 'shadcn' })}
                    >
                      Lecture nette
                    </Segment>
                  </div>
                </section>
                <section {...stylex.props(styles.group)} aria-labelledby="color-scheme-heading">
                  <h3 id="color-scheme-heading" {...stylex.props(styles.groupTitle)}>
                    Luminosité
                  </h3>
                  <div {...stylex.props(styles.segmented)}>
                    <Segment
                      active={preferences.theme === 'dark'}
                      testId="theme-dark"
                      onClick={() => onUpdate({ theme: 'dark' })}
                    >
                      Sombre
                    </Segment>
                    <Segment
                      active={preferences.theme === 'light'}
                      testId="theme-light"
                      onClick={() => onUpdate({ theme: 'light' })}
                    >
                      Clair
                    </Segment>
                  </div>
                </section>
                <section {...stylex.props(styles.group)} aria-labelledby="typography-heading">
                  <h3 id="typography-heading" {...stylex.props(styles.groupTitle)}>
                    Typographie
                  </h3>
                  <p {...stylex.props(styles.groupHint)}>
                    La famille et la taille s’appliquent immédiatement à toute l’interface, jamais aux images.
                  </p>
                  <div aria-label="Famille de police" {...stylex.props(styles.segmented)}>
                    {fontFamilyLabels.map(([fontFamily, label]) => (
                      <Segment
                        key={fontFamily}
                        active={preferences.fontFamily === fontFamily}
                        testId={`font-family-${fontFamily}`}
                        onClick={() => onUpdate({ fontFamily })}
                      >
                        {label}
                      </Segment>
                    ))}
                  </div>
                  <div {...stylex.props(styles.row)}>
                    <div {...stylex.props(styles.rowText)}>
                      <p id="font-scale-label" {...stylex.props(styles.rowLabel)}>
                        Taille de l’interface
                      </p>
                      <p id="font-scale-hint" {...stylex.props(styles.rowHint)}>
                        Ajuste le texte de 90 % à 130 % sans redimensionner le canvas.
                      </p>
                    </div>
                    <div {...stylex.props(styles.sliderControl)}>
                      <input
                        id="ui-font-scale"
                        data-testid="font-scale"
                        type="range"
                        min={MIN_FONT_SCALE}
                        max={MAX_FONT_SCALE}
                        step={0.05}
                        value={preferences.fontScale}
                        aria-labelledby="font-scale-label"
                        aria-describedby="font-scale-hint"
                        {...stylex.props(styles.slider)}
                        onChange={(event) => onUpdate({ fontScale: Number(event.currentTarget.value) })}
                      />
                      <output htmlFor="ui-font-scale" {...stylex.props(styles.sliderValue)}>
                        {Math.round(preferences.fontScale * 100)} %
                      </output>
                    </div>
                  </div>
                </section>
                <section {...stylex.props(styles.group)} aria-labelledby="composition-heading">
                  <h3 id="composition-heading" {...stylex.props(styles.groupTitle)}>
                    Composition
                  </h3>
                  <div {...stylex.props(styles.segmented)}>
                    <Segment
                      active={preferences.interfaceMode === 'gallery'}
                      onClick={() => onUpdate({ interfaceMode: 'gallery' })}
                    >
                      Quiet Gallery
                    </Segment>
                    <Segment
                      active={preferences.interfaceMode === 'spatial'}
                      onClick={() => onUpdate({ interfaceMode: 'spatial' })}
                    >
                      Infinite Canvas
                    </Segment>
                  </div>
                </section>
              </Tabs.Panel>

              <Tabs.Panel value="interface" {...stylex.props(styles.panel)}>
                <h2 {...stylex.props(styles.panelTitle)}>Interface</h2>
                <p {...stylex.props(styles.panelIntro)}>
                  Gardez uniquement les commandes utiles à votre façon de travailler. La barre et l’inspecteur
                  restent ancrés ; le dock spatial est flottant. Le raccourci{' '}
                  <span data-testid="preferences-open-shortcut">
                    {fixedShortcutDisplayLabel('preferences', macPlatform)}
                  </span>{' '}
                  rouvre toujours ce panneau.
                </p>
                <section aria-labelledby="preset-heading">
                  <h3 id="preset-heading" {...stylex.props(styles.groupTitle)}>
                    Point de départ
                  </h3>
                  <div {...stylex.props(styles.segmented)}>
                    <Segment
                      active={chromePresetIsActive(preferences, 'minimal')}
                      testId="preferences-preset-minimal"
                      onClick={() => onApplyChromePreset('minimal')}
                    >
                      Minimal
                    </Segment>
                    <Segment
                      active={chromePresetIsActive(preferences, 'imageOnly')}
                      testId="preferences-preset-image-only"
                      onClick={() => onApplyChromePreset('imageOnly')}
                    >
                      Image seule
                    </Segment>
                    <Segment
                      active={chromePresetIsActive(preferences, 'balanced')}
                      testId="preferences-preset-balanced"
                      onClick={() => onApplyChromePreset('balanced')}
                    >
                      Complet
                    </Segment>
                  </div>
                </section>
                <section {...stylex.props(styles.group)} aria-label="Éléments de l’interface">
                  <ToggleRow
                    id="pref-toolbar"
                    label="Barre d’outils"
                    hint="Modes de vue, dossier, zoom et préférences."
                    checked={preferences.toolbarVisible}
                    onCheckedChange={(toolbarVisible) => onUpdate({ toolbarVisible })}
                  />
                  <ToggleRow
                    id="pref-status"
                    label="Barre d’état"
                    hint="Santé du moteur, progression et raccourcis de panneaux."
                    checked={preferences.statusBarVisible}
                    onCheckedChange={(statusBarVisible) => onUpdate({ statusBarVisible })}
                  />
                  <ToggleRow
                    id="pref-sidebar"
                    label="Bibliothèque latérale"
                    hint="Sources, filtres et collections."
                    checked={preferences.sidebarVisible}
                    onCheckedChange={(sidebarVisible) => onUpdate({ sidebarVisible })}
                  />
                  <ToggleRow
                    id="pref-inspector"
                    label="Inspecteur"
                    hint="Métadonnées, classement et retouche."
                    checked={preferences.inspectorVisible}
                    onCheckedChange={(inspectorVisible) => onUpdate({ inspectorVisible })}
                  />
                  <ToggleRow
                    id="pref-dock"
                    label="Dock flottant Infinite"
                    hint="Contrôles centraux de la composition spatiale."
                    checked={preferences.spatialDockVisible}
                    onCheckedChange={(spatialDockVisible) => onUpdate({ spatialDockVisible })}
                  />
                  <ToggleRow
                    id="pref-collections"
                    label="Collections"
                    hint="Affiche la section Bibliothèque dans le rail."
                    checked={preferences.collectionsVisible}
                    onCheckedChange={(collectionsVisible) => onUpdate({ collectionsVisible })}
                  />
                  <ToggleRow
                    id="pref-favorites"
                    label="Favoris"
                    hint="Affiche le filtre et l’action cœur dans l’inspecteur."
                    checked={preferences.favoritesVisible}
                    onCheckedChange={(favoritesVisible) => onUpdate({ favoritesVisible })}
                  />
                </section>
              </Tabs.Panel>

              <Tabs.Panel value="controls" {...stylex.props(styles.panel)}>
                <h2 {...stylex.props(styles.panelTitle)}>Contrôles</h2>
                <p {...stylex.props(styles.panelIntro)}>
                  Les outils restent optionnels ; la navigation et le rendu natif continuent de fonctionner
                  quand ils sont masqués.
                </p>
                <ToggleRow
                  id="pref-auto-hide-photo-controls"
                  label="Commandes Photo discrètes"
                  hint="La navigation, la pellicule et le dock s’effacent hors survol. Le clavier les révèle toujours."
                  checked={preferences.autoHidePhotoControls}
                  onCheckedChange={(autoHidePhotoControls) => onUpdate({ autoHidePhotoControls })}
                />
                <ToggleRow
                  id="pref-keep-view"
                  label="Conserver le zoom"
                  hint="Garde l’échelle et le centre d’une photo à l’autre. Sinon chaque image reprend Ajuster ou Remplir."
                  checked={preferences.keepView}
                  onCheckedChange={(keepView) => onUpdate({ keepView })}
                />
                <ToggleRow
                  id="pref-fit-upscale-small"
                  label="Agrandir les petites images"
                  hint="Ajuster étire une image plus petite que la fenêtre. Sinon elle reste à 100 %."
                  checked={preferences.fitUpscaleSmall}
                  onCheckedChange={(fitUpscaleSmall) => onUpdate({ fitUpscaleSmall })}
                />
                <ToggleRow
                  id="pref-wrap-folder"
                  label="Boucler le dossier"
                  hint="Passe de la dernière image à la première, y compris pendant le diaporama."
                  checked={preferences.wrapFolder}
                  onCheckedChange={(wrapFolder) => onUpdate({ wrapFolder })}
                />
                <ToggleRow
                  id="pref-slideshow-shuffle"
                  label="Diaporama aléatoire"
                  hint="Chaque image suivante est tirée au sort dans le dossier."
                  checked={preferences.slideshowShuffle}
                  onCheckedChange={(slideshowShuffle) => onUpdate({ slideshowShuffle })}
                />
                <div {...stylex.props(styles.row)}>
                  <div {...stylex.props(styles.rowText)}>
                    <p id="slideshow-interval-label" {...stylex.props(styles.rowLabel)}>
                      Intervalle du diaporama
                    </p>
                    <p id="slideshow-interval-hint" {...stylex.props(styles.rowHint)}>
                      Durée d’affichage de chaque image. Raccourci S.
                    </p>
                  </div>
                </div>
                <div
                  aria-labelledby="slideshow-interval-label"
                  aria-describedby="slideshow-interval-hint"
                  {...stylex.props(styles.segmented)}
                >
                  {SLIDESHOW_INTERVALS_MS.map((intervalMs: SlideshowIntervalMs) => (
                    <Segment
                      key={intervalMs}
                      active={preferences.slideshowIntervalMs === intervalMs}
                      testId={`pref-slideshow-interval-${intervalMs}`}
                      onClick={() => onUpdate({ slideshowIntervalMs: intervalMs })}
                    >
                      {slideshowIntervalLabel(intervalMs)}
                    </Segment>
                  ))}
                </div>
                <ToggleRow
                  id="pref-photo-counter"
                  label="Compteur n / N"
                  hint="Affiche la position dans le dossier en Focus."
                  checked={preferences.photoCounterVisible}
                  onCheckedChange={(photoCounterVisible) => onUpdate({ photoCounterVisible })}
                />
                <ToggleRow
                  id="pref-photo-filmstrip"
                  label="Images voisines"
                  hint="Rail des photos autour de l’image en cours. La vignette apparaît quand l’aperçu est en cache ; sinon, le nom."
                  checked={preferences.photoFilmstripVisible}
                  onCheckedChange={(photoFilmstripVisible) => onUpdate({ photoFilmstripVisible })}
                />
                <div {...stylex.props(styles.row)}>
                  <div {...stylex.props(styles.rowText)}>
                    <p id="photo-background-label" {...stylex.props(styles.rowLabel)}>
                      Fond Photo
                    </p>
                    <p id="photo-background-hint" {...stylex.props(styles.rowHint)}>
                      Derrière l’image en Photo et en comparaison. Le damier révèle la transparence.
                    </p>
                  </div>
                </div>
                <div
                  aria-labelledby="photo-background-label"
                  aria-describedby="photo-background-hint"
                  {...stylex.props(styles.segmented)}
                >
                  {PHOTO_BACKGROUNDS.map((background: PhotoBackground) => (
                    <Segment
                      key={background}
                      active={preferences.photoBackground === background}
                      testId={`pref-photo-background-${background}`}
                      onClick={() => onUpdate({ photoBackground: background })}
                    >
                      {PHOTO_BACKGROUND_LABELS[background]}
                    </Segment>
                  ))}
                </div>
                <ToggleRow
                  id="pref-editing"
                  label="Options de retouche"
                  hint="Recadrage et redressement non destructifs."
                  checked={preferences.editingControlsVisible}
                  onCheckedChange={(editingControlsVisible) => onUpdate({ editingControlsVisible })}
                />
                <ToggleRow
                  id="pref-rotation"
                  label="Icônes de rotation"
                  hint="Masque seulement les boutons gauche et droite."
                  checked={preferences.rotationControlsVisible}
                  onCheckedChange={(rotationControlsVisible) => onUpdate({ rotationControlsVisible })}
                />
                <ToggleRow
                  id="pref-zoom-controls"
                  label="Boutons de zoom"
                  hint="Affiche zoomer et dézoomer dans la barre ou le dock."
                  checked={preferences.zoomControlsVisible}
                  onCheckedChange={(zoomControlsVisible) => onUpdate({ zoomControlsVisible })}
                />
                <div {...stylex.props(styles.row)}>
                  <div {...stylex.props(styles.rowText)}>
                    <p id="wheel-action-label" {...stylex.props(styles.rowLabel)}>
                      Molette
                    </p>
                    <p id="wheel-action-hint" {...stylex.props(styles.rowHint)}>
                      En Photo, en comparaison et sur le Canvas. Ctrl+molette et le pincement zooment
                      toujours. La grille continue de défiler.
                    </p>
                  </div>
                </div>
                <div
                  aria-labelledby="wheel-action-label"
                  aria-describedby="wheel-action-hint"
                  {...stylex.props(styles.segmented)}
                >
                  {WHEEL_ACTIONS.map((action) => (
                    <Segment
                      key={action}
                      active={preferences.wheelAction === action}
                      testId={`pref-wheel-${action}`}
                      onClick={() => onUpdate({ wheelAction: action })}
                    >
                      {WHEEL_ACTION_LABELS[action]}
                    </Segment>
                  ))}
                </div>
                <div {...stylex.props(styles.row)}>
                  <div {...stylex.props(styles.rowText)}>
                    <p id="zoom-sensitivity-label" {...stylex.props(styles.rowLabel)}>
                      Sensibilité du zoom
                    </p>
                    <p id="zoom-sensitivity-hint" {...stylex.props(styles.rowHint)}>
                      Ajuste la molette et le pincement entre 50 % et 200 %.
                    </p>
                  </div>
                  <div {...stylex.props(styles.sliderControl)}>
                    <input
                      id="zoom-sensitivity"
                      data-testid="zoom-sensitivity"
                      type="range"
                      min={0.5}
                      max={2}
                      step={0.1}
                      value={preferences.zoomSensitivity}
                      aria-labelledby="zoom-sensitivity-label"
                      aria-describedby="zoom-sensitivity-hint"
                      {...stylex.props(styles.slider)}
                      onChange={(event) => onUpdate({ zoomSensitivity: Number(event.currentTarget.value) })}
                    />
                    <output htmlFor="zoom-sensitivity" {...stylex.props(styles.sliderValue)}>
                      {Math.round(preferences.zoomSensitivity * 100)} %
                    </output>
                  </div>
                </div>
              </Tabs.Panel>

              <Tabs.Panel value="storage" {...stylex.props(styles.panel)}>
                <h2 {...stylex.props(styles.panelTitle)}>Stockage</h2>
                <p {...stylex.props(styles.panelIntro)}>
                  Les aperçus décodés restent sur cet ordinateur jusqu’à la limite choisie. Un dossier sur un
                  volume réseau n’est jamais écrit dans ce cache.
                </p>
                <section {...stylex.props(styles.group)} aria-labelledby="cache-budget-heading">
                  <h3 id="cache-budget-heading" {...stylex.props(styles.groupTitle)}>
                    Cache des aperçus
                  </h3>
                  <p {...stylex.props(styles.groupHint)}>
                    Défaut 2 GiB. Les paliers sont 512 MiB, 2 GiB et 8 GiB.
                  </p>
                  <div aria-label="Budget du cache des aperçus" {...stylex.props(styles.segmented)}>
                    {cacheBudgetLabels.map(([budgetMib, label]) => (
                      <Segment
                        key={budgetMib}
                        active={preferences.previewCacheBudgetMib === budgetMib}
                        testId={`pref-cache-budget-${budgetMib}`}
                        onClick={() => onUpdate({ previewCacheBudgetMib: budgetMib })}
                      >
                        {label}
                      </Segment>
                    ))}
                  </div>
                </section>
              </Tabs.Panel>

              <Tabs.Panel value="shortcuts" {...stylex.props(styles.panel)}>
                <h2 {...stylex.props(styles.panelTitle)}>Raccourcis</h2>
                <p {...stylex.props(styles.panelIntro)}>
                  Cliquez sur une touche puis saisissez la nouvelle combinaison. Échap annule
                  l’enregistrement.
                </p>
                <button
                  type="button"
                  data-testid="shortcut-preset-zeiger"
                  {...stylex.props(styles.textAction)}
                  onClick={() =>
                    onUpdate({ shortcutBindings: ZEIGER_SHORTCUT_BINDINGS, autoHidePhotoControls: true })
                  }
                >
                  Navigation Zeiger · WASD, Q/E, virgule/point
                </button>
                <p {...stylex.props(styles.groupHint)}>
                  Ce profil remplace les raccourcis personnalisés et active les commandes Photo discrètes. Les
                  chiffres restent réservés au classement ; Ajuster / 100 % / Remplir utilisent{' '}
                  {macPlatform ? '⌘' : 'Ctrl'}0 / 1 / 2. Comparer passe à Maj+C, le diaporama à Maj+S.
                </p>
                <section aria-label="Raccourcis personnalisables">
                  <Input
                    type="search"
                    aria-label="Rechercher un raccourci"
                    placeholder="Rechercher une action ou une touche…"
                    data-testid="shortcut-search"
                    value={shortcutQuery}
                    {...stylex.props(styles.search)}
                    onFocus={() => setRecording(null)}
                    onValueChange={setShortcutQuery}
                  />
                  <output {...stylex.props(styles.groupHint)}>
                    {visibleShortcutActions.length === 0
                      ? 'Aucun raccourci ne correspond à cette recherche.'
                      : `${visibleShortcutActions.length} ${visibleShortcutActions.length === 1 ? 'action' : 'actions'}`}
                  </output>
                  {visibleShortcutActions.map((action) => {
                    const { label, hint } = EDITABLE_SHORTCUT_REGISTRY[action];
                    return (
                      <div key={action} {...stylex.props(styles.row)}>
                        <div {...stylex.props(styles.rowText)}>
                          <p {...stylex.props(styles.rowLabel)}>{label}</p>
                          <p id={`shortcut-hint-${action}`} {...stylex.props(styles.rowHint)}>
                            {hint}
                          </p>
                        </div>
                        <button
                          type="button"
                          data-testid={`shortcut-${action}`}
                          aria-label={`Modifier le raccourci ${label}`}
                          aria-describedby={`shortcut-hint-${action}${shortcutIssues.some((issue) => issue.action === action) ? ` shortcut-issue-${action}` : ''}`}
                          aria-pressed={recording === action}
                          {...stylex.props(styles.shortcut, recording === action && styles.recording)}
                          onClick={() => {
                            setRecording(action);
                            setShortcutError(null);
                          }}
                        >
                          {recording === action
                            ? 'Saisissez…'
                            : shortcutDisplayLabel(preferences.shortcutBindings[action], macPlatform)}
                        </button>
                      </div>
                    );
                  })}
                </section>
                {shortcutIssues.length > 0 ? (
                  <section
                    aria-label="Raccourcis à corriger"
                    data-testid="shortcut-binding-issues"
                    {...stylex.props(styles.inlineError)}
                  >
                    <p>Ces raccourcis sont conservés mais désactivés. Choisissez une autre combinaison :</p>
                    <ul>
                      {shortcutIssues.map((issue) => (
                        <li key={issue.action} id={`shortcut-issue-${issue.action}`}>
                          {issue.label} : déjà utilisé pour « {issue.reason} ».
                        </li>
                      ))}
                    </ul>
                  </section>
                ) : null}
                {shortcutError ? (
                  <p role="alert" {...stylex.props(styles.inlineError)}>
                    {shortcutError}
                  </p>
                ) : null}
                <button
                  type="button"
                  {...stylex.props(styles.textAction)}
                  onClick={() => onUpdate({ shortcutBindings: DEFAULT_SHORTCUT_BINDINGS })}
                >
                  Réinitialiser les raccourcis
                </button>
              </Tabs.Panel>
            </Tabs.Root>

            <footer {...stylex.props(styles.footer)}>
              <button
                type="button"
                data-testid="preferences-reset"
                {...stylex.props(styles.textAction)}
                onClick={onReset}
              >
                Rétablir tous les réglages
              </button>
              <span {...stylex.props(styles.headerSpacer)} />
              <output aria-live="polite" {...stylex.props(styles.saved)}>
                Enregistré automatiquement
              </output>
              <Dialog.Close data-testid="preferences-done" {...stylex.props(styles.done)}>
                Terminé
              </Dialog.Close>
            </footer>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
