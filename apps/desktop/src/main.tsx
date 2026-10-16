import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './app';
import { baseUiAnimationsDisabled } from './base-ui-animations';
import { installDiagnosticConsoleBridge } from './diagnostics/install-console-bridge';
import { isE2EMode } from './e2e-mode';
import './global.css';

async function bootstrap(): Promise<void> {
  if (baseUiAnimationsDisabled(navigator.userAgent)) {
    Reflect.set(globalThis, 'BASE_UI_ANIMATIONS_DISABLED', true);
  }
  installDiagnosticConsoleBridge();
  // Keep this build-time condition at the import site so production omits the test chunks.
  if (import.meta.env.MODE === 'e2e' || import.meta.env.DEV) {
    const e2eMode = isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    );
    if (e2eMode && window.__TAURI_INTERNALS__ !== undefined) {
      await import('@wdio/tauri-plugin');
    }
    if (e2eMode) {
      const { installE2EBridge } = await import('./e2e-bridge');
      installE2EBridge();
    }
  }

  const rootElement = document.querySelector('#root');
  if (!(rootElement instanceof HTMLElement)) {
    throw new TypeError('Infinite Viewer root element was not found');
  }

  createRoot(rootElement).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

void bootstrap();
