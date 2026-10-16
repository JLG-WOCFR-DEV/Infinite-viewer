import { RECENT_LIBRARIES_REFRESH_EVENT } from './hooks/use-library-switcher';

export function subscribeSourceAvailabilityRefresh(target: EventTarget, refresh: () => void): () => void {
  target.addEventListener(RECENT_LIBRARIES_REFRESH_EVENT, refresh);
  target.addEventListener('focus', refresh);
  return () => {
    target.removeEventListener(RECENT_LIBRARIES_REFRESH_EVENT, refresh);
    target.removeEventListener('focus', refresh);
  };
}
