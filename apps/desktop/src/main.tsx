import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './app';
import { installDiagnosticConsoleBridge } from './diagnostics/install-console-bridge';
import './global.css';

async function bootstrap(): Promise<void> {
  installDiagnosticConsoleBridge();
  const e2eMode = import.meta.env.MODE === 'e2e' || import.meta.env['VITE_ATLAS_E2E'] === '1';
  if (e2eMode && window.__TAURI_INTERNALS__ !== undefined) {
    await import('@wdio/tauri-plugin');
  }
  if (e2eMode) {
    const { installE2EBridge } = await import('./e2e-bridge');
    installE2EBridge();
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
