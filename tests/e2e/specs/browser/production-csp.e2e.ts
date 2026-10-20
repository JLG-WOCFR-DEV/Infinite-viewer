import { expect } from '@wdio/globals';
import { execFile } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { createServer, type Server } from 'node:http';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { pressPrimaryKey } from '../../viewer-ui-support';

declare global {
  interface Window {
    infiniteViewerCspViolations: string[];
    infiniteViewerDeferredFallbacks: string[];
    infiniteViewerModulePreloadProbe: { attempts: number; completed: number; failed: number };
  }
}

const desktopRoot = fileURLToPath(new URL('../../../../apps/desktop/', import.meta.url));
const buildScript = fileURLToPath(new URL('../../scripts/build-production-csp-assets.mjs', import.meta.url));
const execFileAsync = promisify(execFile);
// A page-loaded script is essential: WebDriver evaluation can bypass the page's eval restriction.
const evalProbe = `document.documentElement.dataset.cspEval = 'blocked';
try { document.documentElement.dataset.cspEval = Function('return "allowed"')(); } catch {}`;
const modulePreloadProbe = `
const supports = DOMTokenList.prototype.supports;
DOMTokenList.prototype.supports = function(token) {
  return token === 'modulepreload' ? false : supports.call(this, token);
};
window.infiniteViewerCspViolations = [];
document.addEventListener('securitypolicyviolation', (event) => {
  window.infiniteViewerCspViolations.push(event.effectiveDirective);
});
const observation = window.infiniteViewerModulePreloadProbe = { attempts: 0, completed: 0, failed: 0 };
const originalFetch = window.fetch.bind(window);
window.fetch = (...args) => {
  observation.attempts += 1;
  return originalFetch(...args).then((response) => {
    if (response.ok) observation.completed += 1;
    else observation.failed += 1;
    return response;
  }, (error) => { observation.failed += 1; throw error; });
};`;

async function address(server: Server): Promise<string> {
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const value = server.address();
  if (!value || typeof value === 'string') throw new Error('Missing local test server address');
  return `http://127.0.0.1:${value.port}`;
}

function field(value: unknown, key: string): unknown {
  return typeof value === 'object' && value !== null ? Reflect.get(value, key) : undefined;
}

function policyHeader(configuration: unknown): string | undefined {
  const policy = field(field(field(configuration, 'app'), 'security'), 'csp');
  if (policy === null || policy === undefined) return undefined;
  if (typeof policy === 'string') return policy;
  if (typeof policy !== 'object' || Array.isArray(policy)) throw new Error('Invalid CSP configuration');
  return Object.entries(policy)
    .map(([directive, sources]: [string, unknown]) => {
      if (typeof sources === 'string') return `${directive} ${sources}`;
      if (Array.isArray(sources) && sources.every((source) => typeof source === 'string')) {
        return `${directive} ${sources.join(' ')}`;
      }
      throw new Error(`Invalid CSP sources: ${directive}`);
    })
    .join('; ');
}

