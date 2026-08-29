import type {
  RenameExecutionResult,
  RenameOperationReport,
  RenameOperationReportEntry,
  RenameOperationSummary,
  RenamePreviewEntry,
  RenamePreviewResult,
  RenameResumeResult,
  RenameSelection,
} from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Effect, Either } from 'effect';
import { ArrowRight, Check, LoaderCircle, X } from 'lucide-react';
import { useEffect, useId, useRef, useState, type UIEvent } from 'react';

import {
  executeRenamePreview,
  executeRenameResume,
  getRenameOperationReport,
  isInvalidatingRenameResumeError,
  isRetryableRenameExecutionError,
  isRetryableRenameResumeError,
  prepareRenamePreview,
  prepareRenameResume,
  prepareRenameUndoPreview,
} from '../services/rename-service';

const DEFAULT_RENAME_TEMPLATE = '{name}-{seq:000}.{ext}';
const PREVIEW_ROW_HEIGHT = 44;
const PREVIEW_VIEWPORT_HEIGHT = 264;
const PREVIEW_OVERSCAN_ROWS = 5;

type RenameBusyState = 'preview' | 'execute' | 'undoPreview' | 'undoExecute' | 'resume';

interface RenamePanelProps {
  readonly rootId: string;
  readonly selections: ReadonlyArray<RenameSelection>;
  readonly historyOperation?: RenameOperationSummary & {
    readonly availableAction: 'undo' | 'resume' | 'reviewRoot';
  };
  readonly onClose: () => void;
  readonly onCompleted: (
    preview: RenamePreviewResult,
    result: RenameExecutionResult,
    kind: 'forward' | 'undo',
  ) => Promise<void>;
  readonly onResumeCompleted: (result: RenameResumeResult) => Promise<void>;
  readonly onResumeInvalidated: (rootId: string, operationId: string) => Promise<void>;
  readonly onExecutionLost?: () => Promise<void>;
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
  undoRoot: {
    gridTemplateRows: 'auto minmax(0, 1fr) auto',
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
    color: viewerTokens.text,
    fontSize: 12,
    fontWeight: 650,
    lineHeight: 1.3,
  },
  subtitle: {
    margin: '2px 0 0',
    color: viewerTokens.textMuted,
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
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    cursor: 'pointer',
    ':hover': {
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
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
    color: viewerTokens.textMuted,
    fontSize: 11,
    fontWeight: 650,
  },
  input: {
    width: '100%',
    minWidth: 0,
    height: 34,
    padding: '0 1px',
    border: 0,
    borderBottom: `1px solid ${viewerTokens.border}`,
    borderRadius: 0,
    outline: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
    fontSize: 11,
    ':focus': {
      borderBottomColor: viewerTokens.focus,
    },
    ':disabled': {
      opacity: 0.55,
    },
  },
  help: {
    margin: 0,
    color: viewerTokens.textMuted,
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
    color: viewerTokens.textMuted,
    fontSize: 11,
  },
  previewCount: {
    color: viewerTokens.text,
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
    color: viewerTokens.text,
    fontSize: 11,
  },
  reportRow: {
    gridTemplateColumns: 'minmax(0, 1fr) 16px minmax(0, 1fr) auto',
  },
  reportState: {
    color: viewerTokens.textMuted,
    fontSize: 10,
    fontVariantNumeric: 'tabular-nums',
    whiteSpace: 'nowrap',
  },
  previewSource: {
    minWidth: 0,
    overflow: 'hidden',
    color: viewerTokens.textMuted,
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
    color: viewerTokens.textMuted,
  },
  emptyPreview: {
    alignSelf: 'start',
    margin: 0,
    padding: '18px 0',
    color: viewerTokens.textMuted,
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
    color: viewerTokens.textMuted,
    fontSize: 11,
    lineHeight: 1.4,
  },
  success: {
    color: viewerTokens.text,
  },
  warning: {
    color: viewerTokens.warning,
  },
  error: {
    color: viewerTokens.danger,
  },
  actionRow: {
    display: 'grid',
    gridTemplateColumns: '1fr 1fr',
    gap: 6,
  },
  singleAction: {
    gridColumn: '1 / -1',
  },
  action: {
    minHeight: 34,
    padding: '0 10px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: 11,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.45,
      cursor: 'default',
    },
  },
  primaryAction: {
    color: viewerTokens.accentInk,
    fontWeight: 720,
    ':hover': {
      color: viewerTokens.accentInk,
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

function RenamePreviewRows({
  entries,
  ariaLabel,
}: {
  readonly entries: ReadonlyArray<RenamePreviewEntry>;
  readonly ariaLabel: string;
}) {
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
      aria-label={ariaLabel}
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

const RENAME_REPORT_STATE_LABELS: Readonly<Record<RenameOperationReportEntry['state'], string>> = {
  planned: 'En attente',
  staged: 'Mis en sûreté',
  published: 'Publié',
  catalogued: 'Catalogué',
  rollingBack: 'Restauration',
  rolledBack: 'Restauré',
  completed: 'Terminé',
  cancelled: 'Annulé',
  needsAttention: 'À vérifier',
};

function RenameReportRows({ entries }: { readonly entries: ReadonlyArray<RenameOperationReportEntry> }) {
  const [scrollTop, setScrollTop] = useState(0);
  const window = calculateRenamePreviewWindow(entries.length, scrollTop);
  const visibleEntries = entries.slice(window.start, window.end);

  return (
    <ol
      data-testid="rename-report-list"
      {...stylex.props(styles.previewList, styles.previewRows)}
      aria-label="Rapport exhaustif des lignes du renommage"
      onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
      style={{ paddingBlockStart: window.paddingTop, paddingBlockEnd: window.paddingBottom }}
    >
      {visibleEntries.map((entry, index) => (
        <li
          key={entry.locationKey}
          data-testid="rename-report-row"
          {...stylex.props(styles.previewRow, styles.reportRow)}
          aria-posinset={window.start + index + 1}
          aria-setsize={entries.length}
          title={`${entry.sourceName} → ${entry.targetName} — ${RENAME_REPORT_STATE_LABELS[entry.state]}`}
        >
          <bdi dir="auto" {...stylex.props(styles.previewSource)}>
            {entry.sourceName}
          </bdi>
          <ArrowRight size={12} aria-hidden="true" {...stylex.props(styles.previewArrow)} />
          <bdi dir="auto" {...stylex.props(styles.previewTarget)}>
            {entry.targetName}
          </bdi>
          <span {...stylex.props(styles.reportState, entry.attentionRequired && styles.warning)}>
            {RENAME_REPORT_STATE_LABELS[entry.state]}
          </span>
        </li>
      ))}
    </ol>
  );
}

export function RenamePanel({
  rootId,
  selections,
  historyOperation,
  onClose,
  onCompleted,
  onResumeCompleted,
  onResumeInvalidated,
  onExecutionLost,
}: RenamePanelProps) {
  const inputId = useId();
  const helpId = `${inputId}-help`;
  const inputRef = useRef<HTMLInputElement>(null);
  const titleRef = useRef<HTMLHeadingElement>(null);
  const [template, setTemplate] = useState(DEFAULT_RENAME_TEMPLATE);
  const [preview, setPreview] = useState<RenamePreviewResult | null>(null);
  const [result, setResult] = useState<RenameExecutionResult | null>(null);
  const [undoPreview, setUndoPreview] = useState<RenamePreviewResult | null>(null);
  const [undoResult, setUndoResult] = useState<RenameExecutionResult | null>(null);
  const [resumeToken, setResumeToken] = useState<string | null>(null);
  const [resumeResult, setResumeResult] = useState<RenameResumeResult | null>(null);
  const [operationReport, setOperationReport] = useState<RenameOperationReport | null>(null);
  const [reportLoading, setReportLoading] = useState(false);
  const [reportError, setReportError] = useState<string | null>(null);
  const [busy, setBusy] = useState<RenameBusyState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refreshWarning, setRefreshWarning] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const requestGenerationRef = useRef(0);
  const operationLockRef = useRef<RenameBusyState | null>(null);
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
    if (historyOperation) {
      titleRef.current?.focus({ preventScroll: true });
    } else {
      inputRef.current?.focus({ preventScroll: true });
    }
  }, [historyOperation]);

  useEffect(() => {
    let current = true;
    setOperationReport(null);
    setReportError(null);
    if (!historyOperation) {
      setReportLoading(false);
      return () => {
        current = false;
      };
    }
    setReportLoading(true);
    void Effect.runPromise(getRenameOperationReport({ rootId, operationId: historyOperation.operationId }))
      .then((report) => {
        if (!current) return;
        setOperationReport(report);
        if (!report) setReportError('Le rapport détaillé de cette opération n’est plus disponible.');
      })
      .catch((cause: unknown) => {
        if (current) setReportError(displayError(cause, 'Le rapport détaillé ne peut pas être chargé.'));
      })
      .finally(() => {
        if (current) setReportLoading(false);
      });
    return () => {
      current = false;
    };
  }, [historyOperation, rootId]);

  const handleTemplateChange = (value: string) => {
    requestGenerationRef.current += 1;
    setTemplate(value);
    verifiedContextRef.current = null;
    setPreview(null);
    setResult(null);
    setUndoPreview(null);
    setUndoResult(null);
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
      try {
        await onCompleted(preview, execution, 'forward');
      } catch {
        if (mountedRef.current && requestGenerationRef.current === generation) {
          setRefreshWarning('Renommage terminé. Rouvrez le dossier pour actualiser les noms affichés.');
        }
      }
      if (mountedRef.current && requestGenerationRef.current === generation) setResult(execution);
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
      try {
        await onExecutionLost?.();
      } catch {
        /* History refresh must not hide the execute error. */
      }
    } finally {
      operationLockRef.current = null;
      if (mountedRef.current && requestGenerationRef.current === generation) setBusy(null);
    }
  };

