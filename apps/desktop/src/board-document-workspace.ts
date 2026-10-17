import type {
  BoardDocumentStatus,
  BoardDocumentSummary,
  BoardOperationPayload,
  BoardGestureResult,
  BoardSizePayload,
  BoardUiCommand,
  BoardNoteCommand,
  ViewportBoardSelectionResult,
  ViewportBoardSelectionPayload,
  ViewportBoardContext,
} from '@infinite-viewer/contracts';
import {
  applyBoardDocument,
  listBoardDocuments,
  readBoardDocument,
  leaveBoardDocument,
  BoardCommandRejected,
  BoardRevisionConflict,
} from './services/board-document-service';
import { selectViewportBoard } from './services/viewport-service';
import { readBoardSizeContext, resizeBoardSelection, cancelBoardSize } from './services/board-size-service';

interface DocumentIO {
  list: typeof listBoardDocuments;
  read: typeof readBoardDocument;
  apply: typeof applyBoardDocument;
  uuid: () => string;
  leave?: typeof leaveBoardDocument;
  selection?: typeof selectViewportBoard;
  sizeContext?: typeof readBoardSizeContext;
  resize?: typeof resizeBoardSelection;
  cancelSize?: typeof cancelBoardSize;
}
export interface BoardWorkspaceSnapshot {
  readonly selection: ViewportBoardSelectionResult | null;
  readonly documents: ReadonlyArray<BoardDocumentSummary>;
  readonly active: BoardDocumentStatus | null;
  readonly next: string | null;
  readonly busy: boolean;
  readonly loaded: boolean;
  readonly error: string | null;
  readonly retryable: boolean;
}
const message = (cause: unknown) =>
  cause instanceof Error ? cause.message : 'Le document est indisponible.';
