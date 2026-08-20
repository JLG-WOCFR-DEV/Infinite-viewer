import type { WdioTauriConfig } from '@wdio/native-types';

import { config as desktopConfig } from './wdio.desktop.conf';

export const config: WdioTauriConfig = {
  ...desktopConfig,
  specs: ['./specs/desktop/restart-persistence.e2e.ts'],
  exclude: [],
};
