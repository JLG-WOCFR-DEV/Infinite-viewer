import type {
  RenameExecutionResult,
  RenamePreviewEntry,
  RenamePreviewResult,
  RenameSelection,
} from '@atlas/contracts';
import { atlasTokens } from '@atlas/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Effect } from 'effect';
import { ArrowRight, Check, LoaderCircle, X } from 'lucide-react';
import { useEffect, useId, useRef, useState, type UIEvent } from 'react';

import {
  executeRenamePreview,
  isRetryableRenameExecutionError,
  prepareRenamePreview,
} from '../services/rename-service';

const DEFAULT_RENAME_TEMPLATE = '{name}-{seq:000}.{ext}';
const PREVIEW_ROW_HEIGHT = 44;
const PREVIEW_VIEWPORT_HEIGHT = 264;
const PREVIEW_OVERSCAN_ROWS = 5;

interface RenamePanelProps {
  readonly rootId: string;
  readonly selections: ReadonlyArray<RenameSelection>;
  readonly onClose: () => void;
  readonly onCompleted: (preview: RenamePreviewResult, result: RenameExecutionResult) => Promise<void>;
}

export interface RenamePreviewWindow {
  readonly start: number;
  readonly end: number;
  readonly paddingTop: number;
  readonly paddingBottom: number;
}

export function calculateRenamePreviewWindow(
  entryCount: number,
  scrollTop: number,
  viewportHeight = PREVIEW_VIEWPORT_HEIGHT,
): RenamePreviewWindow {
  const boundedCount = Math.max(Math.trunc(entryCount), 0);
  const firstVisible = Math.floor(Math.max(scrollTop, 0) / PREVIEW_ROW_HEIGHT);
  const visibleRows = Math.ceil(Math.max(viewportHeight, 1) / PREVIEW_ROW_HEIGHT);
  const start = Math.max(firstVisible - PREVIEW_OVERSCAN_ROWS, 0);
  const end = Math.min(firstVisible + visibleRows + PREVIEW_OVERSCAN_ROWS, boundedCount);
  return {
    start,
    end,
    paddingTop: start * PREVIEW_ROW_HEIGHT,
    paddingBottom: Math.max((boundedCount - end) * PREVIEW_ROW_HEIGHT, 0),
  };
}

