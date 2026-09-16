export const MAX_BROWSE_FOLDER_DEPTH = 6;
export const MAX_BROWSE_FOLDERS = 256;
export const MAX_BROWSE_FOLDER_PREFIX_CHARS = 240;

export interface BrowseFolderNode {
  readonly prefix: string;
  readonly name: string;
  readonly depth: number;
  readonly assetCount: number;
}

export function normalizeBrowsePath(value: string): string {
  return value
    .replaceAll('\\', '/')
    .split('/')
    .filter((part) => part.length > 0 && part !== '.')
    .join('/');
}

export function parseBrowseFolderPrefix(value: unknown): string | null {
  if (typeof value !== 'string') return null;
  const normalized = normalizeBrowsePath(value);
  if (
    normalized.length === 0 ||
    normalized.includes('..') ||
    normalized.length > MAX_BROWSE_FOLDER_PREFIX_CHARS
  ) {
    return null;
  }
  if (normalized.split('/').length > MAX_BROWSE_FOLDER_DEPTH) return null;
  return normalized;
}

export function browseAssetInFolder(relativePath: string, prefix: string | null): boolean {
  if (!prefix) return true;
  const path = normalizeBrowsePath(relativePath);
  return path.startsWith(`${prefix}/`);
}

export function parentBrowseFolders(relativePath: string): ReadonlyArray<string> {
  const parts = normalizeBrowsePath(relativePath)
    .split('/')
    .filter((part) => part.length > 0);
  if (parts.length <= 1) return [];
  parts.pop();
  const prefixes: string[] = [];
  for (let index = 0; index < parts.length && index < MAX_BROWSE_FOLDER_DEPTH; index += 1) {
    prefixes.push(parts.slice(0, index + 1).join('/'));
  }
  return prefixes;
}

export function buildBrowseFolderTree(relativePaths: ReadonlyArray<string>): ReadonlyArray<BrowseFolderNode> {
  const counts = new Map<string, number>();
  for (const relativePath of relativePaths) {
    for (const prefix of parentBrowseFolders(relativePath)) {
      counts.set(prefix, (counts.get(prefix) ?? 0) + 1);
    }
  }
  return [...counts.entries()]
    .toSorted(([left], [right]) => left.localeCompare(right, 'fr', { sensitivity: 'base' }))
    .slice(0, MAX_BROWSE_FOLDERS)
    .map(([prefix, assetCount]) => ({
      prefix,
      name: prefix.slice(prefix.lastIndexOf('/') + 1),
      depth: prefix.split('/').length - 1,
      assetCount,
    }));
}
