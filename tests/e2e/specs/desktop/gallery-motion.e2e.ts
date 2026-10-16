import { expect } from '@wdio/globals';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { activateDesktopE2EApp, desktopArtifactRoot } from '../../desktop-e2e-support';
import { showBalancedChrome } from '../../viewer-ui-support';

interface Pose {
  key: string;
  rect: [number, number, number, number];
  opacity: number;
  active: boolean;
}

interface MotionFrame {
  layout: string;
  motion: boolean;
  densityPending: boolean;
  viewport: { x: number; y: number; width: number; height: number };
  poses: Pose[];
}

async function startTrace(): Promise<void> {
  await browser.tauri.execute(async ({ core }) =>
    core.invoke('viewport_e2e_gallery_trace', { action: 'start' }),
  );
}

async function setMotionPreference(reduced: boolean): Promise<void> {
  await browser.execute((value) => {
    const original = window.matchMedia.bind(window);
    window.matchMedia = (query) => {
      const result = original(query);
      if (query === '(prefers-reduced-motion: reduce)') {
        Object.defineProperty(result, 'matches', { value, configurable: true });
      }
      return result;
    };
  }, reduced);
}

async function finishTrace(name: string): Promise<MotionFrame[]> {
  await browser.waitUntil(
    async () => {
      const status = await browser.tauri.execute(async ({ core }) =>
        core.invoke('viewport_e2e_gallery_trace', {
          action: 'status',
        }),
      );
      if (!status || typeof status !== 'object') return false;
      return (
        Number(Reflect.get(status, 'frames')) > 0 &&
        !Reflect.get(status, 'animating') &&
        !Reflect.get(status, 'pending')
      );
    },
    { timeout: 10_000, interval: 50, timeoutMsg: 'Native gallery motion did not settle' },
  );
  const frames = await browser.tauri.execute(async ({ core }) =>
    core.invoke('viewport_e2e_gallery_trace', { action: 'read' }),
  );
  await writeFile(join(desktopArtifactRoot, `${name}.json`), JSON.stringify(frames, null, 2));
  if (!Array.isArray(frames)) throw new TypeError('Native trace must be an array');
  return frames.map(parseFrame);
}

function parseFrame(value: unknown): MotionFrame {
  if (!value || typeof value !== 'object') throw new TypeError('Invalid motion frame');
  const viewport: unknown = Reflect.get(value, 'viewport');
  const poses: unknown = Reflect.get(value, 'poses');
  if (!viewport || typeof viewport !== 'object' || !Array.isArray(poses))
    throw new TypeError('Invalid frame geometry');
  return {
    layout: String(Reflect.get(value, 'layout')),
    motion: Boolean(Reflect.get(value, 'motion')),
    densityPending: Boolean(Reflect.get(value, 'densityPending')),
    viewport: {
      x: Number(Reflect.get(viewport, 'x')),
      y: Number(Reflect.get(viewport, 'y')),
      width: Number(Reflect.get(viewport, 'width')),
      height: Number(Reflect.get(viewport, 'height')),
    },
    poses: poses.map((pose: unknown) => {
      if (!pose || typeof pose !== 'object') throw new TypeError('Invalid pose');
      const rect: unknown = Reflect.get(pose, 'rect');
      if (
        !Array.isArray(rect) ||
        rect.length !== 4 ||
        rect.some((n: unknown) => typeof n !== 'number' || !Number.isFinite(n))
      )
        throw new TypeError('Invalid rectangle');
      return {
        key: String(Reflect.get(pose, 'key')),
        active: Boolean(Reflect.get(pose, 'active')),
        opacity: Number(Reflect.get(pose, 'opacity')),
        rect: [Number(rect[0]), Number(rect[1]), Number(rect[2]), Number(rect[3])],
      };
    }),
  };
}

function active(frame: MotionFrame | undefined): Pose {
  const pose = frame?.poses.find((item) => item.active);
  if (!pose) throw new Error('Active presentation rectangle missing');
  return pose;
}

