import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';

import { expect } from '@wdio/globals';

import { activateDesktopE2EApp } from '../../desktop-e2e-support';
import { chooseViewerOption, showBalancedChrome } from '../../viewer-ui-support';

const SAMPLE_SWIFT = `import AppKit
guard CommandLine.arguments.count > 5,
      let image = NSImage(contentsOfFile: CommandLine.arguments[1]),
      let tiff = image.tiffRepresentation,
      let rep = NSBitmapImageRep(data: tiff),
      let contentX = Double(CommandLine.arguments[2]),
      let contentY = Double(CommandLine.arguments[3]),
      let frameWidth = Double(CommandLine.arguments[4]),
      let frameHeight = Double(CommandLine.arguments[5]) else {
  fputs("unreadable capture\\n", stderr)
  exit(1)
}
var minX = rep.pixelsWide
var minY = rep.pixelsHigh
var maxX = 0
var maxY = 0
for y in stride(from: 0, to: rep.pixelsHigh, by: 2) {
  for x in stride(from: 0, to: rep.pixelsWide, by: 2) {
    guard let pixel = rep.colorAt(x: x, y: y) else { continue }
    if pixel.redComponent + pixel.greenComponent + pixel.blueComponent <= 24.0 / 255.0 { continue }
    if x < minX { minX = x }
    if y < minY { minY = y }
    if x > maxX { maxX = x }
    if y > maxY { maxY = y }
  }
}
guard maxX > minX, maxY > minY else {
  fputs("window capture is empty\\n", stderr)
  exit(1)
}
let scaleX = Double(maxX - minX) / frameWidth
let scaleY = Double(maxY - minY) / frameHeight
let sampleX = minX + Int((contentX * scaleX).rounded())
let sampleY = minY + Int((contentY * scaleY).rounded())
guard let color = rep.colorAt(x: sampleX, y: sampleY),
      let srgb = color.usingColorSpace(.sRGB) else {
  fputs("sample misses the window capture\\n", stderr)
  exit(1)
}
let rawRed = Int((color.redComponent * 255).rounded())
let rawGreen = Int((color.greenComponent * 255).rounded())
let rawBlue = Int((color.blueComponent * 255).rounded())
let red = Int((srgb.redComponent * 255).rounded())
let green = Int((srgb.greenComponent * 255).rounded())
let blue = Int((srgb.blueComponent * 255).rounded())
print("\\(rawRed) \\(rawGreen) \\(rawBlue) \\(red) \\(green) \\(blue) \\(rep.pixelsWide)x\\(rep.pixelsHigh) pixel \\(sampleX),\\(sampleY) bounds \\(minX),\\(minY)")
`;

function numberField(value: unknown, key: string): number {
  const raw = typeof value === 'object' && value !== null ? Reflect.get(value, key) : null;
  const parsed = Number(raw);
  if (!Number.isFinite(parsed)) throw new Error(`window state ${key} is missing: ${JSON.stringify(value)}`);
  return parsed;
}

interface ScreenSample {
  readonly raw: readonly [number, number, number];
  readonly rgb: readonly [number, number, number];
  readonly detail: string;
  readonly pngPath: string;
}

function readCapturedPixel(
  script: string,
  png: string,
  contentX: number,
  contentY: number,
  frameWidth: number,
  frameHeight: number,
): ScreenSample {
  const output = execFileSync(
    '/usr/bin/swift',
    [script, png, String(contentX), String(contentY), String(frameWidth), String(frameHeight)],
    { encoding: 'utf8', timeout: 30_000 },
  );
  const parts = output.trim().split(/\s+/);
  const [rawRed, rawGreen, rawBlue, red, green, blue] = parts;
  const raw = [Number(rawRed), Number(rawGreen), Number(rawBlue)] as const;
  const rgb = [Number(red), Number(green), Number(blue)] as const;
  if ([...raw, ...rgb].some((channel) => !Number.isFinite(channel))) {
    throw new Error(`unreadable capture kept at ${png}: ${output.trim()}`);
  }
  return {
    raw,
    rgb,
    detail: parts.slice(6).join(' '),
    pngPath: png,
  };
}

