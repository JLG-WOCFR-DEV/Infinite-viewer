import { describe, expect, it } from 'vitest';
import { Either, Schema } from 'effect';
import { BoardSessionStatusSchema, SessionSequenceSchema, type BoardSessionStatus } from './board-session';

const target = {
  checkpointId: '123e4567-e89b-42d3-a456-426614174000',
  boardId: '123e4567-e89b-42d3-a456-426614174001',
  installationId: '123e4567-e89b-42d3-a456-426614174002',
};
const saved: BoardSessionStatus = {
  sequence: '9007199254740993',
  current: { boardId: target.boardId, installationId: target.installationId, modified: false },
  state: 'saved',
  attempt: { phase: 'confirmed', target },
  failure: null,
  action: null,
};
const accepts = (value: unknown) =>
  Either.isRight(Schema.decodeUnknownEither(BoardSessionStatusSchema, { onExcessProperty: 'error' })(value));

describe('semantic session IPC', () => {
  it('keeps decimal u64 exact, rejecting rounded numbers, noncanonical and overflow values', () => {
    const decode = Schema.decodeUnknownEither(SessionSequenceSchema);
    for (const value of ['0', '9007199254740993', '18446744073709551615'])
      expect(Either.isRight(decode(value))).toBe(true);
    for (const value of [0, Number.MAX_SAFE_INTEGER, '01', '-1', '1.0', '18446744073709551616', '1e3', 'a'])
      expect(Either.isLeft(decode(value))).toBe(true);
    expect(accepts(saved)).toBe(true);
  });
  it('rejects saved while modified or an attempt is unresolved', () => {
    expect(accepts({ ...saved, current: { ...saved.current, modified: true } })).toBe(false);
    for (const phase of ['preparing', 'saving', 'unconfirmed'])
      expect(accepts({ ...saved, attempt: { phase, target } })).toBe(false);
    expect(accepts({ ...saved, current: null })).toBe(false);
    expect(accepts({ ...saved, capturedSequence: '42' })).toBe(false);
  });
  it('retains original error independently and permits only the new uncertain owner retry', () => {
    const failure = {
      ...target,
      checkpointId: '123e4567-e89b-42d3-a456-426614174003',
      kind: 'rejected',
      reason: 'revision',
    };
    const status = {
      ...saved,
      state: 'unconfirmed',
      attempt: { phase: 'unconfirmed', target },
      failure,
      action: { kind: 'retry', target },
    };
    expect(accepts(status)).toBe(true);
    expect(accepts({ ...status, action: { kind: 'recover', target: failure } })).toBe(false);
    expect(
      accepts({
        ...status,
        action: { kind: 'retry', target: { ...target, checkpointId: failure.checkpointId } },
      }),
    ).toBe(false);
  });
  it('never invents a recovery target for a missing or different installation', () => {
    const failure = { ...target, kind: 'preparationFailed', reason: 'captureUnavailable' };
    const status = {
      ...saved,
      state: 'recoveryRequired',
      attempt: { phase: 'preparationFailed', target },
      failure,
      action: { kind: 'recover', target },
    };
    expect(accepts(status)).toBe(true);
    expect(accepts({ ...status, failure: { ...failure, installationId: null } })).toBe(false);
    expect(accepts({ ...status, current: { ...saved.current, installationId: target.checkpointId } })).toBe(
      false,
    );
    expect(accepts({ ...status, current: null, action: null })).toBe(true);
    expect(accepts({ ...status, failure: { ...failure, installationId: null }, action: null })).toBe(true);
  });
});
