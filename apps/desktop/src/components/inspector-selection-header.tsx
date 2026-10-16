import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { FilePenLine } from 'lucide-react';
import type { Ref } from 'react';

type RenameHistoryAction = 'resume' | 'undo' | 'reviewRoot' | 'reviewSourceQuery';

interface InspectorSelectionHeaderProps {
  readonly selectionLabelRef: Ref<HTMLParagraphElement>;
  readonly renameOpenTriggerRef: Ref<HTMLButtonElement>;
  readonly renameHistoryTriggerRef: Ref<HTMLButtonElement>;
  readonly renameAvailable: boolean;
  readonly historyAction: RenameHistoryAction | null | undefined;
  readonly onOpenRename: () => void;
  readonly onOpenRenameHistory: () => void;
}

const styles = stylex.create({
  section: {
    padding: '13px 12px 8px',
  },
  selectionHeader: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 8,
  },
  sectionLabel: {
    margin: 0,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 680,
    letterSpacing: '0.08em',
    textTransform: 'uppercase',
  },
  selectionAction: {
    minHeight: 24,
    display: 'inline-flex',
    alignItems: 'center',
    gap: 5,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    cursor: 'pointer',
    ':hover': {
      color: viewerTokens.text,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
    ':disabled': {
      opacity: 0.4,
      cursor: 'default',
    },
  },
  renameHistoryAction: {
    minHeight: 28,
    marginTop: 4,
    padding: 0,
    border: 0,
    backgroundColor: 'transparent',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeLabel,
    fontWeight: 650,
    cursor: 'pointer',
    ':hover': {
      color: viewerTokens.text,
      textDecoration: 'underline',
      textUnderlineOffset: 3,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 1,
    },
  },
});

const HISTORY_ACTION_CONTENT: Readonly<
  Record<RenameHistoryAction, { readonly testId: string; readonly label: string }>
> = {
  resume: {
    testId: 'rename-history-resume',
    label: 'Reprendre le renommage interrompu',
  },
  undo: {
    testId: 'rename-history-undo',
    label: 'Rétablir le dernier renommage',
  },
  reviewSourceQuery: {
    testId: 'rename-history-attention',
    label: 'Renommage à vérifier',
  },
  reviewRoot: {
    testId: 'rename-history-attention',
    label: 'Renommage à vérifier',
  },
};

export function InspectorSelectionHeader({
  selectionLabelRef,
  renameOpenTriggerRef,
  renameHistoryTriggerRef,
  renameAvailable,
  historyAction,
  onOpenRename,
  onOpenRenameHistory,
}: InspectorSelectionHeaderProps) {
  const historyContent = historyAction ? HISTORY_ACTION_CONTENT[historyAction] : null;

  return (
    <section {...stylex.props(styles.section)}>
      <div {...stylex.props(styles.selectionHeader)}>
        <p
          ref={selectionLabelRef}
          data-testid="inspector-selection-label"
          tabIndex={-1}
          {...stylex.props(styles.sectionLabel)}
        >
          Sélection
        </p>
        <button
          ref={renameOpenTriggerRef}
          type="button"
          data-testid="rename-open"
          {...stylex.props(styles.selectionAction)}
          disabled={!renameAvailable}
          onClick={onOpenRename}
        >
          <FilePenLine size={12} aria-hidden="true" /> Renommer
        </button>
      </div>
      {historyContent ? (
        <button
          ref={renameHistoryTriggerRef}
          type="button"
          data-testid={historyContent.testId}
          {...stylex.props(styles.renameHistoryAction)}
          onClick={onOpenRenameHistory}
        >
          {historyContent.label}
        </button>
      ) : null}
    </section>
  );
}
