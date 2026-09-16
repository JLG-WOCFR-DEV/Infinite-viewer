import { describe, expect, it } from 'vitest';

import { browseAssetInFolder, buildBrowseFolderTree, parseBrowseFolderPrefix } from './browse-folder-model';

describe('browse-folder-model', () => {
  it('normalizes prefixes and rejects traversal', () => {
    expect(parseBrowseFolderPrefix('\\vacances\\2024\\')).toBe('vacances/2024');
    expect(parseBrowseFolderPrefix('../secret')).toBeNull();
    expect(parseBrowseFolderPrefix('')).toBeNull();
  });

  it('builds a recursive folder tree from relative paths', () => {
    const tree = buildBrowseFolderTree([
      'root.png',
      'travel/a.png',
      'travel/b.png',
      'travel/italy/c.png',
      'home\\desk.png',
    ]);
    expect(tree).toEqual([
      { prefix: 'home', name: 'home', depth: 0, assetCount: 1 },
      { prefix: 'travel', name: 'travel', depth: 0, assetCount: 3 },
      { prefix: 'travel/italy', name: 'italy', depth: 1, assetCount: 1 },
    ]);
  });

  it('scopes a file to its folder and descendants only', () => {
    expect(browseAssetInFolder('travel/italy/c.png', 'travel')).toBe(true);
    expect(browseAssetInFolder('travel-backup/c.png', 'travel')).toBe(false);
    expect(browseAssetInFolder('travel.png', 'travel')).toBe(false);
    expect(browseAssetInFolder('home/desk.png', null)).toBe(true);
  });
});
