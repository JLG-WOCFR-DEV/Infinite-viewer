import { describe, expect, it } from 'vitest';

import { createDiagnosticRuntimeSnapshot } from './use-diagnostic-runtime-snapshot';

describe('createDiagnosticRuntimeSnapshot', () => {
  it('projects library, worker, renderer, and visibility state without retaining their owners', () => {
    const probe = {
      sceneRevision: 7,
      visibleCount: 3,
      overscanCount: 2,
      candidateCount: 5,
      assetCount: 8,
      displayed: null,
    };

    expect(
      createDiagnosticRuntimeSnapshot({
        runtime: 'tauri',
        libraryStatus: 'ready',
        libraryTotal: 8,
        libraryError: null,
        scanIssueCount: 1,
        selectedCount: 2,
        mediaWorkerStatus: {
          health: 'ready',
          available: true,
          activeJobs: 1,
          queuedJobs: 2,
          restartCount: 3,
        },
        mediaCompletedJobs: 4,
        mediaFailedJobs: 5,
        rendererState: {
          ready: true,
          backend: 'vulkan',
          adapter: 'NVIDIA GeForce RTX 4080',
          instanceCount: 8,
          frameIndex: 42,
          lastFrameCpuMs: 0.75,
        },
        probe,
      }),
    ).toEqual({
      runtime: 'tauri',
      libraryStatus: 'ready',
      libraryTotal: 8,
      libraryError: null,
      scanIssueCount: 1,
      selectedCount: 2,
      mediaHealth: 'ready',
      mediaAvailable: true,
      mediaActiveJobs: 1,
      mediaQueuedJobs: 2,
      mediaCompletedJobs: 4,
      mediaFailedJobs: 5,
      mediaRestartCount: 3,
      rendererReady: true,
      rendererBackend: 'vulkan',
      rendererAdapter: 'NVIDIA GeForce RTX 4080',
      instanceCount: 8,
      frameIndex: 42,
      lastFrameCpuMs: 0.75,
      probe,
    });
  });
});
