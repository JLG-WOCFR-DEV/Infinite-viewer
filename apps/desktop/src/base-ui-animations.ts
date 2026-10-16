/**
 * WebKit does not settle `Animation.finished` after a canceled exit.
 * Base UI then leaves the popup mounted. Chromium's AppleWebKit token is not that engine.
 */
export function baseUiAnimationsDisabled(userAgent: string): boolean {
  return (
    userAgent.includes('AppleWebKit') && !userAgent.includes('Chrome') && !userAgent.includes('Chromium')
  );
}