// This trace is recorded inside native rendering; GPU tests independently verify the fading pixels.
describe('native gallery choreography', () => {
  it('grows the photo, fades fixed-size neighbours and restores the same grid placement', async function () {
    this.timeout(120_000);
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    await activateDesktopE2EApp();
    await setMotionPreference(false);
    await showBalancedChrome();
    await $('[data-testid="atlas-empty-open-samples"]').click();
    await expect($('[data-testid="inspector-name"]')).toHaveText('01-horizon.png');
    await browser.waitUntil(async () => {
      const value = await browser.tauri.execute(async ({ core }) =>
        core.invoke('viewport_e2e_surface_snapshot'),
      );
      return Number(Reflect.get(value ?? {}, 'texturedAssets')) >= 3;
    });
    await startTrace();
    await $('[data-testid="layout-focus"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'focus');
    const opening = await finishTrace('gallery-opening');
    const moving = opening.filter((frame) => frame.motion);
    expect(moving.length).toBeGreaterThan(3);
    const first = moving[0];
    const start = active(first);
    const end = active(opening.at(-1));
    expect(end.rect[2]).toBeGreaterThan(start.rect[2] * 1.5);
    const neighbour = first?.poses.find((item) => !item.active);
    if (!neighbour) throw new Error('Gallery neighbour missing');
    const neighbours = moving.flatMap((frame) => frame.poses.filter((item) => item.key === neighbour.key));
    expect(neighbours.some((item) => item.opacity > 0.05 && item.opacity < 0.9)).toBe(true);
    for (const pose of neighbours) expect(Math.abs(pose.rect[2] - neighbour.rect[2])).toBeLessThan(0.5);
    const finalFrame = opening.at(-1);
    if (!finalFrame) throw new Error('Final frame missing');
    expect(
      Math.abs(end.rect[0] + end.rect[2] / 2 - finalFrame.viewport.x - finalFrame.viewport.width / 2),
    ).toBeLessThan(1);
    expect(
      Math.abs(end.rect[1] + end.rect[3] / 2 - finalFrame.viewport.y - finalFrame.viewport.height / 2),
    ).toBeLessThan(1);
    await startTrace();
    await $('[data-testid="photo-return"]').click();
    await expect($('[data-testid="atlas-app"]')).toHaveAttribute('data-layout-mode', 'grid');
    const closing = await finishTrace('gallery-closing');
    expect(closing.some((frame) => frame.motion)).toBe(true);
    const restored = active(closing.at(-1));
    expect(restored.key).toBe(start.key);
    for (let index = 0; index < 4; index += 1) {
      expect(Math.abs((restored.rect[index] ?? 0) - (start.rect[index] ?? 0))).toBeLessThan(1);
    }
  });

  it('scales the grid before animating its new rows and accepts a new density during motion', async function () {
    this.timeout(60_000);
    await $('[data-testid="layout-grid"]').click();
    await startTrace();
    await $('[data-testid="zoom-out"]').click();
    const shrinking = await finishTrace('gallery-density');
    expect(shrinking.some((frame) => frame.densityPending)).toBe(true);
    expect(shrinking.some((frame) => frame.motion && !frame.densityPending)).toBe(true);
    await startTrace();
    // Dispatch a rapid pair through the same native command as the UI controls.
    await browser.tauri.execute(async ({ core }) => {
      await core.invoke('viewport_set_grid_density', { payload: { targetHeight: 220 } });
      await core.invoke('viewport_set_grid_density', { payload: { targetHeight: 164 } });
    });
    const reversed = await finishTrace('gallery-density-retarget');
    expect(reversed.some((frame) => frame.motion)).toBe(true);
    expect(reversed.at(-1)?.densityPending).toBe(false);
    expect(reversed.at(-1)?.motion).toBe(false);
  });

  it('respects reduced motion while keeping the image centred', async function () {
    this.timeout(60_000);
    await setMotionPreference(true);
    await startTrace();
    await $('[data-testid="layout-focus"]').click();
    const reduced = await finishTrace('gallery-reduced-motion');
    expect(reduced.some((frame) => frame.motion)).toBe(false);
    const last = reduced.at(-1);
    if (!last) throw new Error('Reduced motion frame missing');
    const photo = active(last);
    expect(
      Math.abs(photo.rect[0] + photo.rect[2] / 2 - last.viewport.x - last.viewport.width / 2),
    ).toBeLessThan(1);
    await $('[data-testid="photo-return"]').click();
    await setMotionPreference(false);
  });
});
