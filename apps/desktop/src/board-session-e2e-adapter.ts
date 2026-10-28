import {
  BOARD_SESSION_COMMANDS,
  BoardSessionActionSchema,
  BoardSessionIdentitySchema,
  BoardSessionStatusSchema,
  sameSessionInstallation,
  type BoardDocumentStatus,
  type BoardSessionAction,
  type BoardSessionStatus,
} from '@infinite-viewer/contracts';
import { Schema } from 'effect';
import { installBoardSessionE2EAdapter } from './services/board-session-service';

/** Explicit opt-in browser fixture. It does not qualify native checkpoint persistence. */
export function createBoardSessionFixture(
  documents: () => readonly BoardDocumentStatus[],
  selection: (id: string) => number,
  setSelection: (id: string, count: number) => void,
) {
  let installed = false;
  let current: BoardSessionStatus | null = null;
  const listeners = new Set<(status: unknown) => void>();
  const requests: BoardSessionAction[] = [];
  let pending: {
    request: BoardSessionAction;
    resolve: (value: unknown) => void;
    reject: (reason: unknown) => void;
  } | null = null;
  const publish = (value: unknown) => {
    current = Schema.decodeUnknownSync(Schema.NullOr(BoardSessionStatusSchema), {
      onExcessProperty: 'error',
    })(value);
    listeners.forEach((receive) => receive(current));
  };
  const install = () => {
    if (installed) return;
    installed = true;
    installBoardSessionE2EAdapter({
      subscribe: async (receive) => {
        listeners.add(receive);
        return () => {
          listeners.delete(receive);
        };
      },
      invoke: async (command, args) => {
        if (command === BOARD_SESSION_COMMANDS.read) {
          if (!current) throw 'unavailable';
          return current;
        }
        if (command === BOARD_SESSION_COMMANDS.refresh) {
          const identity = Schema.decodeUnknownSync(BoardSessionIdentitySchema)(args['identity']);
          const document = documents().find((row) => row.boardId === identity.boardId);
          if (!current || !sameSessionInstallation(current.current, identity) || !document) throw 'stale';
          return {
            identity,
            status: current,
            document,
            selection: {
              boardId: document.boardId,
              revision: document.revision,
              selectedCount: selection(document.boardId),
              activeNodeId: null,
            },
          };
        }
        if (command !== BOARD_SESSION_COMMANDS.action || pending) throw 'busy';
        const request = Schema.decodeUnknownSync(BoardSessionActionSchema)(args['request']);
        requests.push(request);
        return new Promise((resolve, reject) => {
          pending = { request, resolve, reject };
        });
      },
    });
  };
  return {
    setStatus: (status: unknown) => {
      install();
      publish(status);
    },
    readRequests: () => structuredClone(requests),
    finish: (status: unknown, count: number, lostReply = false) => {
      if (!pending) throw new Error('No pending session fixture action');
      const completion = pending;
      pending = null;
      setSelection(completion.request.target.boardId, count);
      publish(status);
      if (lostReply) completion.reject('unavailable');
      else completion.resolve({ target: completion.request.target, capturedSequence: '42' });
    },
  };
}
