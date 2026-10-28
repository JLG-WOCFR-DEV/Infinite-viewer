import type {
  BoardDocumentStatus,
  BoardCameraPublication,
  BoardDocumentSummary,
  BoardOperationPayload,
  BoardGestureResult,
  BoardSizePayload,
  BoardUiCommand,
  BoardNoteCommand,
  ViewportBoardSelectionResult,
  ViewportBoardSelectionPayload,
  ViewportBoardContext,
  BoardSessionIdentity,
  BoardSessionRefresh,
} from '@infinite-viewer/contracts';
import { sameSessionInstallation } from '@infinite-viewer/contracts';
import {
  applyBoardDocument,
  listBoardDocuments,
  readBoardDocument,
  leaveBoardDocument,
  BoardCommandRejected,
  BoardRevisionConflict,
  BoardCheckpointBlocked,
  retryBoardCheckpoint,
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
  retryCheckpoint?: typeof retryBoardCheckpoint;
}
export interface BoardWorkspaceSnapshot {
  readonly selection: ViewportBoardSelectionResult | null;
  readonly documents: ReadonlyArray<BoardDocumentSummary>;
  readonly active: BoardDocumentStatus | null;
  readonly next: string | null;
  readonly busy: boolean;
  readonly closing: boolean;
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
    closing: false,
    loaded: false,
    error: null,
    retryable: false,
  };
  private listeners = new Set<() => void>();
  private pending: BoardOperationPayload | null = null;
  private pendingOutcomeUncertain = false;
  private pendingCheckpoint: string | null = null;
  private pendingGestureRetry: (() => Promise<void>) | null = null;
  private pendingGestureCancel: (() => Promise<void>) | null = null;
  private pendingGestureCheckpoint: string | null = null;
  private selectionIntent = 0;
  private sessionRefreshOrder = 0;
  private pendingSelections = 0;
  private gestureGuards = new Set<symbol>();
  private sessionInstallation: BoardSessionIdentity | null = null;
  private selectionRead: string | null = null;
  private known = new Map<string, { document: BoardDocumentStatus; version: number }>();
  private observedVersion = 0;
  private cameraTargets = new Map<string, BoardCameraPublication>();
  private cameraReads = new Set<string>();
  private draftProtection: { confirm: () => Promise<boolean> } | null = null;
  private draftDecisionPending = false;
  private nativeClose: string | null = null;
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
  beginGesture = () => {
    const guard = Symbol('board-gesture');
    this.gestureGuards.add(guard);
    this.selectionIntent += 1;
    return () => {
      if (this.gestureGuards.delete(guard)) this.selectionIntent += 1;
    };
  };
  setSessionInstallation = (identity: BoardSessionIdentity | null) => {
    if (!sameSessionInstallation(this.sessionInstallation, identity)) {
      this.sessionInstallation = identity;
      this.selectionIntent += 1;
    }
  };
  prepareSessionRefresh = (identity: BoardSessionIdentity) => {
    if (
      !sameSessionInstallation(this.sessionInstallation, identity) ||
      this.state.active?.boardId.toLowerCase() !== identity.boardId.toLowerCase() ||
      this.state.busy ||
      this.state.closing ||
      this.pendingSelections > 0 ||
      this.gestureGuards.size > 0 ||
      this.pending ||
      this.pendingGestureRetry
    )
      return null;
    const intent = this.selectionIntent;
    const order = ++this.sessionRefreshOrder;
    return (reply: BoardSessionRefresh): boolean => {
      if (
        order !== this.sessionRefreshOrder ||
        intent !== this.selectionIntent ||
        this.pendingSelections > 0 ||
        this.gestureGuards.size > 0 ||
        this.pending ||
        this.pendingGestureRetry ||
        !sameSessionInstallation(this.sessionInstallation, identity) ||
        !sameSessionInstallation(reply.identity, identity) ||
        this.state.busy ||
        this.state.closing ||
        reply.document.deleted ||
        reply.document.boardId.toLowerCase() !== identity.boardId.toLowerCase() ||
        reply.selection.boardId.toLowerCase() !== identity.boardId.toLowerCase() ||
        reply.selection.revision !== reply.document.revision ||
        this.state.active?.boardId.toLowerCase() !== identity.boardId.toLowerCase() ||
        this.state.active.revision > reply.document.revision ||
        (this.known.get(identity.boardId.toLowerCase())?.document.revision ?? -1) > reply.document.revision
      )
        return false;
      const document = this.observe(reply.document);
      this.selectionIntent += 1;
      this.update({ active: document, documents: this.remember(document), selection: reply.selection });
      return true;
    };
  };
  setNativeClose = (id: string | null) => {
    this.nativeClose = id;
    if (this.state.closing !== (id !== null)) this.update({ closing: id !== null });
  };
  confirmNativeClose = async (id: string) => {
    if (this.nativeClose !== id) return false;
    const approved = await this.confirmDraftDeparture();
    return approved && this.nativeClose === id;
  };
  protectDraft = (confirm: () => Promise<boolean>) => {
    const protection = { confirm };
    this.draftProtection = protection;
    return () => {
      if (this.draftProtection === protection) this.draftProtection = null;
    };
  };
  private async confirmDraftDeparture(): Promise<boolean> {
    const protection = this.draftProtection;
    if (!protection) return true;
    if (this.draftDecisionPending) return false;
    this.draftDecisionPending = true;
    try {
      const approved = await protection.confirm();
      return approved && (this.draftProtection === null || this.draftProtection === protection);
    } catch {
      this.update({ error: 'Le brouillon est conservé. Revenez à la note pour continuer.' });
      return false;
    } finally {
      this.draftDecisionPending = false;
    }
  }
  acceptCameraPublication = (notice: BoardCameraPublication) => {
    const id = notice.boardId.toLowerCase();
    const previous = this.cameraTargets.get(id);
    if (previous && previous.revision >= notice.revision) return;
    this.cameraTargets.set(id, notice);
    if (this.applyCameraPublication(notice)) return;
    if (!this.cameraReads.has(id)) void this.reconcileCameraPublication(id);
  };
  private applyCameraPublication(notice: BoardCameraPublication): boolean {
    const current = this.known.get(notice.boardId.toLowerCase())?.document;
    if (current && current.revision >= notice.revision) return true;
    if (!current || current.revision !== notice.previousRevision) return false;
    this.publishDocument({ ...current, revision: notice.revision }, notice.selection);
    return true;
  }
  private async reconcileCameraPublication(id: string) {
    this.cameraReads.add(id);
    try {
      for (;;) {
        const requested = this.cameraTargets.get(id);
        if (!requested) return;
        // Only metadata is read, with one request and one coalesced target per document.
        // oxlint-disable-next-line eslint/no-await-in-loop -- Each completed read determines whether a newer publication requires another read.
        const read = await this.io.read(id);
        const current = this.observe(read);
        const latest = this.cameraTargets.get(id)!;
        if (current.revision >= latest.revision) {
          this.publishDocument(current, current.revision === latest.revision ? latest.selection : null);
          return;
        }
        if (this.applyCameraPublication(latest)) return;
        if (latest.revision <= requested.revision)
          throw new Error(
            'La révision du moodboard n’a pas pu être synchronisée. Actualisez pour réessayer.',
          );
      }
    } catch {
      if (this.state.active?.boardId.toLowerCase() === id || this.pending?.boardId.toLowerCase() === id)
        this.update({
          error: 'La révision du moodboard n’a pas pu être synchronisée. Actualisez pour réessayer.',
        });
    } finally {
      this.cameraReads.delete(id);
    }
  }
  reportPublicationError = () => this.update({ error: 'La synchronisation du moodboard est indisponible.' });
  private observe(doc: BoardDocumentStatus): BoardDocumentStatus {
    const id = doc.boardId.toLowerCase();
    const known = this.known.get(id);
    if (known && known.document.revision > doc.revision) return known.document;
    this.known.set(id, { document: doc, version: ++this.observedVersion });
    return doc;
  }
  private activePatch(doc: BoardDocumentStatus | null): Pick<BoardWorkspaceSnapshot, 'active' | 'selection'> {
    const unchanged =
      doc &&
      this.state.active?.boardId.toLowerCase() === doc.boardId.toLowerCase() &&
      this.state.active.revision === doc.revision;
    if (!unchanged) this.selectionIntent += 1;
    return { active: doc, selection: unchanged ? this.state.selection : null };
  }
  private publishDocument(doc: BoardDocumentStatus, selection: ViewportBoardSelectionResult | null) {
    const latest = this.observe(doc);
    const active = this.state.active;
    const advances =
      active?.boardId.toLowerCase() === latest.boardId.toLowerCase() && active.revision < latest.revision;
    if (advances && latest.deleted && this.draftProtection) {
      this.update({
        documents: this.remember(latest),
        error: 'Ce moodboard a été retiré. Le brouillon est conservé.',
      });
      return;
    }
    this.update({
      documents: this.remember(latest),
      ...(advances ? this.activePatch(latest.deleted ? null : latest) : {}),
      ...(advances && !latest.deleted && selection?.revision === latest.revision ? { selection } : {}),
    });
  }
  acceptSelection = (selection: ViewportBoardSelectionResult) => {
    const doc = this.state.active;
    if (
      doc &&
      doc.boardId.toLowerCase() === selection.boardId.toLowerCase() &&
      doc.revision === selection.revision
    ) {
      this.selectionIntent += 1;
      this.update({ selection });
    }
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
      const active = this.state.active;
      if (
        intent === this.selectionIntent &&
        active?.boardId.toLowerCase() === selection.boardId.toLowerCase() &&
        active.revision === selection.revision
      ) {
        // A passive scene read does not supersede an authoritative recovery projection.
        this.update({ selection });
      }
    } catch {
      /* Selection commands report user-facing errors; a superseded scene read is harmless. */
    } finally {
      if (this.selectionRead === key) this.selectionRead = null;
    }
  };
  select = async (action: ViewportBoardSelectionPayload['action']) => {
    const doc = this.state.active;
    if (!doc || this.state.busy || this.state.closing || this.pending || this.pendingGestureRetry) return;
    const intent = ++this.selectionIntent;
    this.pendingSelections += 1;
    try {
      const selection = await (this.io.selection ?? selectViewportBoard)({
        boardContext: { boardId: doc.boardId, revision: doc.revision },
        action,
      });
      if (intent === this.selectionIntent) this.acceptSelection(selection);
    } catch {
      if (intent === this.selectionIntent)
        this.update({ error: 'La sélection du moodboard n’a pas pu être actualisée. Réessayez.' });
    } finally {
      this.pendingSelections -= 1;
    }
  };
  resizeSelection = async (direction: BoardSizePayload['direction']) => {
    const doc = this.state.active;
    if (
      !doc ||
      this.state.busy ||
      this.state.closing ||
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
      } catch (cause) {
        this.gestureError(retry, cancel, cause);
      }
    };
    await retry();
  };
  gestureBusy = () => {
    this.selectionIntent += 1;
    this.update({ busy: true, error: null });
  };
  gestureResult = (result: BoardGestureResult) => {
    this.pendingGestureRetry = null;
    this.pendingGestureCancel = null;
    this.pendingGestureCheckpoint = null;
    const doc = result.document;
    if (doc) this.observe(doc);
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
  gestureError = (retry: (() => Promise<void>) | null, cancel: () => Promise<void>, cause?: unknown) => {
    // A replacement pointer transport can fail Begin while an older native End is retained.
    // That transient error must not discard the accepted command or its checkpoint dependency.
    if (this.pendingGestureRetry && !retry) {
      return;
    }
    this.pendingGestureCancel = retry ? cancel : null;
    this.pendingGestureRetry = retry;
    this.pendingGestureCheckpoint =
      retry && cause instanceof BoardCheckpointBlocked ? cause.checkpointId : null;
    this.update({
      busy: false,
      error:
        cause instanceof BoardCheckpointBlocked
          ? cause.message
          : 'La transformation n’a pas pu être confirmée. Réessayez.',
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
    return [
      this.summary(doc),
      ...this.state.documents.filter((row) => row.boardId.toLowerCase() !== doc.boardId.toLowerCase()),
    ];
  }
  private summary(doc: BoardDocumentSummary): BoardDocumentSummary {
    const id = doc.boardId.toLowerCase();
    const candidates = [
      doc,
      this.known.get(id)?.document,
      this.state.documents.find((row) => row.boardId.toLowerCase() === id),
    ];
    return candidates.reduce<BoardDocumentSummary>(
      (best, candidate) => (candidate && candidate.revision > best.revision ? candidate : best),
      doc,
    );
  }
  async refresh(more = false): Promise<void> {
    if (this.state.busy || this.state.closing) return;
    this.update({ busy: true, error: this.pending ? this.state.error : null });
    const before = this.observedVersion;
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
      // An uncertain write keeps its exact envelope; refreshing cannot silently discard it.
      const boardId = this.pending?.boardId ?? this.state.active?.boardId;
      const active = boardId ? this.observe(await this.io.read(boardId)) : null;
      if (active?.deleted && this.draftProtection)
        throw new Error('Ce moodboard a été retiré. Le brouillon est conservé.');
      const rows = new Map<string, BoardDocumentSummary>();
      for (const row of [...(more ? this.state.documents : []), ...page.documents])
        rows.set(row.boardId.toLowerCase(), this.summary(row));
      for (const { document, version } of this.known.values())
        if (version > before) rows.set(document.boardId.toLowerCase(), this.summary(document));
      this.update({
        documents: [...rows.values()],
        ...this.activePatch(active?.deleted ? null : active),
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
    if (this.state.busy || this.state.closing || this.pending || this.pendingGestureRetry) return;
    if (this.draftProtection && !(await this.confirmDraftDeparture())) return;
    if (this.state.busy || this.state.closing || this.pending || this.pendingGestureRetry) return;
    this.selectionIntent += 1;
    this.update({ busy: true, error: null });
    const previous = this.state.active;
    const leaving = previous && previous.boardId.toLowerCase() !== boardId.toLowerCase();
    try {
      if (leaving) {
        this.update(this.activePatch(null));
        await this.io.leave?.(previous.boardId);
      }
      const doc = this.observe(await this.io.read(boardId));
      if (doc.deleted) throw new Error('Ce moodboard a été retiré.');
      this.update({ ...this.activePatch(doc), documents: this.remember(doc) });
    } catch (cause) {
      if (leaving) await this.restoreDeparted(previous);
      this.update({ error: message(cause) });
    } finally {
      this.update({ busy: false });
    }
  }
  private async restoreDeparted(previous: BoardDocumentStatus) {
    const current = this.observe(await this.io.read(previous.boardId).catch(() => previous));
    this.update({ ...this.activePatch(current.deleted ? null : current), documents: this.remember(current) });
  }
  close = async () => {
    if (
      this.state.busy ||
      this.state.closing ||
      this.pending ||
      this.pendingGestureRetry ||
      !this.state.active
    )
      return;
    if (this.draftProtection && !(await this.confirmDraftDeparture())) return;
    if (
      this.state.busy ||
      this.state.closing ||
      this.pending ||
      this.pendingGestureRetry ||
      !this.state.active
    )
      return;
    const previous = this.state.active;
    this.selectionIntent += 1;
    // Stop issuing scene requests for this document before native departure I/O.
    this.update({ busy: true, error: null, active: null, selection: null });
    try {
      await this.io.leave?.(previous.boardId);
    } catch (cause) {
      await this.restoreDeparted(previous);
      this.update({ error: message(cause) });
    } finally {
      this.update({ busy: false });
    }
  };
  reportSceneError = () =>
    this.update({ error: 'L’affichage du moodboard n’a pas pu démarrer. Actualisez pour réessayer.' });
  async command(command: BoardUiCommand, boardId = this.state.active?.boardId): Promise<boolean> {
    if (this.state.busy || this.state.closing || this.pending || this.pendingGestureRetry) return false;
    // A note draft is based on a specific revision. Never refresh it to a newer
    // revision through the generic command path, which would permit lost updates.
    if (typeof command === 'object' && 'EditNodes' in command) {
      this.update({ error: new BoardCommandRejected('invalidRequest').message });
      return false;
    }
    // Approval can suspend the request; own its contents before waiting for the editor.
    const captured = structuredClone(command);
    if (this.draftProtection && !(await this.confirmDraftDeparture())) return false;
    if (this.state.busy || this.state.closing || this.pending || this.pendingGestureRetry) return false;
    return this.submitCommand(captured, boardId);
  }
  async editNote(command: BoardNoteCommand, context: ViewportBoardContext): Promise<boolean> {
    if (this.state.busy || this.state.closing || this.pending || this.pendingGestureRetry) return false;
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
    return this.submitCommand(structuredClone(command), active.boardId, context.revision);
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
    const previous = creating ? this.state.active : null;
    try {
      // Both callers own this command before approval or I/O; do not clone large selections twice.
      const captured = command;
      if (previous) {
        this.update(this.activePatch(null));
        await this.io.leave?.(previous.boardId);
      }
      const current = creating || expectedRevision !== undefined ? null : await this.io.read(id);
      const payload = {
        boardId: id,
        expectedRevision: expectedRevision ?? current?.revision ?? 0,
        operationId: this.io.uuid(),
        command: captured,
      };
      this.pending = payload;
      this.pendingOutcomeUncertain = false;
      this.pendingCheckpoint = null;
      return await this.commitPending();
    } catch (cause) {
      if (previous) await this.restoreDeparted(previous);
      if (cause instanceof BoardCommandRejected) this.pending = null;
      this.update({ error: message(cause), retryable: this.pending !== null });
      return false;
    } finally {
      this.update({ busy: false });
    }
  }
  private async commitPending(): Promise<boolean> {
    if (!this.pending || this.pendingGestureRetry) return false;
    let result: BoardDocumentStatus;
    try {
      result = this.observe(
        await (this.pendingOutcomeUncertain
          ? this.io.apply(this.pending, true)
          : this.io.apply(this.pending)),
      );
    } catch (cause) {
      if (cause instanceof BoardCheckpointBlocked) this.pendingCheckpoint = cause.checkpointId;
      else if (cause instanceof BoardCommandRejected && !this.pendingOutcomeUncertain) this.pending = null;
      else this.pendingOutcomeUncertain = true;
      throw cause;
    }
    this.pending = null;
    this.pendingOutcomeUncertain = false;
    this.pendingCheckpoint = null;
    this.update({
      ...this.activePatch(result),
      documents: this.remember(result),
      retryable: false,
      error: null,
    });
    return true;
  }
  async retry(): Promise<void> {
    if (this.pendingGestureRetry) {
      if (this.state.busy || this.state.closing) return;
      this.update({ busy: true, error: null });
      try {
        if (this.pendingGestureCheckpoint) {
          await (this.io.retryCheckpoint ?? retryBoardCheckpoint)(this.pendingGestureCheckpoint);
          this.pendingGestureCheckpoint = null;
        }
        await this.pendingGestureRetry();
      } catch (cause) {
        this.update({ error: message(cause), retryable: true });
      } finally {
        this.update({ busy: false });
      }
      return;
    }
    if (this.state.busy || this.state.closing || !this.pending || this.pendingGestureRetry) return;
    this.update({ busy: true, error: null });
    try {
      if (this.pendingCheckpoint) {
        await (this.io.retryCheckpoint ?? retryBoardCheckpoint)(this.pendingCheckpoint);
        this.pendingCheckpoint = null;
      }
      await this.commitPending();
    } catch (cause) {
      // A refusal on retry cannot disprove an earlier commit whose receipt expired.
      this.update({
        error:
          cause instanceof BoardCommandRejected && this.pendingOutcomeUncertain
            ? 'Le résultat initial ne peut pas être confirmé. L’action a peut-être été enregistrée. Actualisez pour inspecter le moodboard ; aucun nouvel ajout ne sera lancé automatiquement.'
            : message(cause),
        retryable: this.pending !== null,
      });
    } finally {
      this.update({ busy: false });
    }
  }
}
