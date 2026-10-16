/* oxlint-disable jsx-a11y/no-noninteractive-tabindex -- Axe requires keyboard focus on both bounded scroll regions in this module. */
import { IconButton } from '@infinite-viewer/ui';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Eraser, Terminal, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import {
  countDiagnosticLevels,
  formatDiagnosticLine,
  formatDiagnosticTimestamp,
} from '../diagnostics/diagnostic-log';
import {
  diagnosticReportFileName,
  formatDiagnosticReport,
  type DiagnosticRuntimeSnapshot,
} from '../diagnostics/diagnostic-report';
import { formatDisplayedPreviewLine } from '../diagnostics/displayed-preview';
import { fixedShortcutDisplayLabel, isMacShortcutPlatform } from '../shortcut-bindings';
import { useDiagnosticLogStore } from '../stores/use-diagnostic-log-store';

interface DiagnosticConsoleProps {
  readonly snapshot: DiagnosticRuntimeSnapshot;
  readonly onClose: () => void;
}

const styles = stylex.create({
  root: {
    display: 'grid',
    gridTemplateRows: '40px auto auto minmax(0, 1fr)',
    minHeight: 0,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
  },
  header: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    padding: '0 10px',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeCaption,
    userSelect: 'none',
  },
  title: {
    color: viewerTokens.text,
    fontWeight: 650,
  },
  counts: {
    fontFamily: viewerTokens.fontMono,
  },
  danger: {
    color: viewerTokens.danger,
  },
  warning: {
    color: viewerTokens.warning,
  },
  spacer: {
    flex: 1,
  },
  hint: {
    color: viewerTokens.textMuted,
  },
  copied: {
    color: viewerTokens.accentInk,
  },
  exportButton: {
    minHeight: 28,
    padding: '0 10px',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.accent,
    color: viewerTokens.accentText,
    fontFamily: viewerTokens.fontSans,
    fontSize: viewerTokens.fontSizeLabel,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      backgroundColor: viewerTokens.accentStrong,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
  },
  list: {
    margin: 0,
    padding: '4px 10px 8px',
    overflow: 'auto',
    listStyle: 'none',
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.45,
  },
  row: {
    display: 'grid',
    gridTemplateColumns: '92px 52px minmax(64px, 88px) minmax(0, 1fr)',
    gap: 8,
    padding: '1px 0',
  },
  time: {
    color: viewerTokens.textMuted,
  },
  source: {
    color: viewerTokens.textMuted,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  message: {
    color: viewerTokens.text,
    whiteSpace: 'pre-wrap',
    overflowWrap: 'anywhere',
  },
  empty: {
    color: viewerTokens.textMuted,
    padding: '8px 0',
  },
  displayed: {
    margin: 0,
    padding: '8px 10px',
    borderTop: `1px solid ${viewerTokens.border}`,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.45,
    userSelect: 'text',
    overflowWrap: 'anywhere',
  },
  report: {
    margin: 0,
    padding: '8px 10px',
    borderTop: `1px solid ${viewerTokens.border}`,
    borderBottom: `1px solid ${viewerTokens.border}`,
    maxHeight: 168,
    overflow: 'auto',
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.45,
    userSelect: 'text',
    whiteSpace: 'pre-wrap',
    overflowWrap: 'anywhere',
  },
});

