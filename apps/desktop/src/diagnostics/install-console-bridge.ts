import { fixedShortcutDisplayLabel, isMacShortcutPlatform } from '../shortcut-bindings';
import { recordDiagnostic } from '../stores/use-diagnostic-log-store';
import { formatDiagnosticArguments } from './diagnostic-log';

const INSTALLED_FLAG = '__atlasDiagnosticConsoleInstalled';

type ConsoleMethod = 'error' | 'warn' | 'info';

export function diagnosticConsoleReadyMessage(macPlatform = isMacShortcutPlatform()): string {
  return `Journal de diagnostic prêt. ${fixedShortcutDisplayLabel('diagnostics', macPlatform)} pour ouvrir ou fermer.`;
}

function bindConsole(method: ConsoleMethod, source: string): void {
  const original = console[method].bind(console);
  console[method] = (...args: unknown[]) => {
    original(...args);
    recordDiagnostic(method === 'info' ? 'info' : method, source, formatDiagnosticArguments(args));
  };
}

export function installDiagnosticConsoleBridge(): void {
  if (typeof window === 'undefined') return;
  const flaggedWindow = window as Window & { [INSTALLED_FLAG]?: boolean };
  if (flaggedWindow[INSTALLED_FLAG] === true) return;
  flaggedWindow[INSTALLED_FLAG] = true;

  bindConsole('error', 'console');
  bindConsole('warn', 'console');
  bindConsole('info', 'console');

  window.addEventListener('error', (event) => {
    const detail = event.error instanceof Error ? event.error : event.message;
    recordDiagnostic('error', 'window', formatDiagnosticArguments([detail]));
  });
  window.addEventListener('unhandledrejection', (event) => {
    recordDiagnostic('error', 'promise', formatDiagnosticArguments([event.reason]));
  });

  recordDiagnostic('info', 'app', diagnosticConsoleReadyMessage());
  if (window.__TAURI_INTERNALS__ === undefined) {
    recordDiagnostic(
      'error',
      'app',
      'Runtime navigateur : pas de fenêtre Tauri. Fermez cet onglet et utilisez la fenêtre desktop Infinite Viewer.',
    );
  }
}