function sampleWindowImage(
  windowNumber: number,
  points: readonly (readonly [number, number])[],
  frameWidth: number,
  frameHeight: number,
): ScreenSample[] {
  const directory = mkdtempSync(join(tmpdir(), 'iv-theme-surface-'));
  const png = join(directory, 'window.png');
  const script = join(directory, 'sample.swift');
  writeFileSync(script, SAMPLE_SWIFT);
  try {
    execFileSync('/usr/sbin/screencapture', ['-x', '-l', String(windowNumber), png], {
      timeout: 15_000,
    });
    return points.map(([contentX, contentY]) =>
      readCapturedPixel(script, png, contentX, contentY, frameWidth, frameHeight),
    );
  } catch (error: unknown) {
    const detail = error instanceof Error ? error.message : String(error);
    throw new Error(`window sample failed; capture kept at ${png}: ${detail}`, { cause: error });
  }
}

async function capturePhotoContents(
  points: readonly (readonly [number, number])[],
): Promise<Array<ScreenSample & { readonly probe: string }>> {
  const box = await browser.execute(() => {
    const viewport = document.querySelector('[data-testid="atlas-viewport"]');
    if (!(viewport instanceof HTMLElement)) throw new Error('Native viewport is missing');
    const rect = viewport.getBoundingClientRect();
    return {
      left: rect.left,
      top: rect.top,
      width: rect.width,
      height: rect.height,
      innerHeight: window.innerHeight,
      dpr: window.devicePixelRatio,
    };
  });
  await activateDesktopE2EApp();
  const native = await browser.tauri.execute(async ({ core }) => {
    const surface = await core.invoke('viewport_e2e_surface_snapshot');
    const windowState = await core.invoke('viewport_e2e_window_state');
    return {
      frameTarget:
        typeof surface === 'object' && surface !== null ? Reflect.get(surface, 'frameTarget') : null,
      windowState,
    };
  });
  if (native.frameTarget !== 'surface') {
    throw new Error(`Photo frame is not on the window surface: ${String(native.frameTarget)}`);
  }
  const frameWidth = numberField(native.windowState, 'frameWidth');
  const frameHeight = numberField(native.windowState, 'frameHeight');
  const titleBar = Math.max(frameHeight - box.innerHeight, 0);
  const samples = sampleWindowImage(
    numberField(native.windowState, 'windowNumber'),
    points,
    frameWidth,
    frameHeight,
  );
  return samples.map((sample, index) => {
    const point = points[index] ?? [0, 0];
    return {
      ...sample,
      probe: `content ${point[0]},${point[1]} title ${titleBar} frame ${frameWidth}x${frameHeight} @${box.dpr} viewport ${box.left},${box.top} ${box.width}x${box.height} ${sample.detail}`,
    };
  });
}

async function photoBackgroundSample(
  offsetX: number,
  offsetY: number,
): Promise<ScreenSample & { readonly probe: string }> {
  const box = await browser.execute(() => {
    const viewport = document.querySelector('[data-testid="atlas-viewport"]');
    if (!(viewport instanceof HTMLElement)) throw new Error('Native viewport is missing');
    const rect = viewport.getBoundingClientRect();
    return { left: rect.left, top: rect.top, innerHeight: window.innerHeight };
  });
  const native = await browser.tauri.execute(async ({ core }) => {
    const windowState = await core.invoke('viewport_e2e_window_state');
    return windowState;
  });
  const titleBar = Math.max(numberField(native, 'frameHeight') - box.innerHeight, 0);
  const [sample] = await capturePhotoContents([[box.left + offsetX, titleBar + box.top + offsetY]]);
  if (!sample) throw new Error('Photo background sample is missing');
  return sample;
}

function expectBackground(
  sample: ScreenSample & { readonly probe: string },
  expected: readonly [number, number, number],
  theme: string,
): void {
  const delta = sample.raw.map((channel, index) => Math.abs(channel - (expected[index] ?? 0)));
  if (delta.some((channel) => channel > 1)) {
    throw new Error(
      `${theme} window sample raw ${sample.raw.join(',')} srgb ${sample.rgb.join(',')} expected ${expected.join(',')} (${sample.probe}, png ${sample.pngPath})`,
    );
  }
  rmSync(dirname(sample.pngPath), { recursive: true, force: true });
}

