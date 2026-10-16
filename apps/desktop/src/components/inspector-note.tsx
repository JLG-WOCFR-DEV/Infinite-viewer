import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { Effect } from 'effect';
import { useEffect, useId, useRef, useState } from 'react';

import { readAssetNote, setAssetNote } from '../services/library-service';

const styles = stylex.create({
  root: {
    margin: '0 12px 12px',
  },
  label: {
    margin: '0 0 6px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    fontWeight: 680,
    letterSpacing: '0.08em',
    textTransform: 'uppercase',
  },
  empty: {
    margin: 0,
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.4,
  },
  field: {
    display: 'block',
    width: '100%',
    minHeight: 32,
    margin: 0,
    padding: '6px 8px',
    resize: 'vertical',
    border: 0,
    borderRadius: viewerTokens.radiusSmall,
    backgroundColor: viewerTokens.surface,
    outline: 'none',
    color: viewerTokens.text,
    font: 'inherit',
    fontSize: viewerTokens.fontSizeLabel,
    lineHeight: 1.45,
    ':focus': {
      minHeight: 80,
    },
    ':focus-visible': {
      outline: `2px solid ${viewerTokens.focus}`,
      outlineOffset: 2,
    },
  },
  error: {
    display: 'block',
    margin: '6px 0 0',
    color: viewerTokens.danger,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.4,
  },
});

interface InspectorNoteProps {
  readonly onPersist?: (() => Promise<void>) | undefined;
  readonly assetId: string | null;
}

interface InspectorNoteState {
  readonly assetId: string | null;
  readonly draft: string;
  readonly ready: boolean;
  readonly error: string | null;
}

export function InspectorNote({ assetId, onPersist }: InspectorNoteProps) {
  const fieldId = useId();
  const savedNote = useRef('');
  const [noteState, setNoteState] = useState<InspectorNoteState>({
    assetId: null,
    draft: '',
    ready: false,
    error: null,
  });
  const matches = noteState.assetId === assetId;
  const draft = matches ? noteState.draft : '';
  const ready = matches ? noteState.ready : false;
  const error = matches ? noteState.error : null;

  useEffect(() => {
    if (!assetId) {
      savedNote.current = '';
      return undefined;
    }
    let cancelled = false;
    savedNote.current = '';
    void Effect.runPromise(readAssetNote(assetId)).then(
      (result) => {
        if (cancelled) return;
        const note = result.note ?? '';
        savedNote.current = note;
        setNoteState({ assetId, draft: note, ready: true, error: null });
      },
      (cause: unknown) => {
        if (cancelled) return;
        setNoteState({
          assetId,
          draft: '',
          ready: true,
          error: cause instanceof Error ? cause.message : String(cause),
        });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [assetId]);

  const persist = async () => {
    if (!assetId) return;
    const note = draft.trim() === '' ? null : draft;
    const comparable = note ?? '';
    if (comparable === savedNote.current) return;
    try {
      const result = await Effect.runPromise(setAssetNote({ assetId, note }));
      const persisted = result.note ?? '';
      savedNote.current = persisted;
      setNoteState({ assetId, draft: persisted, ready: true, error: null });
      await onPersist?.();
    } catch (cause: unknown) {
      setNoteState((current) => ({
        assetId,
        draft: current.assetId === assetId ? current.draft : '',
        ready: true,
        error: cause instanceof Error ? cause.message : String(cause),
      }));
    }
  };

  if (!assetId) {
    return (
      <div {...stylex.props(styles.root)}>
        <p {...stylex.props(styles.label)}>Note</p>
        <p data-testid="inspector-note-empty" {...stylex.props(styles.empty)}>
          Sélectionnez une image pour écrire une note.
        </p>
      </div>
    );
  }

  return (
    <div {...stylex.props(styles.root)}>
      <label htmlFor={fieldId} {...stylex.props(styles.label)}>
        Note
      </label>
      <textarea
        id={fieldId}
        data-testid="inspector-note"
        {...stylex.props(styles.field)}
        value={draft}
        rows={draft.length > 0 ? 3 : 1}
        maxLength={8_192}
        placeholder="Ajouter une note"
        spellCheck
        disabled={!ready}
        onChange={(event) => {
          const nextDraft = event.target.value;
          setNoteState((current) => ({
            assetId,
            draft: nextDraft,
            ready: current.assetId === assetId ? current.ready : false,
            error: current.assetId === assetId ? current.error : null,
          }));
        }}
        onBlur={() => {
          void persist();
        }}
        onKeyDown={(event) => {
          if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
            event.preventDefault();
            void persist();
          }
        }}
      />
      {error ? (
        <output data-testid="inspector-note-error" {...stylex.props(styles.error)}>
          {error}
        </output>
      ) : null}
    </div>
  );
}
