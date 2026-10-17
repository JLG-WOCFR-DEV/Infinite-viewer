import type { ApplicationCloseSnapshot } from '@infinite-viewer/contracts';
import { installApplicationCloseE2EAdapter } from './services/application-close-service';

/** Browser-only transport fixture. It never claims to exercise OS events or native drainage. */
export function installApplicationCloseFixture() {
  let snapshot: ApplicationCloseSnapshot = {
    revision: '0',
    requestId: null,
    target: null,
    phase: 'idle',
    error: null,
  };
  const listeners = new Set<(snapshot: ApplicationCloseSnapshot) => void>();
  const decisions: Array<{ requestId: string; approved: boolean }> = [];
  const publish = (next: Omit<ApplicationCloseSnapshot, 'revision'>) => {
    snapshot = { ...next, revision: String(BigInt(snapshot.revision) + 1n) };
    listeners.forEach((listener) => listener(snapshot));
  };
  const request = (target: 'window' | 'application') => {
    if (snapshot.requestId) {
      if (target === 'application') publish({ ...snapshot, target });
    } else publish({ phase: 'decision', requestId: crypto.randomUUID(), target, error: null });
  };
  installApplicationCloseE2EAdapter({
    read: async () => snapshot,
    subscribe: async (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    decide: async (requestId, approved) => {
      if (snapshot.requestId !== requestId) throw new Error('Stale fixture decision');
      decisions.push({ requestId, approved });
      publish(
        approved
          ? { ...snapshot, phase: 'draining' }
          : { phase: 'idle', requestId: null, target: null, error: null },
      );
    },
    retry: async (target) => {
      request(target);
    },
  });
  return {
    requestClose: request,
    getCloseDecisions: () => structuredClone(decisions),
    failClose: () =>
      publish({
        phase: 'failed',
        requestId: null,
        target: null,
        error: 'La fermeture de test a échoué. Le document reste disponible.',
      }),
  };
}
