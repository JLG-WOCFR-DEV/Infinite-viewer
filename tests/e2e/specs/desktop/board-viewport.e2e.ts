import {
  SourceFolderBatchSchema,
  SourceQueryPageSchema,
  ViewportBoardFitResultSchema,
  BoardCameraPublicationSchema,
} from '@infinite-viewer/contracts';
import { expect } from '@wdio/globals';
import { Schema } from 'effect';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

async function ready(expectedImages: number) {
  await browser.waitUntil(
    async () => {
      const state = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      return (
        Reflect.get(state ?? {}, 'loading') === false &&
        Reflect.get(state ?? {}, 'animating') === false &&
        Reflect.get(state ?? {}, 'error') === false &&
        Number(Reflect.get(state ?? {}, 'residentImages')) === expectedImages
      );
    },
    { timeout: 10_000, interval: 50, timeoutMsg: 'Native document spatial window did not settle' },
  );
}

describe('native independent document viewport', () => {
  it('loads spatial occurrences from SQLite, shares real media, refreshes mutations, saves the camera and reopens', async function () {
    this.timeout(120_000);
    const directory = await mkdtemp(join(tmpdir(), 'iv-document-viewport-'));
    let roots: string[] = [];
    let boardId = '';
    try {
      const bytes = await readFile(
        resolve(
          import.meta.dirname,
          '../../../../apps/desktop/src-tauri/resources/sample-library/01-horizon.png',
        ),
      );
      await writeFile(join(directory, 'source.png'), bytes);
      await $('[data-testid="atlas-app"]').waitForDisplayed();
      const batch = await browser.tauri.execute(async ({ core }, path) => {
        const batchGrantId = await core.invoke('library_e2e_grant_folders', { paths: [path] });
        const admitted = await core.invoke('library_prepare_source_folders', { batchGrantId });
        const grants = Reflect.get(admitted ?? {}, 'scanGrants');
        if (!Array.isArray(grants) || grants.length !== 1) throw new Error('Missing scan grant');
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        if (typeof transform !== 'function') throw new Error('Missing scan callback');
        const callback = Reflect.apply(transform, internals, [() => undefined]);
        await core.invoke('library_scan_source', {
          payload: {
            rootId: Reflect.get(grants[0], 'rootId'),
            folderGrantId: Reflect.get(grants[0], 'folderGrantId'),
            scanId: crypto.randomUUID(),
          },
          onProgress: `__CHANNEL__:${String(callback)}`,
        });
        return admitted;
      }, directory);
      roots = [...Schema.decodeUnknownSync(SourceFolderBatchSchema)(batch).sourceIds];
      const page = await browser.tauri.execute(async ({ core }, sourceIds) => {
        const query = await core.invoke('library_create_source_query', { sourceIds });
        return core.invoke('library_browse_source_query', {
          payload: {
            queryId: Reflect.get(query ?? {}, 'queryId'),
            expectedRevision: Reflect.get(query ?? {}, 'revision'),
            filter: { minimumRating: null, favoriteOnly: false, label: null },
            sort: { field: 'name', direction: 'asc' },
            offset: 0,
            limit: 10,
          },
        });
      }, roots);
      const source = Schema.decodeUnknownSync(SourceQueryPageSchema)(page).items[0]?.asset;
      if (!source) throw new Error('Missing real source');

      const fixture = await browser.execute(() => {
        const rect = document.querySelector('[data-testid="atlas-viewport"]')?.getBoundingClientRect();
        if (!rect) throw new Error('Missing viewport');
        return {
          boardId: crypto.randomUUID(),
          nodes: [crypto.randomUUID(), crypto.randomUUID(), crypto.randomUUID()],
          geometry: {
            windowWidth: window.innerWidth,
            windowHeight: window.innerHeight,
            viewport: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
            dpiScale: window.devicePixelRatio,
            theme: 'dark',
            instanceCount: 1,
            layoutMode: 'canvas',
          },
        };
      });
      boardId = fixture.boardId;
      await browser.tauri.execute(
        async ({ core }, input) => {
          const apply = (expectedRevision: number, command: unknown) =>
            core.invoke('library_board_apply', {
              payload: {
                boardId: input.fixture.boardId,
                expectedRevision,
                operationId: crypto.randomUUID(),
                command,
              },
            });
          await apply(0, { CreateDocument: { name: 'Native document' } });
          await apply(0, {
            EditNodes: {
              mutations: input.fixture.nodes.map((id, index) => ({
                AddAsset: {
                  id,
                  asset_id: input.source.assetId,
                  location_key: input.source.locationKey,
                  parent: null,
                  transform: {
                    rect: {
                      x: index === 2 ? 100_000 : index === 0 ? -160 : 80,
                      y: -60,
                      width: 120,
                      height: 120,
                    },
                    rotation_degrees: 0,
                    crop: null,
                  },
                },
              })),
            },
          });
          await core.invoke('viewport_sync', { payload: input.fixture.geometry });
          await core.invoke('viewport_set_scene', {
            payload: {
              boardContext: { boardId: input.fixture.boardId, revision: 1 },
              totalAssets: 0,
              windowOffset: 0,
              windowLimit: 0,
              assets: [],
            },
          });
        },
        { fixture, source },
      );
      await ready(2);
      let snapshot = await browser.tauri.execute(async ({ core }) => ({
        window: await core.invoke('viewport_board_snapshot'),
        surface: await core.invoke('viewport_e2e_surface_snapshot'),
      }));
      expect(JSON.stringify(snapshot.window)).toContain(fixture.nodes[0]);
      expect(JSON.stringify(snapshot.window)).toContain(fixture.nodes[1]);
      expect(JSON.stringify(snapshot.window)).not.toContain(fixture.nodes[2]);
      await browser.waitUntil(
        async () => {
          const surface = await browser.tauri.execute(({ core }) =>
            core.invoke('viewport_e2e_surface_snapshot'),
          );
          return Number(Reflect.get(surface ?? {}, 'texturedAssets')) === 1;
        },
        { timeout: 10_000, interval: 50, timeoutMsg: 'Shared real document media was not uploaded' },
      );
      // Live camera input stays native; crossing to the distant region changes spatial residency.
      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_apply_input', {
          batch: { events: [{ type: 'scrollPan', deltaX: -100_000, deltaY: 0 }] },
        }),
      );
      await ready(1);
      snapshot = await browser.tauri.execute(async ({ core }) => ({
        window: await core.invoke('viewport_board_snapshot'),
        surface: await core.invoke('viewport_e2e_surface_snapshot'),
      }));
      expect(JSON.stringify(snapshot.window)).toContain(fixture.nodes[2]);
      expect(JSON.stringify(snapshot.window)).not.toContain(fixture.nodes[0]);
      await browser.tauri.execute(async ({ core }, input) => {
        await core.invoke('library_board_apply', {
          payload: {
            boardId: input.boardId,
            expectedRevision: 1,
            operationId: crypto.randomUUID(),
            command: {
              EditNodes: {
                mutations: [
                  {
                    Transform: {
                      id: input.nodes[2],
                      transform: {
                        rect: { x: 0, y: 0, width: 120, height: 120 },
                        rotation_degrees: 90,
                        crop: null,
                      },
                    },
                  },
                ],
              },
            },
          },
        });
      }, fixture);
      await ready(0);
      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_set_scene', {
          payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
        }),
      );
      const savedRevision = await browser.tauri.execute(async ({ core }, id) => {
        const listed = await core.invoke('library_board_documents', {
          after: null,
          includeDeleted: false,
          limit: 100,
        });
        const docs = Reflect.get(listed ?? {}, 'documents');
        const doc = Array.isArray(docs)
          ? docs.find((item) => Reflect.get(item ?? {}, 'boardId') === id)
          : null;
        if (!doc) throw new Error('Persisted document missing');
        return Number(Reflect.get(doc, 'revision'));
      }, boardId);
      expect(savedRevision).toBe(3);
      await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_set_scene', {
            payload: {
              boardContext: { boardId: input.id, revision: input.revision },
              totalAssets: 0,
              windowOffset: 0,
              windowLimit: 0,
              assets: [],
            },
          }),
        { id: boardId, revision: savedRevision },
      );
      await ready(0); // Reopening preserves the native camera at the distant region.
      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_apply_input', {
          batch: { events: [{ type: 'scrollPan', deltaX: 100_000, deltaY: 0 }] },
        }),
      );
      await ready(3);
      expect(
        await browser.tauri.execute(async ({ core }, id) => {
          try {
            await core.invoke('viewport_set_scene', {
              payload: {
                boardContext: { boardId: id, revision: 1 },
                totalAssets: 0,
                windowOffset: 0,
                windowLimit: 0,
                assets: [],
              },
            });
            return false;
          } catch {
            return true;
          }
        }, boardId),
      ).toBe(true);
      // A refused open must leave the active document's native spatial IO usable.
      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_apply_input', {
          batch: { events: [{ type: 'scrollPan', deltaX: -100_000, deltaY: 0 }] },
        }),
      );
      await ready(0);
      await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_apply_input', {
          batch: { events: [{ type: 'scrollPan', deltaX: 100_000, deltaY: 0 }] },
        }),
      );
      await ready(3);
      await browser.tauri.execute(async ({ core }, input) => {
        await core.invoke('library_board_apply', {
          payload: {
            boardId: input.boardId,
            expectedRevision: 3,
            operationId: crypto.randomUUID(),
            command: {
              EditNodes: {
                mutations: [
                  {
                    Transform: {
                      id: input.nodes[2],
                      transform: {
                        rect: { x: 900_000_000.125, y: 0, width: 120, height: 120 },
                        rotation_degrees: 90,
                        crop: null,
                      },
                    },
                  },
                ],
              },
            },
          },
        });
      }, fixture);
      await ready(2);
      const fit = async (
        target: { type: 'all' | 'selected' } | { type: 'nodes' | 'allExcept'; nodeIds: string[] },
      ) =>
        Schema.decodeUnknownSync(ViewportBoardFitResultSchema)(
          await browser.tauri.execute(
            ({ core }, input) => core.invoke('viewport_board_fit', { payload: input }),
            {
              boardContext: { boardId, revision: 4 },
              target,
            },
          ),
        );
      expect((await fit({ type: 'all' })).fitted).toBe(true);
      await ready(3);
      const fittedCamera = await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_replay_input', { batch: { events: [] } }),
      );
      expect(Number(Reflect.get(fittedCamera ?? {}, 'log2Zoom'))).toBeLessThan(-8);
      expect((await fit({ type: 'nodes', nodeIds: [fixture.nodes[2]!] })).fitted).toBe(true);
      await ready(1);
      const farWindow = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      expect(JSON.stringify(farWindow)).toContain(fixture.nodes[2]);
      expect(JSON.stringify(farWindow)).not.toContain(fixture.nodes[0]);
      expect((await fit({ type: 'allExcept', nodeIds: [fixture.nodes[2]!] })).fitted).toBe(true);
      await ready(2);
      expect((await fit({ type: 'nodes', nodeIds: [] })).fitted).toBe(false);
      const settled = await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_replay_input', { batch: { events: [] } }),
      );
      expect(Reflect.get(settled ?? {}, 'animating')).toBe(false);
      const large = await browser.tauri.execute(
        async ({ core }, input) => {
          let revision = 4;
          let lastNode = '';
          for (let offset = 0; offset < 3000; offset += 256) {
            const mutations = Array.from({ length: Math.min(256, 3000 - offset) }, (_, local) => {
              const index = offset + local;
              const id = crypto.randomUUID();
              lastNode = id;
              return {
                AddAsset: {
                  id,
                  asset_id: input.source.assetId,
                  location_key: input.source.locationKey,
                  parent: null,
                  transform: {
                    rect: {
                      x: (index % 100) * 1800 - 90_000,
                      y: Math.floor(index / 100) * 1800 - 27_000,
                      width: 10,
                      height: 10,
                    },
                    rotation_degrees: 0,
                    crop: null,
                  },
                },
              };
            });
            // oxlint-disable-next-line eslint/no-await-in-loop -- Each bounded transaction needs the revision committed by its predecessor.
            const result = await core.invoke('library_board_apply', {
              payload: {
                boardId: input.boardId,
                expectedRevision: revision,
                operationId: crypto.randomUUID(),
                command: { EditNodes: { mutations } },
              },
            });
            revision = Number(Reflect.get(result ?? {}, 'revision'));
          }
          await core.invoke('viewport_board_fit', {
            payload: { boardContext: { boardId: input.boardId, revision }, target: { type: 'all' } },
          });
          return { revision, lastNode };
        },
        { boardId, source },
      );
      await ready(1024);
      const overview = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      expect(Reflect.get(overview ?? {}, 'overviewNodes')).toBe(3003);
      expect(Number(Reflect.get(overview ?? {}, 'overviewCells'))).toBeLessThanOrEqual(2048);
      expect(Number(Reflect.get(overview ?? {}, 'overviewDrawMarks'))).toBeGreaterThanOrEqual(2);
      expect(Reflect.get(overview ?? {}, 'truncated')).toBe(true);
      const selected = await browser.tauri.execute(async ({ core }, documentId) => {
        const header = await core.invoke('library_board_read', { boardId: documentId });
        return core.invoke('viewport_board_select', {
          payload: {
            boardContext: { boardId: documentId, revision: Reflect.get(header ?? {}, 'revision') },
            action: { type: 'all' },
          },
        });
      }, fixture.boardId);
      expect(Reflect.get(selected ?? {}, 'selectedCount')).toBe(3003);
      expect(Object.keys(selected ?? {}).toSorted()).toEqual([
        'activeNodeId',
        'boardId',
        'revision',
        'selectedCount',
      ]);
      const selectedFit = await browser.tauri.execute(
        ({ core }, input) => core.invoke('viewport_board_fit', { payload: input }),
        { boardContext: { boardId, revision: large.revision }, target: { type: 'selected' } },
      );
      expect(Schema.decodeUnknownSync(ViewportBoardFitResultSchema)(selectedFit).fitted).toBe(true);
      await ready(1024);

      const revealed = await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_reveal_overview', {
            payload: {
              boardContext: { boardId: input.boardId, revision: input.revision },
              x: 24.5,
              y: input.height / 2,
            },
          }),
        { boardId, revision: large.revision, height: fixture.geometry.viewport.height },
      );
      expect(Reflect.get(revealed ?? {}, 'revealed')).toBe(true);
      expect(Number(Reflect.get(revealed ?? {}, 'count'))).toBeGreaterThanOrEqual(3000);
      await ready(1024);
      const cluster = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      expect(Reflect.get(cluster ?? {}, 'overviewNodes')).toBe(3002);
      await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_fit', {
            payload: {
              boardContext: { boardId: input.boardId, revision: input.revision },
              target: { type: 'nodes', nodeIds: [input.lastNode] },
            },
          }),
        { boardId, ...large },
      );
      await ready(1);
      const refined = await browser.tauri.execute(({ core }) => core.invoke('viewport_board_snapshot'));
      expect(JSON.stringify(refined)).toContain(large.lastNode);
      expect(Reflect.get(refined ?? {}, 'overviewNodes')).toBe(1);

      const bulkMove = await browser.tauri.execute(
        async ({ core }, input) => {
          const context = await core.invoke('viewport_board_gesture_context', {
            boardContext: { boardId: input.boardId, revision: input.revision },
          });
          const camera = await core.invoke('viewport_replay_input', { batch: { events: [] } });
          const zoom = Number(Reflect.get(camera ?? {}, 'log2Zoom'));
          // This fixture opens the native scene directly; its viewport is not backed by a DOM listbox.
          const rect = input.viewport;
          const interactionId = crypto.randomUUID();
          await core.invoke('viewport_board_gesture', {
            payload: {
              context,
              interactionId,
              action: { type: 'begin', x: rect.width / 2, y: rect.height / 2, pan: false },
            },
          });
          await core.invoke('viewport_board_gesture', {
            payload: {
              context,
              interactionId,
              action: { type: 'update', x: rect.width / 2 + 40, y: rect.height / 2 + 20, dtMs: 16 },
            },
          });
          const first = await core.invoke('viewport_board_gesture', {
            payload: { context, interactionId, action: { type: 'end' } },
          });
          const replay = await core.invoke('viewport_board_gesture', {
            payload: { context, interactionId, action: { type: 'end' } },
          });
          const doc = Reflect.get(first ?? {}, 'document');
          const replayDoc = Reflect.get(replay ?? {}, 'document');
          if (
            Reflect.get(doc ?? {}, 'nodeCount') !== 3003 ||
            Reflect.get(replayDoc ?? {}, 'revision') !== Reflect.get(doc ?? {}, 'revision')
          )
            throw new Error('Global move/replayed end did not return the semantic receipt');
          return {
            revision: Number(Reflect.get(doc ?? {}, 'revision')),
            center: Reflect.get(camera ?? {}, 'worldCenter'),
            delta: [40 / 2 ** zoom, 20 / 2 ** zoom],
          };
        },
        { boardId, revision: large.revision, viewport: fixture.geometry.viewport },
      );
      await ready(1);
      await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_fit', {
            payload: {
              boardContext: { boardId: input.boardId, revision: input.revision },
              target: { type: 'nodes', nodeIds: [input.lastNode] },
            },
          }),
        { boardId, lastNode: large.lastNode, revision: bulkMove.revision },
      );
      await ready(1);
      const afterBulk = await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_replay_input', { batch: { events: [] } }),
      );
      const center = Reflect.get(afterBulk ?? {}, 'worldCenter');
      if (!Array.isArray(center) || !Array.isArray(bulkMove.center))
        throw new Error('Missing camera proof of global translation');
      expect(Number(center[0]) - Number(bulkMove.center[0])).toBeCloseTo(bulkMove.delta[0]!, 5);
      expect(Number(center[1]) - Number(bulkMove.center[1])).toBeCloseTo(bulkMove.delta[1]!, 5);
      const allSelected = await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_select', {
            payload: { boardContext: input, action: { type: 'read' } },
          }),
        { boardId, revision: bulkMove.revision },
      );
      expect(Reflect.get(allSelected ?? {}, 'selectedCount')).toBe(3003);
      const lastZoom = Number(Reflect.get(afterBulk ?? {}, 'log2Zoom'));
      await browser.tauri.execute(
        ({ core }, context) =>
          core.invoke('viewport_board_fit', {
            payload: { boardContext: context, target: { type: 'selected' } },
          }),
        { boardId, revision: bulkMove.revision },
      );
      await ready(1024);
      const globalResize = await browser.tauri.execute(
        async ({ core }, input) => {
          const context = await core.invoke('viewport_board_gesture_context', { boardContext: input });
          const handles = await core.invoke('viewport_e2e_board_resize_points');
          if (
            !Array.isArray(handles) ||
            handles.length !== 4 ||
            !Array.isArray(handles[0]) ||
            !Array.isArray(handles[3])
          )
            throw new Error('Missing thin selection resize grips');
          const x = Number(handles[3][0]),
            y = Number(handles[3][1]);
          const interactionId = crypto.randomUUID();
          await core.invoke('viewport_board_gesture', {
            payload: { context, interactionId, action: { type: 'begin', x, y, pan: false } },
          });
          await core.invoke('viewport_board_gesture', {
            payload: {
              context,
              interactionId,
              action: {
                type: 'update',
                x: x + (x - Number(handles[0][0])) * 0.1,
                y: y + (y - Number(handles[0][1])) * 0.1,
                dtMs: 16,
              },
            },
          });
          const result = await core.invoke('viewport_board_gesture', {
            payload: { context, interactionId, action: { type: 'end' } },
          });
          const repeated = await core.invoke('viewport_board_gesture', {
            payload: { context, interactionId, action: { type: 'end' } },
          });
          if (JSON.stringify(result) !== JSON.stringify(repeated))
            throw new Error('Resize end did not replay its receipt');
          return Reflect.get(result ?? {}, 'document');
        },
        { boardId, revision: bulkMove.revision },
      );
      expect(Reflect.get(globalResize ?? {}, 'nodeCount')).toBe(3003);
      const resizeRevision = Number(Reflect.get(globalResize ?? {}, 'revision'));
      expect(resizeRevision).toBe(bulkMove.revision + 1);
      await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_fit', {
            payload: {
              boardContext: { boardId: input.boardId, revision: input.revision },
              target: { type: 'nodes', nodeIds: [input.lastNode] },
            },
          }),
        { boardId, revision: resizeRevision, lastNode: large.lastNode },
      );
      await ready(1);
      const resizedCamera = await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_replay_input', { batch: { events: [] } }),
      );
      expect(Number(Reflect.get(resizedCamera ?? {}, 'log2Zoom')) - lastZoom).toBeCloseTo(-Math.log2(1.1), 3);
      const globalStep = await browser.tauri.execute(
        async ({ core }, input) => {
          const context = await core.invoke('viewport_board_gesture_context', { boardContext: input });
          const payload = { context, interactionId: crypto.randomUUID(), direction: 'shrink' };
          const result = await core.invoke('viewport_board_scale_selected', { payload });
          const repeated = await core.invoke('viewport_board_scale_selected', { payload });
          let mismatch = false;
          try {
            await core.invoke('viewport_board_scale_selected', {
              payload: { ...payload, direction: 'grow' },
            });
          } catch {
            mismatch = true;
          }
          const header = await core.invoke('library_board_read', { boardId: input.boardId });
          return { result, repeated, mismatch, header };
        },
        { boardId, revision: resizeRevision },
      );
      expect(globalStep.repeated).toEqual(globalStep.result);
      expect(globalStep.mismatch).toBe(true);
      expect(Reflect.get(Reflect.get(globalStep.result ?? {}, 'selection') ?? {}, 'selectedCount')).toBe(
        3003,
      );
      const stepRevision = Number(Reflect.get(globalStep.header ?? {}, 'revision'));
      expect(stepRevision).toBe(resizeRevision + 1);
      await browser.tauri.execute(
        ({ core }, input) =>
          core.invoke('viewport_board_fit', {
            payload: {
              boardContext: { boardId: input.boardId, revision: input.revision },
              target: { type: 'nodes', nodeIds: [input.lastNode] },
            },
          }),
        { boardId, revision: stepRevision, lastNode: large.lastNode },
      );
      await ready(1);
      const stepCamera = await browser.tauri.execute(({ core }) =>
        core.invoke('viewport_replay_input', { batch: { events: [] } }),
      );
      expect(
        Number(Reflect.get(stepCamera ?? {}, 'log2Zoom')) -
          Number(Reflect.get(resizedCamera ?? {}, 'log2Zoom')),
      ).toBeCloseTo(-Math.log2(0.9), 7);
      await browser.tauri.execute(
        ({ core }, context) =>
          core.invoke('viewport_board_fit', {
            payload: { boardContext: context, target: { type: 'selected' } },
          }),
        { boardId, revision: stepRevision },
      );
      await ready(1024);
      const cameraAck = await browser.tauri.execute(async ({ core }, id) => {
        const event = 'viewport://board-camera-saved';
        const internals = Reflect.get(window, '__TAURI_INTERNALS__');
        const transform = Reflect.get(internals ?? {}, 'transformCallback');
        const unregister = Reflect.get(internals ?? {}, 'unregisterCallback');
        if (typeof transform !== 'function' || typeof unregister !== 'function')
          throw new Error('Missing event callbacks');
        let received: ((value: unknown) => void) | undefined;
        const published = new Promise<unknown>((resolveEvent) => {
          received = resolveEvent;
        });
        const handler = Reflect.apply(transform, internals, [
          (raw: unknown) => {
            const payload = Reflect.get(raw ?? {}, 'payload');
            if (Reflect.get(payload ?? {}, 'boardId') === id) received?.(payload);
          },
        ]);
        const eventId = await core.invoke('plugin:event|listen', { event, target: { kind: 'Any' }, handler });
        let timer: ReturnType<typeof setTimeout> | undefined;
        try {
          const before = await core.invoke('viewport_board_snapshot');
          await core.invoke('viewport_board_save', { boardId: id });
          const publication = await Promise.race([
            published,
            new Promise<never>((_, reject) => {
              timer = setTimeout(() => reject(new Error('Camera revision was not published')), 5000);
            }),
          ]);
          const publicationSnapshot = await core.invoke('viewport_board_camera_publication');
          const after = await core.invoke('viewport_board_snapshot');
          const selection = await core.invoke('viewport_board_select', {
            payload: {
              boardContext: { boardId: id, revision: Reflect.get(after ?? {}, 'revision') },
              action: { type: 'read' },
            },
          });
          await core.invoke('viewport_board_save', { boardId: id });
          const unchanged = await core.invoke('viewport_board_snapshot');
          return { before, after, unchanged, selection, publication, publicationSnapshot };
        } finally {
          clearTimeout(timer);
          const events = Reflect.get(window, '__TAURI_EVENT_PLUGIN_INTERNALS__');
          const remove = Reflect.get(events ?? {}, 'unregisterListener');
          if (typeof remove === 'function') Reflect.apply(remove, events, [event, eventId]);
          await core.invoke('plugin:event|unlisten', { event, eventId });
          Reflect.apply(unregister, internals, [handler]);
        }
      }, boardId);
      const publication = Schema.decodeUnknownSync(BoardCameraPublicationSchema)(cameraAck.publication);
      expect(Schema.decodeUnknownSync(BoardCameraPublicationSchema)(cameraAck.publicationSnapshot)).toEqual({
        ...publication,
        previousRevision: publication.revision,
      });
      expect(publication).toMatchObject({
        boardId,
        previousRevision: stepRevision,
        revision: stepRevision + 1,
        selection: { selectedCount: 3003 },
      });
      expect(Reflect.get(cameraAck.after ?? {}, 'revision')).toBe(stepRevision + 1);
      expect(Reflect.get(cameraAck.unchanged ?? {}, 'revision')).toBe(stepRevision + 1);
      expect(Reflect.get(cameraAck.after ?? {}, 'loading')).toBe(false);
      expect(Reflect.get(cameraAck.selection ?? {}, 'selectedCount')).toBe(3003);
      for (const key of [
        'residentNodes',
        'overviewNodes',
        'overviewCells',
        'overviewDrawMarks',
        'truncated',
        'nodeIds',
      ]) {
        expect(Reflect.get(cameraAck.after ?? {}, key)).toEqual(Reflect.get(cameraAck.before ?? {}, key));
        expect(Reflect.get(cameraAck.unchanged ?? {}, key)).toEqual(Reflect.get(cameraAck.after ?? {}, key));
      }
    } finally {
      if (boardId)
        await browser.tauri.execute(async ({ core }, id) => {
          await core.invoke('viewport_set_scene', {
            payload: { totalAssets: 0, windowOffset: 0, windowLimit: 0, assets: [] },
          });
          const listed = await core.invoke('library_board_documents', {
            after: null,
            includeDeleted: false,
            limit: 100,
          });
          const docs = Reflect.get(listed ?? {}, 'documents');
          const doc = Array.isArray(docs)
            ? docs.find((item) => Reflect.get(item ?? {}, 'boardId') === id)
            : null;
          if (doc)
            await core.invoke('library_board_apply', {
              payload: {
                boardId: id,
                expectedRevision: Reflect.get(doc, 'revision'),
                operationId: crypto.randomUUID(),
                command: { SetDeleted: { deleted: true } },
              },
            });
        }, boardId);
      await browser.tauri.execute(
        ({ core }, ids) =>
          Promise.all(ids.map((rootId) => core.invoke('library_remove_chosen_source', { rootId }))),
        roots,
      );
      await rm(directory, { recursive: true, force: true });
    }
  });
});
