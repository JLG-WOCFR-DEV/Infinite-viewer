import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

import { contrastRatio, meetsSmallTextContrast } from './contrast';
import { THEME_COLOR_SETS } from './theme-colors';

const tokensSource = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'tokens.stylex.ts'), 'utf8');

describe('muted caption contrast on chrome and selected surfaces', () => {
  it.each(Object.entries(THEME_COLOR_SETS))(
    'keeps 11px muted text readable in %s rest, hover, focus and selection',
    (_name, colors) => {
      expect(meetsSmallTextContrast(colors.textMuted, colors.chrome)).toBe(true);
      expect(meetsSmallTextContrast(colors.textMuted, colors.surfaceSelected)).toBe(true);
      expect(meetsSmallTextContrast(colors.text, colors.surfaceSelected)).toBe(true);
      expect(contrastRatio(colors.textMuted, colors.surfaceSelected)).toBeGreaterThanOrEqual(4.5);
      expect(tokensSource).toContain(`textMuted: '${colors.textMuted}'`);
    },
  );
});
