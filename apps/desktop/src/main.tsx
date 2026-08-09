import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './app';
import './global.css';

async function bootstrap(): Promise<void> {
  if (import.meta.env.MODE === 'e2e' || import.meta.env['VITE_ATLAS_E2E'] === '1') {
    await import('@wdio/tauri-plugin');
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
