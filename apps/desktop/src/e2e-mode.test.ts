import { describe, expect, it } from 'vitest';

import { isE2EMode } from './e2e-mode';

describe('E2E mode compatibility', () => {
  it('accepts the build mode and the canonical environment name', () => {
    expect(isE2EMode('e2e', undefined, undefined)).toBe(true);
    expect(isE2EMode('production', '1', undefined)).toBe(true);
  });

  it('keeps the Atlas environment name as a compatibility alias only', () => {
    expect(isE2EMode('production', undefined, '1')).toBe(true);
    expect(isE2EMode('production', '0', '0')).toBe(false);
  });
});
