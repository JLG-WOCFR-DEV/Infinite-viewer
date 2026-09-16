import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { usePhotoSlideshow } from './use-photo-slideshow';

vi.mock('react', () => ({
  useEffect: (setup: () => (() => void) | void) => {
    const cleanup = setup();
    return typeof cleanup === 'function' ? cleanup : undefined;
  },
  useEffectEvent: (callback: unknown) => callback,
}));

describe('usePhotoSlideshow', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
  });

  it('advances to the next index after the configured interval', () => {
    const onAdvanceTo = vi.fn<(index: number) => void>();
    usePhotoSlideshow({
      playing: true,
      layoutMode: 'focus',
      currentIndex: 1,
      total: 3,
      wrap: false,
      shuffle: false,
      intervalMs: 2000,
      onAdvanceTo,
      onStop: vi.fn<() => void>(),
    });
    vi.advanceTimersByTime(1999);
    expect(onAdvanceTo).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onAdvanceTo).toHaveBeenCalledExactlyOnceWith(2);
  });

  it('stops when sequential playback reaches the last image', () => {
    const onStop = vi.fn<() => void>();
    usePhotoSlideshow({
      playing: true,
      layoutMode: 'focus',
      currentIndex: 2,
      total: 3,
      wrap: false,
      shuffle: false,
      intervalMs: 2000,
      onAdvanceTo: vi.fn<(index: number) => void>(),
      onStop,
    });
    vi.advanceTimersByTime(2000);
    expect(onStop).toHaveBeenCalledOnce();
  });
});
