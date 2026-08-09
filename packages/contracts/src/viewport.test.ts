import { Schema } from 'effect';
import { describe, expect, it } from 'vitest';

import { ViewportSyncPayloadSchema } from './viewport';

describe('ViewportSyncPayloadSchema', () => {
  it('accepts a physical viewport contract', () => {
    const value = Schema.decodeUnknownSync(ViewportSyncPayloadSchema)({
      windowWidth: 1440,
      windowHeight: 900,
      viewport: { x: 232, y: 48, width: 928, height: 824 },
      dpiScale: 2,
      layoutMode: 'grid',
      theme: 'dark',
      instanceCount: 50_000,
    });

    expect(value.viewport.width).toBe(928);
    expect(value.instanceCount).toBe(50_000);
  });

  it('rejects an empty viewport', () => {
    expect(() =>
      Schema.decodeUnknownSync(ViewportSyncPayloadSchema)({
        windowWidth: 1440,
        windowHeight: 900,
        viewport: { x: 0, y: 0, width: 0, height: 0 },
        dpiScale: 1,
        layoutMode: 'grid',
        theme: 'dark',
        instanceCount: 50_000,
      }),
    ).toThrow(/positive/);
  });
});
