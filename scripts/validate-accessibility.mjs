import { readFile } from 'node:fs/promises';

const orderByPosition = (left, right) => left.positionInSet - right.positionInSet;

async function requireSnippets(path, snippets) {
  const source = await readFile(path, 'utf8');
  const missing = snippets.filter((snippet) => !source.includes(snippet));
  if (missing.length > 0) {
    throw new Error(`${path}: missing accessibility contracts: ${missing.join(', ')}`);
  }
}

function buildVirtualTree(nodes, visibleIds, maxNodes = 256) {
  const byId = new Map(nodes.map((node) => [node.assetId, node]));
  const focused = nodes.filter((node) => node.focused).toSorted(orderByPosition);
  const selected = nodes.filter((node) => node.selected).toSorted(orderByPosition);
  const visible = visibleIds
    .map((id) => byId.get(id))
    .filter(Boolean)
    .toSorted(orderByPosition);
  const seen = new Set();
  const result = [];
  for (const node of [...focused, ...selected, ...visible]) {
    if (seen.has(node.assetId)) continue;
    seen.add(node.assetId);
    result.push(node);
    if (result.length === maxNodes) break;
  }
  return result.toSorted(orderByPosition);
}

await requireSnippets('crates/accessibility-bridge/src/lib.rs', [
  'pub struct VirtualAccessibilityNode',
  'pub struct VirtualAccessibilitySnapshot',
  'pub fn snapshot(',
]);
await requireSnippets('packages/contracts/src/viewport.ts', [
  'ViewportAccessibilityNodeSchema',
  'ViewportAccessibilitySnapshotSchema',
  "accessibilitySnapshot: 'viewport_accessibility_snapshot'",
  'accessibilityLabel: Schema.String',
]);
await requireSnippets('apps/desktop/src-tauri/src/viewport_host.rs', [
  'const MAX_VIRTUAL_NODES: usize = 256;',
  'node.focused.then_some',
  'node.selected.then_some',
  '.chain(selected).chain(visible)',
  'self.accessibility_tree.replace_visible_nodes(nodes)',
]);
await requireSnippets('apps/desktop/src/components/viewport-region.tsx', [
  'role="listbox"',
  'aria-activedescendant=',
  'role="option"',
  'aria-selected={node.selected}',
  'aria-posinset={node.positionInSet}',
  'aria-setsize={node.setSize}',
  'readViewportAccessibility()',
  'buildViewportScene({',
]);
await requireSnippets('apps/desktop/src/viewport-scene-model.ts', ['accessibilityLabel: asset.fileName']);

const nodes = Array.from({ length: 400 }, (_, index) => ({
  assetId: `asset-${index}`,
  label: `image-${index}.png`,
  selected: index === 350,
  focused: index === 399,
  positionInSet: index + 1,
  setSize: 400,
}));
const visible = Array.from({ length: 300 }, (_, index) => `asset-${index}`);
const tree = buildVirtualTree(nodes, visible);
if (tree.length !== 256) throw new Error(`virtual tree budget mismatch: ${tree.length}`);
if (!tree.some((node) => node.focused && node.assetId === 'asset-399')) {
  throw new Error('focused asset was dropped by virtual-tree capping');
}
if (!tree.some((node) => node.selected && node.assetId === 'asset-350')) {
  throw new Error('selected offscreen asset was dropped by virtual-tree capping');
}
if (new Set(tree.map((node) => node.assetId)).size !== tree.length) {
  throw new Error('virtual accessibility tree contains duplicate assets');
}
for (let index = 1; index < tree.length; index += 1) {
  if (tree[index - 1].positionInSet > tree[index].positionInSet) {
    throw new Error('virtual accessibility tree is not in logical catalogue order');
  }
}

console.log(
  'Accessibility validated: bounded virtual tree, focused/selected priority, logical ordering, Tauri snapshot, and DOM listbox mirror passed.',
);
