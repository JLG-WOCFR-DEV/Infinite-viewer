import { describe, expect, it } from 'vitest';

import { isE2EMode } from './e2e-mode';

describe('E2E mode boundary', () => {
  it('accepts the explicit E2E build mode independently of the overrides', () => {
    expect(isE2EMode('e2e', undefined, undefined)).toBe(true);
    expect(isE2EMode('e2e', '0', '0')).toBe(true);
  });

  it.each(['development', 'test'])('accepts canonical and compatibility overrides in %s', (mode) => {
    expect(isE2EMode(mode, '1', undefined)).toBe(true);
    expect(isE2EMode(mode, undefined, '1')).toBe(true);
    expect(isE2EMode(mode, '0', '1')).toBe(true);
    expect(isE2EMode(mode, '0', '0')).toBe(false);
    expect(isE2EMode(mode, undefined, undefined)).toBe(false);
    expect(isE2EMode(mode, true, 1)).toBe(false);
  });

  it.each(['production', 'staging', '', 'E2E'])('rejects ambient overrides in the %s mode', (mode) => {
    expect(isE2EMode(mode, '1', undefined)).toBe(false);
    expect(isE2EMode(mode, undefined, '1')).toBe(false);
    expect(isE2EMode(mode, '1', '1')).toBe(false);
  });
});
