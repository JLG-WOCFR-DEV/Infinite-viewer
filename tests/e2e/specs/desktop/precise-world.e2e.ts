import { expect } from '@wdio/globals';

describe('native precise world coordinates', () => {
  it('preserves fractional placements through IPC, reveal, zoom and native presentation', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed();
    const fixture = await browser.execute(() => {
      const viewport = document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect();
      if (!viewport) throw new Error('Missing viewport');
      return {
        identifiers: [crypto.randomUUID(), crypto.randomUUID()],
        geometry: {
          windowWidth: window.innerWidth,
          windowHeight: window.innerHeight,
          viewport: { x: viewport.x, y: viewport.y, width: viewport.width, height: viewport.height },
          dpiScale: window.devicePixelRatio,
          theme: 'dark',
          instanceCount: 2,
          layoutMode: 'canvas',
        },
      };
    });
    const result = await browser.tauri.execute(async ({ core }, input) => {
      await core.invoke('viewport_sync', { payload: input.geometry });
      await core.invoke('viewport_set_scene', {
        payload: {
          totalAssets: 2,
          windowOffset: 0,
          windowLimit: 32,
          assets: input.identifiers.map((itemId, index) => ({
            itemId,
            assetId: itemId,
            layoutIndex: index,
            aspectRatio: 1,
            quarterTurns: 0,
            straightenDegrees: 0,
            cropRect: [0, 0, 1, 1],
            cropEditing: false,
            cropAspectRatio: null,
            canvasRect: [900_000_000.125 + index * 0.25, -900_000_000, 0.125, 0.125],
            selected: false,
            active: false,
            accessibilityLabel: `Precise placement ${index + 1}`,
          })),
        },
      });
      await core.invoke('viewport_apply_input', {
        batch: {
          events: [
            {
              type: 'zoom',
              x: input.geometry.viewport.width / 2,
              y: input.geometry.viewport.height / 2,
              deltaLog2: 16,
            },
          ],
        },
      });
      await core.invoke('viewport_reveal_item', { payload: { itemId: input.identifiers[0] } });
      const camera = await core.invoke('viewport_apply_input', { batch: { events: [] } });
      await core.invoke('viewport_e2e_gallery_trace', { action: 'start' });
      await core.invoke('viewport_apply_input', {
        batch: { events: [{ type: 'scrollPan', deltaX: -128, deltaY: 128 }] },
      });
      const trace = await core.invoke('viewport_e2e_gallery_trace', { action: 'read' });
      return { camera, trace, visible: await core.invoke('viewport_visibility_snapshot') };
    }, fixture);
    expect(Number(Reflect.get(result.camera ?? {}, 'log2Zoom'))).toBe(8);
    const center = Reflect.get(result.camera ?? {}, 'worldCenter');
    if (!Array.isArray(center)) throw new Error('Missing native camera');
    expect(Math.abs(Number(center[0]) - 900_000_000)).toBeLessThan(10);
    if (!Array.isArray(result.trace)) throw new Error('Missing native trace');
    const poses = Reflect.get(result.trace.at(-1) ?? {}, 'poses');
    if (!Array.isArray(poses) || poses.length !== 2) throw new Error('Missing native presentation poses');
    const rects = poses.map((pose) => Reflect.get(pose ?? {}, 'rect'));
    if (!rects.every((rect) => Array.isArray(rect) && rect.length === 4))
      throw new Error('Invalid native rectangles');
    expect(Number(rects[1][0]) - Number(rects[0][0])).toBeCloseTo(64, 3);
    expect(Number(rects[1][1]) - Number(rects[0][1])).toBeCloseTo(0, 3);
    expect(Number(rects[0][2])).toBeCloseTo(32, 3);
    expect(Number(rects[1][2])).toBeCloseTo(32, 3);
    expect(JSON.stringify(result.visible)).toContain(fixture.identifiers[0]);
    expect(JSON.stringify(result.visible)).toContain(fixture.identifiers[1]);
  });
});
