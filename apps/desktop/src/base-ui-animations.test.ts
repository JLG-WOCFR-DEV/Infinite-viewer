import { describe, expect, it } from 'vitest';

import { baseUiAnimationsDisabled } from './base-ui-animations';

describe('Base UI exit animations', () => {
  it('skips the exit wait in the macOS WebView', () => {
    expect(
      baseUiAnimationsDisabled(
        'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)',
      ),
    ).toBe(true);
  });

  it('keeps exit animations in Chromium and Firefox', () => {
    expect(
      baseUiAnimationsDisabled(
        'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36',
      ),
    ).toBe(false);
    expect(
      baseUiAnimationsDisabled(
        'Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:128.0) Gecko/20100101 Firefox/128.0',
      ),
    ).toBe(false);
  });
});