/** Chrome/session only: never holds geometry, camera or per-frame state. */
export class BoardDocumentWorkspace {
  private state: BoardWorkspaceSnapshot = {
    selection: null,
    documents: [],
    active: null,
    next: null,
    busy: false,
    loaded: false,
    error: null,
    retryable: false,
  };
  private listeners = new Set<() => void>();
  private pending: BoardOperationPayload | null = null;
  private pendingGestureRetry: (() => Promise<void>) | null = null;
  private pendingGestureCancel: (() => Promise<void>) | null = null;
  private selectionIntent = 0;
  private selectionRead: string | null = null;
  constructor(
    private readonly io: DocumentIO = {
      list: listBoardDocuments,
      read: readBoardDocument,
      apply: applyBoardDocument,
      uuid: () => crypto.randomUUID(),
      leave: leaveBoardDocument,
    },
  ) {}
  getSnapshot = () => this.state;
  acceptSelection = (selection: ViewportBoardSelectionResult) => {
    const doc = this.state.active;
    if (
      doc &&
      doc.boardId.toLowerCase() === selection.boardId.toLowerCase() &&
      doc.revision === selection.revision
    )
      this.update({ selection });
  };
  readSelection = async (context: ViewportBoardContext) => {
    const key = `${context.boardId}:${context.revision}`;
    if (this.selectionRead === key) return;
    this.selectionRead = key;
    const intent = this.selectionIntent;
    try {
      const selection = await (this.io.selection ?? selectViewportBoard)({
        boardContext: context,
        action: { type: 'read' },
      });
      if (intent === this.selectionIntent) this.acceptSelection(selection);
    } catch {
      /* Selection commands report user-facing errors; a superseded scene read is harmless. */
    } finally {
      if (this.selectionRead === key) this.selectionRead = null;
    }
  };
  select = async (action: ViewportBoardSelectionPayload['action']) => {
    const doc = this.state.active;
    if (!doc || this.state.busy || this.pending || this.pendingGestureRetry) return;
    const intent = ++this.selectionIntent;
    try {
      const selection = await (this.io.selection ?? selectViewportBoard)({
        boardContext: { boardId: doc.boardId, revision: doc.revision },
        action,
      });
      if (intent === this.selectionIntent) this.acceptSelection(selection);
    } catch {
      if (intent === this.selectionIntent)
        this.update({ error: 'La sélection du moodboard n’a pas pu être actualisée. Réessayez.' });
    }
  };
  resizeSelection = async (direction: BoardSizePayload['direction']) => {
    const doc = this.state.active;
    if (
      !doc ||
      this.state.busy ||
      this.pending ||
      this.pendingGestureRetry ||
      !this.state.selection?.selectedCount
    )
      return;
    this.gestureBusy();
    let payload: BoardSizePayload;
    try {
      const context = await (this.io.sizeContext ?? readBoardSizeContext)({
        boardId: doc.boardId,
        revision: doc.revision,
      });
      payload = { context, interactionId: this.io.uuid(), direction };
    } catch (cause) {
      this.update({ busy: false, error: message(cause) });
      return;
    }
    const cancel = async () => {
      await (this.io.cancelSize ?? cancelBoardSize)(payload);
    };
    const retry = async () => {
      this.gestureBusy();
      try {
        this.gestureResult(await (this.io.resize ?? resizeBoardSelection)(payload));
      } catch {
        this.gestureError(retry, cancel);
      }
    };
    await retry();
  };
  gestureBusy = () => this.update({ busy: true, error: null });
  gestureResult = (result: BoardGestureResult) => {
    this.pendingGestureRetry = null;
    this.pendingGestureCancel = null;
    const doc = result.document;
    if (doc && this.state.active?.boardId === doc.boardId && doc.revision >= this.state.active.revision) {
      this.selectionIntent += 1;
      this.update({
        active: doc,
        documents: this.remember(doc),
        selection:
          result.selection?.boardId === doc.boardId && result.selection.revision === doc.revision
            ? result.selection
            : null,
        busy: false,
        error: null,
        retryable: false,
      });
    } else if (
      !doc &&
      result.selection &&
      this.state.active?.boardId === result.selection.boardId &&
      this.state.active.revision === result.selection.revision
    ) {
      this.selectionIntent += 1;
      this.update({ selection: result.selection, busy: false, error: null, retryable: false });
    } else this.update({ busy: false, error: null, retryable: false });
  };
  gestureError = (retry: (() => Promise<void>) | null, cancel: () => Promise<void>) => {
    this.pendingGestureCancel = retry ? cancel : null;
    this.pendingGestureRetry = retry;
    this.update({
      busy: false,
      error: 'La transformation n’a pas pu être confirmée. Réessayez.',
      retryable: retry !== null,
    });
  };
  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
  private update(patch: Partial<BoardWorkspaceSnapshot>) {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((listener) => listener());
  }
  private remember(doc: BoardDocumentSummary) {
    return [doc, ...this.state.documents.filter((row) => row.boardId !== doc.boardId)];
  }
  async refresh(more = false): Promise<void> {
    if (this.state.busy) return;
    this.update({ busy: true, error: this.pending ? this.state.error : null });
    try {
      if (this.pendingGestureCancel) {
        try {
          await this.pendingGestureCancel();
          this.pendingGestureCancel = null;
          this.pendingGestureRetry = null;
          this.update({ retryable: false });
        } catch (cause) {
          // A native write can still own this gesture. Inspection is safe, but its
          // retained retry and the mutation/navigation barrier must remain intact.
          this.update({ error: message(cause) });
        }
      }
      const page = await this.io.list(more ? this.state.next : null);
      const documents = more
        ? [
            ...this.state.documents,
            ...page.documents.filter(
              (row) => !this.state.documents.some((old) => old.boardId === row.boardId),
            ),
          ]
        : page.documents;
      // An uncertain write keeps its exact envelope; refreshing cannot silently discard it.
      const boardId = this.pending?.boardId ?? this.state.active?.boardId;
      const active = boardId ? await this.io.read(boardId) : null;
      this.update({
        documents,
        active: active?.deleted ? null : active,
        next: page.nextAfterId,
        loaded: true,
      });
    } catch (cause) {
      this.update({ error: message(cause), loaded: true });
    } finally {
      this.update({ busy: false });
    }
  }
  async open(boardId: string): Promise<void> {
    if (this.state.busy || this.pending || this.pendingGestureRetry) return;
    this.update({ busy: true, error: null });
    try {
      if (this.state.active && this.state.active.boardId !== boardId)
        await this.io.leave?.(this.state.active.boardId);
      const doc = await this.io.read(boardId);
      if (doc.deleted) throw new Error('Ce moodboard a été retiré.');
      this.selectionIntent += 1;
      this.update({ active: doc, documents: this.remember(doc), selection: null });
    } catch (cause) {
      this.update({ error: message(cause) });
    } finally {
      this.update({ busy: false });
    }
  }
  close = async () => {
    if (this.state.busy || this.pending || this.pendingGestureRetry || !this.state.active) return;
    const previous = this.state.active;
    this.selectionIntent += 1;
    // Stop issuing scene requests for this document before native departure I/O.
    this.update({ busy: true, error: null, active: null, selection: null });
    try {
      await this.io.leave?.(previous.boardId);
    } catch (cause) {
      const current = await this.io.read(previous.boardId).catch(() => previous);
      this.update({ active: current, documents: this.remember(current), error: message(cause) });
    } finally {
      this.update({ busy: false });
    }
  };
  reportSceneError = () =>
    this.update({ error: 'L’affichage du moodboard n’a pas pu démarrer. Actualisez pour réessayer.' });
  async command(command: BoardUiCommand, boardId = this.state.active?.boardId): Promise<boolean> {
    if (this.state.busy || this.pending || this.pendingGestureRetry) return false;
    // A note draft is based on a specific revision. Never refresh it to a newer
    // revision through the generic command path, which would permit lost updates.
    if (typeof command === 'object' && 'EditNodes' in command) {
      this.update({ error: new BoardCommandRejected('invalidRequest').message });
      return false;
    }
    return this.submitCommand(command, boardId);
  }
  async editNote(command: BoardNoteCommand, context: ViewportBoardContext): Promise<boolean> {
    if (this.state.busy || this.pending || this.pendingGestureRetry) return false;
    const active = this.state.active;
    if (
      !active ||
      active.deleted ||
      active.boardId.toLowerCase() !== context.boardId.toLowerCase() ||
      active.revision !== context.revision
    ) {
      this.update({ error: new BoardRevisionConflict().message });
      return false;
    }
    return this.submitCommand(command, active.boardId, context.revision);
  }
  private async submitCommand(
    command: BoardUiCommand,
    boardId: string | undefined,
    expectedRevision?: number,
  ): Promise<boolean> {
    const creating = typeof command === 'object' && 'CreateDocument' in command;
    const id = creating ? this.io.uuid() : boardId;
    if (!id) return false;
    this.update({ busy: true, error: null });
    try {
      // Own every nested ID/filter/sort before the first asynchronous read or departure.
      const captured = structuredClone(command);
      if (creating && this.state.active) await this.io.leave?.(this.state.active.boardId);
      const current = creating || expectedRevision !== undefined ? null : await this.io.read(id);
      const payload = {
        boardId: id,
        expectedRevision: expectedRevision ?? current?.revision ?? 0,
        operationId: this.io.uuid(),
        command: captured,
      };
      this.pending = payload;
      return await this.commitPending();
    } catch (cause) {
      if (cause instanceof BoardCommandRejected) this.pending = null;
      this.update({ error: message(cause), retryable: this.pending !== null });
      return false;
    } finally {
      this.update({ busy: false });
    }
  }
  private async commitPending(): Promise<boolean> {
    if (!this.pending || this.pendingGestureRetry) return false;
    const result = await this.io.apply(this.pending);
    this.pending = null;
    this.selectionIntent += 1;
    this.update({
      active: result,
      documents: this.remember(result),
      retryable: false,
      error: null,
      selection: null,
    });
    return true;
  }
  async retry(): Promise<void> {
    if (this.pendingGestureRetry) {
      if (!this.state.busy) await this.pendingGestureRetry();
      return;
    }
    if (this.state.busy || !this.pending || this.pendingGestureRetry) return;
    this.update({ busy: true, error: null });
    try {
      await this.commitPending();
    } catch (cause) {
      // A refusal on retry cannot disprove an earlier commit whose receipt expired.
      this.update({
        error:
          cause instanceof BoardCommandRejected
            ? 'Le résultat initial ne peut pas être confirmé. L’action a peut-être été enregistrée. Actualisez pour inspecter le moodboard ; aucun nouvel ajout ne sera lancé automatiquement.'
            : message(cause),
        retryable: true,
      });
    } finally {
      this.update({ busy: false });
    }
  }
}