  const handleUndoPreview = async () => {
    const completedOperationId = result?.operationId ?? historyOperation?.operationId;
    const expectedEntryCount = historyOperation?.entryCount ?? preview?.entryCount;
    if (
      !completedOperationId ||
      !expectedEntryCount ||
      historyOperation?.availableAction === 'reviewRoot' ||
      undoPreview ||
      undoResult ||
      operationLockRef.current
    ) {
      return;
    }
    operationLockRef.current = 'undoPreview';
    const generation = requestGenerationRef.current + 1;
    requestGenerationRef.current = generation;
    setBusy('undoPreview');
    setError(null);
    setRefreshWarning(null);
    try {
      const nextPreview = await Effect.runPromise(
        prepareRenameUndoPreview(
          { rootId, completedOperationId },
          preview ? { expectedEntryCount, completedPreview: preview } : { expectedEntryCount },
        ),
      );
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      setUndoPreview(nextPreview);
    } catch (cause: unknown) {
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      setError(displayError(cause, 'L’aperçu de rétablissement ne peut pas être préparé.'));
    } finally {
      operationLockRef.current = null;
      if (mountedRef.current && requestGenerationRef.current === generation) setBusy(null);
    }
  };

  const handleUndoExecute = async () => {
    if (!undoPreview || operationLockRef.current || undoResult) return;
    operationLockRef.current = 'undoExecute';
    const generation = requestGenerationRef.current + 1;
    requestGenerationRef.current = generation;
    setBusy('undoExecute');
    setError(null);
    setRefreshWarning(null);
    try {
      const execution = await Effect.runPromise(executeRenamePreview(undoPreview));
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      try {
        await onCompleted(undoPreview, execution, 'undo');
      } catch {
        if (mountedRef.current && requestGenerationRef.current === generation) {
          setRefreshWarning('Rétablissement terminé. Rouvrez le dossier pour actualiser les noms affichés.');
        }
      }
      if (mountedRef.current && requestGenerationRef.current === generation) setUndoResult(execution);
    } catch (cause: unknown) {
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      if (isRetryableRenameExecutionError(cause)) {
        setError(
          `${displayError(cause, 'La réponse du rétablissement a été perdue.')} Réessayez pour reprendre exactement cette opération.`,
        );
      } else {
        setUndoPreview(null);
        setError(
          `${displayError(cause, 'Les noms n’ont pas pu être rétablis.')} Vérifiez à nouveau les fichiers avant de recommencer.`,
        );
      }
    } finally {
      operationLockRef.current = null;
      if (mountedRef.current && requestGenerationRef.current === generation) setBusy(null);
    }
  };

