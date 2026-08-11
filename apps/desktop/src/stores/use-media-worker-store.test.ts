import { describe, expect, it } from 'vitest';

import { useMediaWorkerStore } from './use-media-worker-store';

describe('media worker recovery state', () => {
  it('holds a structured failure until an explicit retry request', () => {
    const retryGeneration = useMediaWorkerStore.getState().retryGeneration;

    useMediaWorkerStore.getState().observeEvent({
      type: 'jobFailed',
      jobId: 'preview-job',
      retryable: true,
      code: 'queueFull',
    });

    expect(useMediaWorkerStore.getState().lastFailure).toEqual({
      code: 'queueFull',
      retryable: true,
    });
    expect(useMediaWorkerStore.getState().failedJobs).toBe(1);

    useMediaWorkerStore.getState().retryFailedPreviews();

    expect(useMediaWorkerStore.getState().lastFailure).toBeNull();
    expect(useMediaWorkerStore.getState().retryGeneration).toBe(retryGeneration + 1);
  });
});
