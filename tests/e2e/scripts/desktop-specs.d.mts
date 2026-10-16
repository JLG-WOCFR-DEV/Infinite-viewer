export const desktopSpecPatterns: string[];
export const desktopSpecExclusions: string[];
export function desktopSpecSelection(
  args: string[],
  environment?: Record<string, string | undefined>,
): { selectors: string[]; wdioArgs: string[] };
export function discoverDesktopSpecs(e2eRoot: string, selectors?: string[]): Promise<string[]>;