  const handleResume = async () => {
    if (historyOperation?.availableAction !== 'resume' || operationLockRef.current || resumeResult) {
      return;
    }
    operationLockRef.current = 'resume';
    const generation = requestGenerationRef.current + 1;
    requestGenerationRef.current = generation;
    setBusy('resume');
    setError(null);
    setRefreshWarning(null);
    try {
      let token = resumeToken;
      if (!token) {
        const preparedOutcome = await Effect.runPromise(
          Effect.either(
            prepareRenameResume({
              rootId,
              operationId: historyOperation.operationId,
              revision: historyOperation.revision,
            }),
          ),
        );
        if (Either.isLeft(preparedOutcome)) throw preparedOutcome.left;
        const prepared = preparedOutcome.right;
        if (!mountedRef.current || requestGenerationRef.current !== generation) return;
        token = prepared.resumeToken;
        setResumeToken(token);
      }
      const resumedOutcome = await Effect.runPromise(
        Effect.either(
          executeRenameResume(
            {
              rootId,
              operationId: historyOperation.operationId,
              revision: historyOperation.revision,
              resumeToken: token,
            },
            historyOperation.entryCount,
          ),
        ),
      );
      if (Either.isLeft(resumedOutcome)) throw resumedOutcome.left;
      const resumed = resumedOutcome.right;
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      try {
        await onResumeCompleted(resumed);
      } catch {
        if (mountedRef.current && requestGenerationRef.current === generation) {
          setRefreshWarning('Reprise terminée. Rouvrez le dossier pour actualiser les noms affichés.');
        }
      }
      if (mountedRef.current && requestGenerationRef.current === generation) setResumeResult(resumed);
    } catch (cause: unknown) {
      if (!mountedRef.current || requestGenerationRef.current !== generation) return;
      if (isRetryableRenameResumeError(cause)) {
        setError(`${displayError(cause, 'La réponse de la reprise a été perdue.')} Réessayez.`);
      } else {
        setResumeToken(null);
        if (isInvalidatingRenameResumeError(cause)) {
          await onResumeInvalidated(rootId, historyOperation.operationId);
        } else {
          setError(displayError(cause, 'Le renommage interrompu ne peut pas être repris.'));
        }
      }
    } finally {
      operationLockRef.current = null;
      if (mountedRef.current && requestGenerationRef.current === generation) setBusy(null);
    }
  };