const styles = stylex.create({
  root: {
    height: '100%',
    minHeight: 0,
    display: 'grid',
    gridTemplateRows: 'auto auto minmax(0, 1fr) auto',
    overflow: 'hidden',
    backgroundColor: 'transparent',
  },
  header: {
    minHeight: 46,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '8px 8px 4px 12px',
  },
  titleGroup: {
    minWidth: 0,
    flex: 1,
  },
  title: {
    margin: 0,
    color: atlasTokens.text,
    fontSize: 12,
    fontWeight: 650,
    lineHeight: 1.3,
  },
  subtitle: {
    margin: '2px 0 0',
    color: atlasTokens.textMuted,
    fontSize: 11,
    lineHeight: 1.35,
  },
  iconButton: {
    width: 30,
    height: 30,
    display: 'grid',
    placeItems: 'center',
    padding: 0,
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    cursor: 'pointer',
    ':hover': {
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  form: {
    display: 'grid',
    gap: 7,
    padding: '10px 12px 12px',
  },
  label: {
    color: atlasTokens.textMuted,
    fontSize: 11,
    fontWeight: 650,
  },
  input: {
    width: '100%',
    minWidth: 0,
    height: 34,
    padding: '0 1px',
    border: 0,
    borderBottom: `1px solid ${atlasTokens.border}`,
    borderRadius: 0,
    outline: 0,
    backgroundColor: 'transparent',
    color: atlasTokens.text,
    fontFamily: atlasTokens.fontMono,
    fontSize: 11,
    ':focus': {
      borderBottomColor: atlasTokens.focus,
    },
    ':disabled': {
      opacity: 0.55,
    },
  },
  help: {
    margin: 0,
    color: atlasTokens.textMuted,
    fontSize: 11,
    lineHeight: 1.45,
  },
  preview: {
    minHeight: 0,
    display: 'grid',
    gridTemplateRows: 'auto minmax(0, 1fr)',
    padding: '0 12px',
  },
  previewHeader: {
    display: 'flex',
    alignItems: 'baseline',
    justifyContent: 'space-between',
    gap: 8,
    padding: '8px 0 6px',
    color: atlasTokens.textMuted,
    fontSize: 11,
  },
  previewCount: {
    color: atlasTokens.text,
    fontVariantNumeric: 'tabular-nums',
  },
  previewList: {
    minHeight: 0,
    maxHeight: PREVIEW_VIEWPORT_HEIGHT,
    overflowY: 'auto',
    scrollbarWidth: 'thin',
    margin: 0,
    padding: 0,
    listStyle: 'none',
  },
  previewRows: {
    display: 'grid',
  },
  previewRow: {
    height: PREVIEW_ROW_HEIGHT,
    minWidth: 0,
    display: 'grid',
    gridTemplateColumns: 'minmax(0, 1fr) 16px minmax(0, 1fr)',
    alignItems: 'center',
    gap: 5,
    color: atlasTokens.text,
    fontSize: 11,
  },
  previewSource: {
    minWidth: 0,
    overflow: 'hidden',
    color: atlasTokens.textMuted,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  previewTarget: {
    minWidth: 0,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  previewArrow: {
    color: atlasTokens.textMuted,
  },
  emptyPreview: {
    alignSelf: 'start',
    margin: 0,
    padding: '18px 0',
    color: atlasTokens.textMuted,
    fontSize: 11,
    lineHeight: 1.5,
  },
  footer: {
    display: 'grid',
    gap: 8,
    padding: '10px 12px 12px',
  },
  status: {
    minHeight: 16,
    display: 'flex',
    alignItems: 'center',
    gap: 6,
    margin: 0,
    color: atlasTokens.textMuted,
    fontSize: 11,
    lineHeight: 1.4,
  },
  success: {
    color: atlasTokens.text,
  },
  warning: {
    color: atlasTokens.warning,
  },
  error: {
    color: atlasTokens.danger,
  },
  actionRow: {
    display: 'grid',
    gridTemplateColumns: '1fr 1fr',
    gap: 6,
  },
  action: {
    minHeight: 34,
    padding: '0 10px',
    border: 0,
    borderRadius: atlasTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: atlasTokens.textMuted,
    fontSize: 11,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      color: atlasTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${atlasTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  primaryAction: {
    color: atlasTokens.accentInk,
    fontWeight: 720,
    ':hover': {
      color: atlasTokens.accentInk,
      textDecoration: 'underline',
      textUnderlineOffset: 3,
    },
  },
  spinning: {
    animationName: stylex.keyframes({ to: { transform: 'rotate(360deg)' } }),
    animationDuration: '900ms',
    animationIterationCount: 'infinite',
    animationTimingFunction: 'linear',
    '@media (prefers-reduced-motion: reduce)': {
      animationDuration: '1ms',
      animationIterationCount: 1,
    },
  },
});

function displayError(error: unknown, fallback: string): string {
  return error instanceof Error && error.message.trim() ? error.message : fallback;
}

function RenamePreviewRows({ entries }: { readonly entries: ReadonlyArray<RenamePreviewEntry> }) {
  const [scrollTop, setScrollTop] = useState(0);
  const window = calculateRenamePreviewWindow(entries.length, scrollTop);
  const visibleEntries = entries.slice(window.start, window.end);

  const handleScroll = (event: UIEvent<HTMLOListElement>) => {
    setScrollTop(event.currentTarget.scrollTop);
  };

  return (
    <ol
      data-testid="rename-preview-list"
      {...stylex.props(styles.previewList, styles.previewRows)}
      aria-label="Aperçu exhaustif des nouveaux noms"
      onScroll={handleScroll}
      style={{ paddingBlockStart: window.paddingTop, paddingBlockEnd: window.paddingBottom }}
    >
      {visibleEntries.map((entry, index) => (
        <li
          key={entry.locationKey}
          data-testid="rename-preview-row"
          {...stylex.props(styles.previewRow)}
          aria-posinset={window.start + index + 1}
          aria-setsize={entries.length}
          title={`${entry.sourceName} → ${entry.targetName}`}
        >
          <bdi dir="auto" {...stylex.props(styles.previewSource)}>
            {entry.sourceName}
          </bdi>
          <ArrowRight size={12} aria-hidden="true" {...stylex.props(styles.previewArrow)} />
          <bdi dir="auto" {...stylex.props(styles.previewTarget)}>
            {entry.targetName}
          </bdi>
        </li>
      ))}
    </ol>
  );
}

export function RenamePanel({ rootId, selections, onClose, onCompleted }: RenamePanelProps) {
  const inputId = useId();
  const helpId = `${inputId}-help`;
  const inputRef = useRef<HTMLInputElement>(null);
  const [template, setTemplate] = useState(DEFAULT_RENAME_TEMPLATE);
  const [preview, setPreview] = useState<RenamePreviewResult | null>(null);
  const [result, setResult] = useState<RenameExecutionResult | null>(null);
  const [busy, setBusy] = useState<'preview' | 'execute' | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refreshWarning, setRefreshWarning] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const requestGenerationRef = useRef(0);
  const operationLockRef = useRef<'preview' | 'execute' | null>(null);
  const verifiedContextRef = useRef<string | null>(null);
  const contextFingerprint = `${rootId}\n${selections
    .map((selection) => `${selection.assetId}:${selection.locationKey}`)
    .join('\n')}`;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      requestGenerationRef.current += 1;
    };
  }, []);

  useEffect(() => {
    inputRef.current?.focus({ preventScroll: true });
  }, []);

  const handleTemplateChange = (value: string) => {
    requestGenerationRef.current += 1;
    setTemplate(value);
    verifiedContextRef.current = null;
    setPreview(null);
    setResult(null);
    setError(null);
    setRefreshWarning(null);
  };

  const handlePreview = async () => {
    if (!template.trim() || operationLockRef.current || result) return;
    operationLockRef.current = 'preview';
    const generation = requestGenerationRef.current + 1;
    requestGenerationRef.current = generation;
    setBusy('preview');
    setError(null);
    setRefreshWarning(null);
    try {
      const nextPreview = await Effect.runPromise(
        prepareRenamePreview({ rootId, template, selections: [...selections] }),
      );
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      verifiedContextRef.current = contextFingerprint;
      setPreview(nextPreview);
    } catch (cause: unknown) {
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      verifiedContextRef.current = null;
      setPreview(null);
      setError(displayError(cause, 'L’aperçu ne peut pas être préparé.'));
    } finally {
      operationLockRef.current = null;
      if (mountedRef.current && requestGenerationRef.current === generation) setBusy(null);
    }
  };

  const handleExecute = async () => {
    if (!preview || operationLockRef.current || result || verifiedContextRef.current !== contextFingerprint) {
      return;
    }
    operationLockRef.current = 'execute';
    const generation = requestGenerationRef.current + 1;
    requestGenerationRef.current = generation;
    setBusy('execute');
    setError(null);
    setRefreshWarning(null);
    try {
      const execution = await Effect.runPromise(executeRenamePreview(preview));
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      setResult(execution);
      try {
        await onCompleted(preview, execution);
      } catch {
        if (mountedRef.current && requestGenerationRef.current === generation) {
          setRefreshWarning('Renommage terminé. Rouvrez le dossier pour actualiser les noms affichés.');
        }
      }
    } catch (cause: unknown) {
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      if (isRetryableRenameExecutionError(cause)) {
        setError(
          `${displayError(cause, 'La réponse du renommage a été perdue.')} Réessayez pour reprendre exactement cette opération.`,
        );
      } else {
        verifiedContextRef.current = null;
        setPreview(null);
        setError(
          `${displayError(cause, 'Le renommage n’a pas pu être terminé.')} Vérifiez à nouveau les fichiers avant de recommencer.`,
        );
      }
    } finally {
      operationLockRef.current = null;
      if (mountedRef.current && requestGenerationRef.current === generation) setBusy(null);
    }
  };

  const canClose = busy !== 'execute';
  const countLabel = selections.length.toLocaleString('fr-FR');

  useEffect(() => {
    const handleEscape = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      if (canClose) onClose();
    };
    window.addEventListener('keydown', handleEscape, true);
    return () => window.removeEventListener('keydown', handleEscape, true);
  }, [canClose, onClose]);

  return (
    <section
      data-testid="rename-panel"
      {...stylex.props(styles.root)}
      aria-labelledby={inputId + '-title'}
      aria-busy={busy !== null}
    >
      <header {...stylex.props(styles.header)}>
        <div {...stylex.props(styles.titleGroup)}>
          <h2 id={inputId + '-title'} {...stylex.props(styles.title)}>
            Renommer {countLabel} image{selections.length > 1 ? 's' : ''}
          </h2>
          <p {...stylex.props(styles.subtitle)}>Aucune modification avant confirmation</p>
        </div>
        <button
          type="button"
          data-testid="rename-close"
          {...stylex.props(styles.iconButton)}
          aria-label="Fermer le renommage"
          disabled={!canClose}
          onClick={onClose}
        >
          <X size={15} aria-hidden="true" />
        </button>
      </header>

      <div {...stylex.props(styles.form)}>
        <label htmlFor={inputId} {...stylex.props(styles.label)}>
          Modèle de nom
        </label>
        <input
          id={inputId}
          ref={inputRef}
          data-testid="rename-template"
          {...stylex.props(styles.input)}
          value={template}
          maxLength={4_096}
          spellCheck={false}
          aria-describedby={helpId}
          disabled={busy !== null || result !== null}
          onChange={(event) => handleTemplateChange(event.currentTarget.value)}
        />
        <p id={helpId} {...stylex.props(styles.help)}>
          Variables : {'{name}'}, {'{seq:000}'}, {'{date}'}, {'{width}'}, {'{height}'}, {'{ext}'}
        </p>
      </div>

      <div {...stylex.props(styles.preview)}>
        {preview ? (
          <>
            <div {...stylex.props(styles.previewHeader)}>
              <span>Aperçu complet</span>
              <span data-testid="rename-preview-count" {...stylex.props(styles.previewCount)}>
                {preview.entryCount.toLocaleString('fr-FR')}
              </span>
            </div>
            <RenamePreviewRows entries={preview.entries} />
          </>
        ) : (
          <p {...stylex.props(styles.emptyPreview)}>
            Vérifiez le modèle pour afficher tous les noms avant de toucher aux fichiers.
          </p>
        )}
      </div>

      <footer {...stylex.props(styles.footer)}>
        {result ? (
          <output data-testid="rename-complete" {...stylex.props(styles.status, styles.success)}>
            <Check size={12} aria-hidden="true" />
            {result.renamedCount.toLocaleString('fr-FR')} fichier
            {result.renamedCount > 1 ? 's' : ''} renommé{result.renamedCount > 1 ? 's' : ''}
          </output>
        ) : null}
        {busy ? (
          <output aria-live="polite" {...stylex.props(styles.status)}>
            <LoaderCircle size={12} aria-hidden="true" {...stylex.props(styles.spinning)} />
            {busy === 'preview' ? 'Vérification des fichiers…' : 'Renommage en cours…'}
          </output>
        ) : null}
        {refreshWarning ? (
          <output {...stylex.props(styles.status, styles.warning)}>{refreshWarning}</output>
        ) : null}
        {error ? (
          <p data-testid="rename-error" role="alert" {...stylex.props(styles.status, styles.error)}>
            {error}
          </p>
        ) : null}
        <div {...stylex.props(styles.actionRow)}>
          <button type="button" {...stylex.props(styles.action)} disabled={!canClose} onClick={onClose}>
            {result ? 'Fermer' : 'Annuler'}
          </button>
          {preview && !result ? (
            <button
              type="button"
              data-testid="rename-confirm"
              {...stylex.props(styles.action, styles.primaryAction)}
              disabled={busy !== null}
              onClick={() => void handleExecute()}
            >
              Renommer {countLabel} fichier{selections.length > 1 ? 's' : ''}
            </button>
          ) : (
            <button
              type="button"
              data-testid="rename-preview"
              {...stylex.props(styles.action, !result && styles.primaryAction)}
              disabled={!template.trim() || busy !== null || result !== null}
              onClick={() => void handlePreview()}
            >
              Vérifier
            </button>
          )}
        </div>
      </footer>
    </section>
  );
}
