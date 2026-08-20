export function isE2EMode(mode: string, canonicalOverride: unknown, compatibilityOverride: unknown): boolean {
  return mode === 'e2e' || canonicalOverride === '1' || compatibilityOverride === '1';
}