  const handleUndoBack = () => {
    requestGenerationRef.current += 1;
    setUndoPreview(null);
    setError(null);
    setRefreshWarning(null);
  };

  const canClose = busy !== 'execute' && busy !== 'undoExecute' && busy !== 'resume';
  const historyMode = historyOperation !== undefined;
  const reviewMode = historyOperation?.availableAction === 'reviewRoot';
  const resumeMode = historyOperation?.availableAction === 'resume';
  const itemCount = undoPreview?.entryCount ?? historyOperation?.entryCount ?? selections.length;
  const countLabel = itemCount.toLocaleString('fr-FR');
  const undoMode =
    historyOperation?.availableAction === 'undo' || undoPreview !== null || undoResult !== null;
  const nonDraftMode = historyMode || undoMode;
  const activePreview = undoPreview ?? preview;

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
      {...stylex.props(styles.root, nonDraftMode && styles.undoRoot)}
      aria-labelledby={inputId + '-title'}
      aria-busy={busy !== null || reportLoading}
    >
      <header {...stylex.props(styles.header)}>
        <div {...stylex.props(styles.titleGroup)}>
          <h2
            id={inputId + '-title'}
            ref={titleRef}
            data-testid="rename-panel-title"
            tabIndex={historyMode ? -1 : undefined}
            {...stylex.props(styles.title)}
          >
            {resumeMode
              ? 'Reprendre le renommage interrompu'
              : reviewMode
                ? 'Renommage à vérifier'
                : `${undoMode ? 'Rétablir' : 'Renommer'} ${countLabel} ${
                    undoMode ? `nom${itemCount > 1 ? 's' : ''}` : `image${itemCount > 1 ? 's' : ''}`
                  }`}
          </h2>
          <p {...stylex.props(styles.subtitle)}>
            {resumeMode
              ? `${countLabel} fichier${itemCount > 1 ? 's' : ''} concerné${itemCount > 1 ? 's' : ''}`
              : reviewMode
                ? `${countLabel} fichier${itemCount > 1 ? 's' : ''} concerné${itemCount > 1 ? 's' : ''}`
                : undoResult
                  ? 'Noms d’origine restaurés'
                  : 'Aucune modification avant confirmation'}
          </p>
        </div>
        <button
          type="button"
          data-testid="rename-close"
          {...stylex.props(styles.iconButton)}
          aria-label={
            reviewMode
              ? 'Fermer le statut du renommage'
              : resumeMode
                ? 'Fermer la reprise du renommage'
                : undoMode
                  ? 'Fermer le rétablissement des noms'
                  : 'Fermer le renommage'
          }
          disabled={!canClose}
          onClick={onClose}
        >
          <X size={15} aria-hidden="true" />
        </button>
      </header>

