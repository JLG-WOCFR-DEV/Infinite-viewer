export function isE2EMode(mode: string, canonicalOverride: unknown, compatibilityOverride: unknown): boolean {
  return (
    mode === 'e2e' ||
    ((mode === 'development' || mode === 'test') &&
      (canonicalOverride === '1' || compatibilityOverride === '1'))
  );
}