export function DiagnosticConsole({ snapshot, onClose }: DiagnosticConsoleProps) {
  const entries = useDiagnosticLogStore((state) => state.entries);
  const clear = useDiagnosticLogStore((state) => state.clear);
  const listRef = useRef<HTMLUListElement | null>(null);
  const [copyState, setCopyState] = useState<'idle' | 'copied' | 'failed'>('idle');
  const counts = useMemo(() => countDiagnosticLevels(entries), [entries]);
  const report = useMemo(() => formatDiagnosticReport(snapshot, entries), [entries, snapshot]);
  const displayedLine = useMemo(
    () => formatDisplayedPreviewLine(snapshot.probe?.displayed),
    [snapshot.probe?.displayed],
  );
  const shortcutHint = fixedShortcutDisplayLabel('diagnostics', isMacShortcutPlatform());

  useEffect(() => {
    const list = listRef.current;
    if (!list) return;
    list.scrollTop = list.scrollHeight;
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- entries is the invalidation signal that new log lines must scroll into view.
  }, [entries]);

  const handleExport = useCallback(async () => {
    const blob = new Blob([report], { type: 'text/plain;charset=utf-8' });
    const objectUrl = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = objectUrl;
    link.download = diagnosticReportFileName();
    link.click();
    URL.revokeObjectURL(objectUrl);
    try {
      await navigator.clipboard.writeText(report);
      setCopyState('copied');
    } catch {
      setCopyState('failed');
    }
  }, [report]);

  useEffect(() => {
    if (copyState === 'idle') return undefined;
    const timer = window.setTimeout(() => setCopyState('idle'), 2_000);
    return () => window.clearTimeout(timer);
  }, [copyState]);

  return (
    <section
      data-testid="atlas-diagnostic-console"
      aria-label="Journal de diagnostic"
      {...stylex.props(styles.root)}
    >
      <header {...stylex.props(styles.header)}>
        <Terminal size={12} aria-hidden="true" />
        <span {...stylex.props(styles.title)}>Journal</span>
        <span {...stylex.props(styles.counts)}>
          <span {...stylex.props(counts.errors > 0 && styles.danger)}>
            {counts.errors.toLocaleString('fr-FR')} err
          </span>
          {' · '}
          <span {...stylex.props(counts.warnings > 0 && styles.warning)}>
            {counts.warnings.toLocaleString('fr-FR')} warn
          </span>
          {' · '}
          {entries.length.toLocaleString('fr-FR')} lignes
        </span>
        <span {...stylex.props(styles.spacer)} />
        {copyState === 'copied' ? <span {...stylex.props(styles.copied)}>Copié</span> : null}
        {copyState === 'failed' ? (
          <span {...stylex.props(styles.danger)}>
            Presse-papiers refusé — sélectionnez le rapport ci-dessous
          </span>
        ) : null}
        <span data-testid="diagnostic-console-shortcut" {...stylex.props(styles.hint)}>
          {shortcutHint}
        </span>
        <button
          type="button"
          data-testid="diagnostic-console-copy"
          {...stylex.props(styles.exportButton)}
          onClick={() => void handleExport()}
        >
          Copier le rapport
        </button>
        <IconButton
          label="Effacer le journal"
          icon={<Eraser size={13} />}
          data-testid="diagnostic-console-clear"
          onClick={clear}
        />
        <IconButton
          label="Fermer le journal"
          icon={<X size={13} />}
          data-testid="diagnostic-console-close"
          onClick={onClose}
        />
      </header>
      <p
        data-testid="diagnostic-displayed-preview"
        aria-label="Résolution affichée"
        {...stylex.props(styles.displayed)}
      >
        {displayedLine}
      </p>
      <pre
        data-testid="diagnostic-console-report"
        aria-label="Rapport de diagnostic"
        tabIndex={0}
        {...stylex.props(styles.report)}
      >
        {report}
      </pre>
      <ul
        ref={listRef}
        data-testid="diagnostic-console-log"
        aria-label="Entrées du journal de diagnostic"
        tabIndex={0}
        {...stylex.props(styles.list)}
      >
        {entries.length === 0 ? (
          <li {...stylex.props(styles.empty)}>
            Aucune entrée. Les erreurs, avertissements et infos console apparaissent ici.
          </li>
        ) : (
          entries.map((entry) => (
            <li
              key={entry.id}
              data-testid="diagnostic-console-entry"
              data-level={entry.level}
              title={formatDiagnosticLine(entry)}
              {...stylex.props(styles.row)}
            >
              <span {...stylex.props(styles.time)}>{formatDiagnosticTimestamp(entry.atMs)}</span>
              <span
                {...stylex.props(
                  entry.level === 'error' && styles.danger,
                  entry.level === 'warn' && styles.warning,
                )}
              >
                {entry.level}
              </span>
              <span {...stylex.props(styles.source)}>{entry.source}</span>
              <span {...stylex.props(styles.message)}>{entry.message}</span>
            </li>
          ))
        )}
      </ul>
    </section>
  );
}