      {!nonDraftMode ? (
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
      ) : null}

      <div {...stylex.props(styles.preview)}>
        {activePreview ? (
          <>
            <div {...stylex.props(styles.previewHeader)}>
              <span>{undoMode ? 'Aperçu du rétablissement' : 'Aperçu complet'}</span>
              <span data-testid="rename-preview-count" {...stylex.props(styles.previewCount)}>
                {activePreview.entryCount.toLocaleString('fr-FR')}
              </span>
            </div>
            <RenamePreviewRows
              entries={activePreview.entries}
              ariaLabel={
                undoMode
                  ? 'Aperçu exhaustif des noms d’origine à rétablir'
                  : 'Aperçu exhaustif des nouveaux noms'
              }
            />
          </>
        ) : operationReport ? (
          <>
            <div {...stylex.props(styles.previewHeader)}>
              <span>{operationReport.attentionRequired ? 'Rapport à vérifier' : 'Rapport du journal'}</span>
              <span data-testid="rename-report-count" {...stylex.props(styles.previewCount)}>
                {operationReport.entryCount.toLocaleString('fr-FR')}
              </span>
            </div>
            <RenameReportRows entries={operationReport.entries} />
          </>
        ) : reportLoading ? (
          <p data-testid="rename-report-loading" aria-live="polite" {...stylex.props(styles.emptyPreview)}>
            Chargement du rapport détaillé…
          </p>
        ) : reportError ? (
          <output data-testid="rename-report-error" {...stylex.props(styles.emptyPreview)}>
            {reportError}
          </output>
        ) : (
          <p {...stylex.props(styles.emptyPreview)}>
            {reviewMode
              ? 'Le journal de renommage signale une opération qui demande une vérification manuelle.'
              : resumeMode
                ? 'Cette opération confirmée a été interrompue. Reprenez-la pour laisser le moteur terminer ou restaurer les noms en sécurité.'
                : historyOperation
                  ? 'Préparez l’aperçu des noms d’origine avant de confirmer leur rétablissement.'
                  : 'Vérifiez le modèle pour afficher tous les noms avant de toucher aux fichiers.'}
          </p>
        )}
      </div>