async function frameIndex(): Promise<number> {
  const value = await browser.tauri.execute(async ({ core }) => {
    const surface = await core.invoke('viewport_e2e_surface_snapshot');
    return typeof surface === 'object' && surface !== null ? Reflect.get(surface, 'frameIndex') : null;
  });
  const index = Number(value);
  if (!Number.isFinite(index)) throw new Error(`Photo frame index is missing: ${String(value)}`);
  return index;
}

describe('native Photo surface colors', () => {
  it('shows the Photo background in the window for both themes and for black', async function () {
    this.timeout(180_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await activateDesktopE2EApp();
    await showBalancedChrome();
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="theme-dark"]').click();
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', 'dark');
    const samples = $('[data-testid="atlas-empty-open-samples"]');
    if (await samples.isExisting()) await samples.click();
    await expect($('[data-testid="inspector-name"]')).toBeDisplayed();
    await browser.execute(() => {
      const listbox = document.querySelector('[data-testid="atlas-viewport"] [role="listbox"]');
      if (!(listbox instanceof HTMLElement)) throw new TypeError('Missing viewport listbox');
      listbox.focus();
    });
    await browser.keys('Space');
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
    await browser.waitUntil(
      async () => {
        const frameTarget = await browser.tauri.execute(async ({ core }) => {
          const surface = await core.invoke('viewport_e2e_surface_snapshot');
          return typeof surface === 'object' && surface !== null ? Reflect.get(surface, 'frameTarget') : null;
        });
        return frameTarget === 'surface';
      },
      { timeout: 45_000, timeoutMsg: 'Photo did not present on the window surface' },
    );

    const dark = await photoBackgroundSample(8, 8);
    console.log(`THEME_SURFACE dark raw ${dark.raw.join(',')} srgb ${dark.rgb.join(',')} ${dark.probe}`);
    expectBackground(dark, [17, 17, 16], 'dark');

    await chooseViewerOption('theme-toggle');
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-theme', 'light');
    await browser.waitUntil(
      async () => {
        const frameTarget = await browser.tauri.execute(async ({ core }) => {
          const surface = await core.invoke('viewport_e2e_surface_snapshot');
          return typeof surface === 'object' && surface !== null ? Reflect.get(surface, 'frameTarget') : null;
        });
        return frameTarget === 'surface';
      },
      { timeout: 15_000, timeoutMsg: 'Light theme did not present on the window surface' },
    );
    const light = await photoBackgroundSample(8, 8);
    console.log(`THEME_SURFACE light raw ${light.raw.join(',')} srgb ${light.rgb.join(',')} ${light.probe}`);
    expectBackground(light, [237, 237, 232], 'light');

    const seen = await frameIndex();
    await $('[data-testid="preferences-trigger"]').click();
    await $('[data-testid="preferences-tab-controls"]').click();
    await $('[data-testid="pref-photo-background-black"]').click();
    await expect($('[data-testid="pref-photo-background-black"]')).toHaveAttribute('aria-pressed', 'true');
    await $('[data-testid="preferences-done"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-photo-background', 'black');
    await browser.waitUntil(async () => (await frameIndex()) > seen, {
      timeout: 15_000,
      timeoutMsg: 'Black Photo background did not present a new frame',
    });
    const placed = await browser.execute(() => {
      const viewport = document.querySelector('[data-testid="atlas-viewport"]');
      if (!(viewport instanceof HTMLElement)) throw new Error('Native viewport is missing');
      const rect = viewport.getBoundingClientRect();
      return { left: rect.left, top: rect.top, innerHeight: window.innerHeight };
    });
    const windowState = await browser.tauri.execute(async ({ core }) =>
      core.invoke('viewport_e2e_window_state'),
    );
    const titleBar = Math.max(numberField(windowState, 'frameHeight') - placed.innerHeight, 0);
    const [black, witness] = await capturePhotoContents([
      [placed.left + 8, titleBar + placed.top + 8],
      [400, 16],
    ]);
    if (!black || !witness) throw new Error('Black Photo samples are missing');
    console.log(
      `THEME_SURFACE black raw ${black.raw.join(',')} srgb ${black.rgb.join(',')} ${black.probe} title ${witness.raw.join(',')}`,
    );
    if (witness.raw.every((channel) => channel < 180)) {
      throw new Error(
        `title bar witness raw ${witness.raw.join(',')} is not inside the window (${witness.probe}, png ${witness.pngPath})`,
      );
    }
    expectBackground(black, [0, 0, 0], 'black');
  });
});
