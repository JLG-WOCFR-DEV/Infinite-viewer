import {
  sameSessionInstallation,
  type BoardSessionStatus,
  type BoardSessionIdentity,
} from '@infinite-viewer/contracts';
import type { BoardDocumentWorkspace } from './board-document-workspace';
import {
  actOnBoardSession,
  readBoardSessionStatus,
  refreshBoardSession,
  subscribeBoardSession,
  BoardSessionError,
} from './services/board-session-service';

interface IO {
  read: typeof readBoardSessionStatus;
  subscribe: typeof subscribeBoardSession;
  act: typeof actOnBoardSession;
  refresh: typeof refreshBoardSession;
}
export interface SessionSnapshot {
  readonly ready: boolean;
  readonly status: BoardSessionStatus | null;
  readonly pending: boolean;
  readonly terminal: boolean;
  readonly error: string | null;
  readonly selectionError: boolean;
}
const unavailable = 'Le statut de sauvegarde est indisponible.';
/** Chrome-only outcomes, never camera coordinates or per-frame state. */
export class BoardSessionWorkspace {
  private state: SessionSnapshot = {
    ready: false,
    status: null,
    pending: false,
    terminal: false,
    error: null,
    selectionError: false,
  };
  private listeners = new Set<() => void>();
  private connection: symbol | null = null;
  private observing = false;
  private sequence = -1n;
  private selectionRequest = 0;
  constructor(
    private readonly boards: BoardDocumentWorkspace,
    private readonly io: IO = {
      read: readBoardSessionStatus,
      subscribe: subscribeBoardSession,
      act: actOnBoardSession,
      refresh: refreshBoardSession,
    },
  ) {}
  getSnapshot = () => this.state;
  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };
  private update(patch: Partial<SessionSnapshot>) {
    this.state = { ...this.state, ...patch };
    this.listeners.forEach((listener) => listener());
  }
  private accept(status: BoardSessionStatus | null): boolean {
    if (this.state.terminal) return false;
    if (status === null) {
      this.selectionRequest += 1;
      this.boards.setSessionInstallation(null);
      this.update({ ready: false, terminal: true, error: unavailable });
      return false;
    }
    const sequence = BigInt(status.sequence);
    if (sequence < this.sequence) return false;
    if (sequence === this.sequence) {
      this.update({ ready: this.observing, error: null });
      return true;
    }
    const changed = !sameSessionInstallation(this.state.status?.current ?? null, status.current);
    this.sequence = sequence;
    this.boards.setSessionInstallation(status.current);
    this.update({
      ready: this.observing,
      status,
      error: null,
      ...(changed ? { selectionError: false } : {}),
    });
    if (changed && status.current) void this.synchronize(status.current);
    return true;
  }
  connect = () => {
    const connection = Symbol('session-connection');
    this.connection = connection;
    this.observing = false;
    this.update({ ready: false });
    let stop: (() => void) | undefined;
    const receive = (status: BoardSessionStatus | null) => {
      if (this.connection === connection) this.accept(status);
    };
    void this.io
      .subscribe(receive)
      .then(async (unsubscribe) => {
        if (this.connection !== connection) {
          unsubscribe();
          return;
        }
        stop = unsubscribe;
        this.observing = true;
        await this.read();
      })
      .catch(() => {
        if (this.connection === connection) this.accept(null);
      });
    return () => {
      if (this.connection === connection) {
        this.connection = null;
        this.observing = false;
        this.selectionRequest += 1;
      }
      stop?.();
    };
  };
  private async read(): Promise<boolean> {
    if (this.connection === null || !this.observing || this.state.terminal) return false;
    const connection = this.connection;
    const before = this.sequence;
    try {
      const status = await this.io.read();
      if (this.connection !== connection || this.state.terminal) return false;
      const accepted = this.accept(status);
      if (accepted) this.update({ error: null });
      return accepted;
    } catch {
      if (this.connection === connection && this.sequence === before) this.update({ error: unavailable });
      return false;
    }
  }
  private async synchronize({ boardId, installationId }: BoardSessionIdentity) {
    // Current also has `modified`; the strict IPC identity accepts exactly these two fields.
    const identity = { boardId, installationId };
    if (this.state.terminal || this.connection === null) return;
    if (this.boards.getSnapshot().active?.boardId.toLowerCase() !== identity.boardId.toLowerCase()) return;
    this.update({ selectionError: true });
    const commit = this.boards.prepareSessionRefresh(identity);
    if (!commit) return;
    const connection = this.connection;
    const request = ++this.selectionRequest;
    try {
      const reply = await this.io.refresh(identity);
      if (this.connection !== connection || request !== this.selectionRequest || this.state.terminal) return;
      if (
        this.accept(reply.status) &&
        sameSessionInstallation(this.state.status?.current ?? null, identity)
      ) {
        if (commit(reply)) this.update({ selectionError: false });
      }
    } catch {
      if (
        this.connection === connection &&
        request === this.selectionRequest &&
        sameSessionInstallation(this.state.status?.current ?? null, identity)
      )
        this.update({ selectionError: true });
    }
  }
  refresh = async () => {
    if (this.state.terminal) return false;
    const current = this.state.status?.current;
    if (current && this.boards.getSnapshot().active?.boardId.toLowerCase() === current.boardId.toLowerCase())
      this.update({ selectionError: true });
    if (await this.read()) {
      const latest = this.state.status?.current;
      if (latest) await this.synchronize(latest);
      return true;
    }
    return false;
  };
  perform = async () => {
    const request = this.state.status?.action;
    if (
      !request ||
      !this.state.ready ||
      !this.observing ||
      this.state.pending ||
      this.state.terminal ||
      this.state.error
    )
      return;
    this.update({ pending: true });
    try {
      await this.io.act(request);
      // A confirmation proves its captured state only. Always read current status before displaying it.
      await this.refresh();
    } catch (cause) {
      const refreshed = await this.refresh();
      if (
        !refreshed &&
        !(cause instanceof BoardSessionError && (cause.reason === 'busy' || cause.reason === 'stale'))
      )
        this.update({ error: unavailable });
    } finally {
      this.update({ pending: false });
    }
  };
}