      <footer {...stylex.props(styles.footer)}>
        {result && !undoMode ? (
          <output
            data-testid="rename-complete"
            aria-live="polite"
            {...stylex.props(styles.status, styles.success)}
          >
            <Check size={12} aria-hidden="true" />
            {result.renamedCount.toLocaleString('fr-FR')} fichier
            {result.renamedCount > 1 ? 's' : ''} renommé{result.renamedCount > 1 ? 's' : ''}
          </output>
        ) : null}
        {undoResult ? (
          <output
            data-testid="rename-undo-complete"
            aria-live="polite"
            {...stylex.props(styles.status, styles.success)}
          >
            <Check size={12} aria-hidden="true" />
            {undoResult.renamedCount.toLocaleString('fr-FR')} nom
            {undoResult.renamedCount > 1 ? 's' : ''} d’origine rétabli
            {undoResult.renamedCount > 1 ? 's' : ''}
          </output>
        ) : null}
        {resumeResult ? (
          <output
            data-testid="rename-resume-complete"
            aria-live="polite"
            {...stylex.props(
              styles.status,
              resumeResult.state === 'needsAttention' ? styles.warning : styles.success,
            )}
          >
            {resumeResult.state === 'completed'
              ? 'Renommage terminé'
              : resumeResult.state === 'rolledBack'
                ? 'Noms d’origine restaurés'
                : resumeResult.state === 'cancelled'
                  ? 'Renommage annulé'
                  : 'Renommage à vérifier'}
          </output>
        ) : null}
        {busy ? (
          <output aria-live="polite" {...stylex.props(styles.status)}>
            <LoaderCircle size={12} aria-hidden="true" {...stylex.props(styles.spinning)} />
            {busy === 'preview'
              ? 'Vérification des fichiers…'
              : busy === 'execute'
                ? 'Renommage en cours…'
                : busy === 'undoPreview'
                  ? 'Vérification des noms d’origine…'
                  : busy === 'undoExecute'
                    ? 'Rétablissement…'
                    : 'Reprise…'}
          </output>
        ) : null}
        {refreshWarning ? (
          <output aria-live="polite" {...stylex.props(styles.status, styles.warning)}>
            {refreshWarning}
          </output>
        ) : null}
        {error ? (
          <p data-testid="rename-error" role="alert" {...stylex.props(styles.status, styles.error)}>
            {error}
          </p>
        ) : null}
        <div {...stylex.props(styles.actionRow)}>
          {resumeResult ? (
            <button type="button" {...stylex.props(styles.action, styles.singleAction)} onClick={onClose}>
              Fermer
            </button>
          ) : resumeMode ? (
            <>
              <button type="button" {...stylex.props(styles.action)} disabled={!canClose} onClick={onClose}>
                Fermer
              </button>
              <button
                type="button"
                data-testid="rename-resume-confirm"
                {...stylex.props(styles.action, styles.primaryAction)}
                disabled={busy !== null}
                onClick={() => void handleResume()}
              >
                {error && resumeToken ? 'Réessayer' : 'Reprendre'}
              </button>
            </>
          ) : reviewMode ? (
            <button type="button" {...stylex.props(styles.action, styles.singleAction)} onClick={onClose}>
              Fermer
            </button>
          ) : undoResult ? (
            <button type="button" {...stylex.props(styles.action, styles.singleAction)} onClick={onClose}>
              Fermer
            </button>
          ) : undoPreview ? (
            <>
              <button
                type="button"
                {...stylex.props(styles.action)}
                disabled={!canClose}
                onClick={handleUndoBack}
              >
                Retour
              </button>
              <button
                type="button"
                data-testid="rename-undo-confirm"
                {...stylex.props(styles.action, styles.primaryAction)}
                disabled={busy !== null}
                onClick={() => void handleUndoExecute()}
              >
                {error ? 'Reprendre' : `Rétablir ${countLabel} nom${itemCount > 1 ? 's' : ''}`}
              </button>
            </>
          ) : result || historyOperation?.availableAction === 'undo' ? (
            <>
              <button type="button" {...stylex.props(styles.action)} disabled={!canClose} onClick={onClose}>
                Fermer
              </button>
              <button
                type="button"
                data-testid="rename-undo-preview"
                {...stylex.props(styles.action, styles.primaryAction)}
                disabled={busy !== null}
                onClick={() => void handleUndoPreview()}
              >
                Rétablir les noms
              </button>
            </>
          ) : (
            <>
              <button type="button" {...stylex.props(styles.action)} disabled={!canClose} onClick={onClose}>
                Annuler
              </button>
              {preview ? (
                <button
                  type="button"
                  data-testid="rename-confirm"
                  {...stylex.props(styles.action, styles.primaryAction)}
                  disabled={busy !== null}
                  onClick={() => void handleExecute()}
                >
                  {error ? 'Reprendre' : `Renommer ${countLabel} fichier${selections.length > 1 ? 's' : ''}`}
                </button>
              ) : (
                <button
                  type="button"
                  data-testid="rename-preview"
                  {...stylex.props(styles.action, styles.primaryAction)}
                  disabled={!template.trim() || busy !== null}
                  onClick={() => void handlePreview()}
                >
                  Vérifier
                </button>
              )}
            </>
          )}
        </div>
      </footer>
    </section>
  );
}
