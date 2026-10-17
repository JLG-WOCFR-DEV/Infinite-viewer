import type { ApplicationCloseSnapshot } from '@infinite-viewer/contracts';
import type { BoardDocumentWorkspace } from './board-document-workspace';
import {
  readApplicationClose,
  subscribeApplicationClose,
  decideApplicationClose,
  retryApplicationClose,
} from './services/application-close-service';

interface CloseIO {
  read: typeof readApplicationClose;
  subscribe: typeof subscribeApplicationClose;
  decide: typeof decideApplicationClose;
  retry: typeof retryApplicationClose;
}
const errorMessage = 'La fermeture est indisponible. Votre fenêtre reste ouverte.';
/** Only the native coordinator can authorize destruction; this owner answers draft decisions. */
export class ApplicationCloseWorkspace {
  private snapshot: ApplicationCloseSnapshot = {
    revision: '0',
    requestId: null,
    target: null,
    phase: 'idle',
    error: null,
  };
  private revision = -1n;
  private listeners = new Set<() => void>();
  private decision: string | null = null;
  private target: 'window' | 'application' = 'window';
  constructor(
    private readonly boards: BoardDocumentWorkspace,
    private readonly io: CloseIO = {
      read: readApplicationClose,
      subscribe: subscribeApplicationClose,
      decide: decideApplicationClose,
      retry: retryApplicationClose,
    },
  ) {}
  getSnapshot = () => this.snapshot;
  subscribe = (callback: () => void) => {
    this.listeners.add(callback);
    return () => {
      this.listeners.delete(callback);
    };
  };
  private publish(snapshot: ApplicationCloseSnapshot) {
    this.snapshot = snapshot;
    this.listeners.forEach((listener) => listener());
  }
  accept = (snapshot: ApplicationCloseSnapshot) => {
    if (BigInt(snapshot.revision) <= this.revision) return;
    this.revision = BigInt(snapshot.revision);
    if (snapshot.target) this.target = snapshot.target;
    this.boards.setNativeClose(snapshot.requestId);
    this.publish(snapshot);
    if (snapshot.phase === 'decision' && snapshot.requestId && this.decision !== snapshot.requestId) {
      this.decision = snapshot.requestId;
      void this.answer(snapshot.requestId);
    }
    if (!snapshot.requestId) this.decision = null;
  };
  private async answer(id: string) {
    const approved = await this.boards.confirmNativeClose(id);
    if (this.snapshot.requestId !== id || this.snapshot.phase !== 'decision') return;
    try {
      await this.io.decide(id, approved);
    } catch {
      // A lost reply is not permission to clear native admission or approve another request.
      try {
        this.accept(await this.io.read());
      } catch {
        if (this.snapshot.requestId === id) this.publish({ ...this.snapshot, error: errorMessage });
      }
    }
  }
  connect = () => {
    const revision = this.revision;
    let disposed = false;
    let stop: (() => void) | undefined;
    const receive = (value: ApplicationCloseSnapshot) => {
      if (!disposed) this.accept(value);
    };
    void this.io
      .subscribe(receive)
      .then(async (unsubscribe) => {
        if (disposed) {
          unsubscribe();
          return;
        }
        stop = unsubscribe;
        receive(await this.io.read());
      })
      .catch(() => {
        if (!disposed && this.revision === revision) this.publish({ ...this.snapshot, error: errorMessage });
      });
    return () => {
      disposed = true;
      stop?.();
    };
  };
  dismissError = () => this.publish({ ...this.snapshot, error: null });
  retry = async () => {
    try {
      await this.io.retry(this.target);
    } catch {
      this.publish({ ...this.snapshot, error: errorMessage });
    }
  };
}
