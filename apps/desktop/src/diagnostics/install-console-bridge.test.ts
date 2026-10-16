import { describe, expect, it } from 'vitest';

import { fixedShortcutDisplayLabel } from '../shortcut-bindings';
import { diagnosticConsoleReadyMessage } from './install-console-bridge';

describe('diagnostic console ready message', () => {
  it('announces the registry binding on Mac and Windows', () => {
    expect(diagnosticConsoleReadyMessage(true)).toBe(
      `Journal de diagnostic prêt. ${fixedShortcutDisplayLabel('diagnostics', true)} pour ouvrir ou fermer.`,
    );
    expect(diagnosticConsoleReadyMessage(true)).toBe(
      'Journal de diagnostic prêt. ⌥⌘J pour ouvrir ou fermer.',
    );
    expect(diagnosticConsoleReadyMessage(false)).toBe(
      'Journal de diagnostic prêt. Ctrl+Alt+J pour ouvrir ou fermer.',
    );
  });
});
