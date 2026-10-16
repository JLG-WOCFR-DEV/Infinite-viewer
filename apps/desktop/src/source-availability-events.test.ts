import { describe, expect, it, vi } from 'vitest';
import { RECENT_LIBRARIES_REFRESH_EVENT } from './hooks/use-library-switcher';
import { subscribeSourceAvailabilityRefresh } from './source-availability-events';

describe('chosen-source availability lifecycle', () => {
  it('refreshes on source changes and foreground return, then releases both listeners', () => {
    const target = new EventTarget();
    const refresh = vi.fn<() => void>();
    const dispose = subscribeSourceAvailabilityRefresh(target, refresh);
    target.dispatchEvent(new Event(RECENT_LIBRARIES_REFRESH_EVENT));
    expect(refresh).toHaveBeenCalledTimes(1);
    target.dispatchEvent(new Event('focus'));
    expect(refresh).toHaveBeenCalledTimes(2);
    dispose();
    target.dispatchEvent(new Event(RECENT_LIBRARIES_REFRESH_EVENT));
    target.dispatchEvent(new Event('focus'));
    expect(refresh).toHaveBeenCalledTimes(2);
  });
});
