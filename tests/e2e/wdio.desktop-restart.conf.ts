import type { WdioTauriConfig } from '@wdio/native-types';

import { config as desktopConfig } from './wdio.desktop.conf';
import PerSpecJunitReporter from './junit-per-spec-reporter';

export const config: WdioTauriConfig = {
  ...desktopConfig,
  specs: [process.env['INFINITE_VIEWER_RESTART_SPEC'] ?? './specs/desktop/restart-persistence.e2e.ts'],
  exclude: [],
  ...(process.env['INFINITE_VIEWER_RESTART_SPEC']
    ? {
        reporters: [
          'spec',
          [
            PerSpecJunitReporter,
            {
              outputDir: `./artifacts/desktop/source-restart${process.env['INFINITE_VIEWER_RESUME_INTERLEAVING'] === 'watch-refresh' ? '/watch-refresh' : ''}/${process.env['INFINITE_VIEWER_RESTART_PHASE']}`,
            },
          ],
        ],
      }
    : {}),
};