describe('production frontend content policy', () => {
  let site: Server | undefined;
  let foreign: Server | undefined;
  let siteUrl = '';
  let foreignUrl = '';
  const foreignRequests: string[] = [];

  before(async function () {
    this.timeout(60_000);
    const { stdout } = await execFileAsync(process.execPath, [buildScript], {
      env: { ...process.env, NODE_ENV: 'production', NODE_OPTIONS: '' },
      maxBuffer: 32 * 1024 * 1024,
      timeout: 45_000,
    });
    const serialized: unknown = JSON.parse(stdout);
    if (!Array.isArray(serialized)) throw new Error('Invalid production asset list');
    const assets = new Map<string, Buffer>();
    for (const entry of serialized) {
      if (
        !Array.isArray(entry) ||
        entry.length !== 2 ||
        typeof entry[0] !== 'string' ||
        typeof entry[1] !== 'string'
      ) {
        throw new Error('Invalid production asset');
      }
      assets.set(entry[0], Buffer.from(entry[1], 'base64'));
    }
    const header = policyHeader(
      JSON.parse(await readFile(`${desktopRoot}/src-tauri/tauri.conf.json`, 'utf8')),
    );
    foreign = createServer((request, response) => {
      foreignRequests.push(request.url ?? '');
      response.setHeader('Access-Control-Allow-Origin', '*');
      response.setHeader('Content-Type', 'application/javascript');
      response.end('document.documentElement.dataset.cspRemote = "allowed";');
    });
    foreignUrl = await address(foreign);
    site = createServer((request, response) => {
      const name = new URL(request.url ?? '/', 'http://localhost').pathname.slice(1) || 'index.html';
      const content =
        name === 'production-csp-probe.js'
          ? evalProbe
          : name === 'modulepreload-fallback-probe.js'
            ? modulePreloadProbe
            : name === 'preload-fallback.html'
              ? assets
                  .get('index.html')
                  ?.toString('utf8')
                  .replace('<head>', '<head><script src="/modulepreload-fallback-probe.js"></script>')
              : assets.get(name);
      if (content === undefined) {
        response.writeHead(404);
        response.end();
        return;
      }
      const contentType = name.endsWith('.html')
        ? 'text/html'
        : name.endsWith('.js')
          ? 'application/javascript'
          : name.endsWith('.css')
            ? 'text/css'
            : 'image/svg+xml';
      response.setHeader('Content-Type', contentType);
      if (header) response.setHeader('Content-Security-Policy', header);
      response.end(content);
    });
    siteUrl = await address(site);
  });

  after(async () => {
    await Promise.all(
      [site, foreign].map((server) =>
        server ? new Promise<void>((accept) => server.close(() => accept())) : Promise.resolve(),
      ),
    );
  });

  beforeEach(async () => {
    foreignRequests.length = 0;
    await browser.url(siteUrl);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await browser.execute(() => {
      window.infiniteViewerCspViolations = [];
      document.addEventListener('securitypolicyviolation', (event) => {
        window.infiniteViewerCspViolations.push(event.effectiveDirective);
      });
    });
  });

  it('preloads production keyboard surfaces and renders both themes without loading overlays', async () => {
    const initial = await browser.execute(() => {
      const app = document.querySelector('[data-testid="atlas-app"]');
      if (!app) throw new Error('Missing application');
      return {
        display: getComputedStyle(app).display,
        rules: [...document.styleSheets].reduce((count, sheet) => count + sheet.cssRules.length, 0),
        hasTestBridge: 'infiniteViewerE2E' in window,
      };
    });
    expect(initial.display).toBe('grid');
    expect(initial.rules).toBeGreaterThan(100);
    expect(initial.hasTestBridge).toBe(false);
    await browser.waitUntil(() =>
      browser.execute(() => {
        const resources = performance.getEntriesByType('resource');
        return ['command-palette-', 'preferences-panel-', 'shortcut-help-dialog-'].every((prefix) =>
          resources.some(
            (entry) =>
              entry instanceof PerformanceResourceTiming &&
              entry.name.includes(`/assets/${prefix}`) &&
              entry.responseEnd > 0,
          ),
        );
      }),
    );
    await browser.execute(() => {
      window.infiniteViewerDeferredFallbacks = [];
      const observer = new MutationObserver((records) => {
        for (const record of records) {
          for (const node of record.addedNodes) {
            if (!(node instanceof HTMLElement)) continue;
            const selector = 'dialog[aria-label^="Chargement"]';
            const fallbacks = node.matches(selector) ? [node] : [...node.querySelectorAll(selector)];
            for (const fallback of fallbacks) {
              window.infiniteViewerDeferredFallbacks.push(fallback.getAttribute('aria-label') ?? '');
            }
          }
        }
      });
      observer.observe(document.body, { childList: true, subtree: true });
      window.addEventListener('pagehide', () => observer.disconnect(), { once: true });
    });
    await pressPrimaryKey('k');
    await expect($('[data-testid="command-palette"]')).toBeDisplayed();
    expect(await browser.execute(() => window.infiniteViewerDeferredFallbacks)).toEqual([]);
    await browser.keys('Escape');
    await expect($('[data-testid="command-palette"]')).not.toBeDisplayed();
    // ChromeDriver maps Comma to "m" on the host AZERTY layout; send the logical chord through Chromium.
    const modifiers = await browser.execute(() => (/Mac/.test(navigator.platform) ? 4 : 2));
    await browser.sendCommand('Input.dispatchKeyEvent', {
      type: 'keyDown',
      key: ',',
      code: 'Comma',
      modifiers,
    });
    await browser.sendCommand('Input.dispatchKeyEvent', {
      type: 'keyUp',
      key: ',',
      code: 'Comma',
      modifiers: 0,
    });
    await expect($('[data-testid="preferences-panel"]')).toBeDisplayed();
    expect(await browser.execute(() => window.infiniteViewerDeferredFallbacks)).toEqual([]);
    await $('[data-testid="theme-light"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', 'light');
    const light = await $('[data-testid="atlas-app"]').getCSSProperty('background-color');
    await $('[data-testid="theme-dark"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', 'dark');
    const dark = await $('[data-testid="atlas-app"]').getCSSProperty('background-color');
    expect(light.value).not.toBe(dark.value);
    await $('[data-testid="preferences-done"]').click();
    const proof = await browser.execute(() => ({
      fallbacks: window.infiniteViewerDeferredFallbacks,
      chunks: performance
        .getEntriesByType('resource')
        .filter((entry) => /\/(?:command-palette|preferences-panel|shortcut-help-dialog)-/u.test(entry.name))
        .map((entry) => new URL(entry.name).pathname),
      production: !('infiniteViewerE2E' in window),
      preferenceShortcutInput: 'Chromium logical Comma with primary modifier',
    }));
    expect(proof.fallbacks).toEqual([]);
    expect(proof.production).toBe(true);
    await mkdir('./artifacts/browser', { recursive: true });
    await writeFile(
      './artifacts/browser/production-preload-shortcuts.json',
      `${JSON.stringify(proof, null, 2)}\n`,
    );
    expect(await browser.execute(() => window.infiniteViewerCspViolations)).toEqual([]);
  });

  it('allows Vite to fetch its own modules when native modulepreload support is absent', async () => {
    await browser.url(`${siteUrl}/preload-fallback.html`);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await browser.waitUntil(async () => {
      const state = await browser.execute(() => window.infiniteViewerModulePreloadProbe);
      return state.attempts > 0 && state.completed + state.failed === state.attempts;
    });
    const state = await browser.execute(() => window.infiniteViewerModulePreloadProbe);
    expect(state.completed).toBeGreaterThan(0);
    expect(state.completed).toBe(state.attempts);
    expect(state.failed).toBe(0);
    expect(await browser.execute(() => window.infiniteViewerCspViolations)).toEqual([]);
  });

  it('blocks page eval, injected scripts and other-origin connections and images', async () => {
    const result = await browser.execute(async (origin: string) => {
      // oxlint-disable-next-line unicorn/consistent-function-scoping -- WebDriver serializes this callback; a Node-scoped helper would be unavailable in the page.
      const loadScript = (src: string) =>
        new Promise<void>((accept) => {
          const script = document.createElement('script');
          script.src = src;
          script.addEventListener('load', () => accept(), { once: true });
          script.addEventListener('error', () => accept(), { once: true });
          document.head.append(script);
        });
      const inline = document.createElement('script');
      inline.textContent = 'document.documentElement.dataset.cspInline = "allowed";';
      document.head.append(inline);
      await loadScript('/production-csp-probe.js');
      await loadScript(`${origin}/script.js`);
      let connected = false;
      try {
        connected = (await fetch(`${origin}/fetch`)).ok;
      } catch {
        // The expected CSP refusal must also produce the specific violation event below.
      }
      await new Promise<void>((accept) => {
        const image = new Image();
        image.addEventListener('load', () => accept(), { once: true });
        image.addEventListener('error', () => accept(), { once: true });
        image.src = `${origin}/image`;
        document.body.append(image);
      });
      return {
        inlineAllowed: document.documentElement.dataset['cspInline'] === 'allowed',
        evalAllowed: document.documentElement.dataset['cspEval'] === 'allowed',
        evalProbeLoaded: document.documentElement.dataset['cspEval'] !== undefined,
        remoteAllowed: document.documentElement.dataset['cspRemote'] === 'allowed',
        connected,
      };
    }, foreignUrl);
    // Consume only the deliberate refusal messages; the shared afterTest hook still sees other errors.
    const logs = (await browser.getLogs('browser')) as { level?: string; message?: string }[];
    expect(
      logs.filter((entry) => entry.level === 'SEVERE' && !entry.message?.includes('Content Security Policy')),
    ).toEqual([]);
    expect(result).toEqual({
      inlineAllowed: false,
      evalAllowed: false,
      evalProbeLoaded: true,
      remoteAllowed: false,
      connected: false,
    });
    expect(foreignRequests).toEqual([]);
    await browser.waitUntil(async () => {
      const violations = await browser.execute(() => window.infiniteViewerCspViolations);
      return ['script-src-elem', 'script-src', 'connect-src', 'img-src'].every((name) =>
        violations.includes(name),
      );
    });
  });
});
