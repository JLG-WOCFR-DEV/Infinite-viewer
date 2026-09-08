import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const require = createRequire(import.meta.url);
const ts = require('typescript-compiler-api');
const sourcePath = resolve('apps/desktop/src/hooks/viewport-input-coalescing.ts');
const source = await readFile(sourcePath, 'utf8');
const output = ts.transpileModule(source, {
  fileName: sourcePath,
  compilerOptions: {
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.ESNext,
    isolatedModules: true,
    verbatimModuleSyntax: true,
  },
}).outputText;
const moduleUrl = `data:text/javascript;base64,${Buffer.from(output).toString('base64')}`;
const input = await import(moduleUrl);

const drag = input.coalesceViewportInputEvents([
  { type: 'pointerDown', x: 10, y: 20 },
  { type: 'pointerMove', x: 20, y: 30, dtMs: 4 },
  { type: 'pointerMove', x: 35, y: 45, dtMs: 5 },
  { type: 'pointerMove', x: 50, y: 60, dtMs: 7 },
  { type: 'pointerUp' },
]);
assertDeepEqual(
  drag,
  [
    { type: 'pointerDown', x: 10, y: 20 },
    { type: 'pointerMove', x: 50, y: 60, dtMs: 16 },
    { type: 'pointerUp' },
  ],
  'pointer moves must coalesce without crossing down/up boundaries',
);

const navigation = input.coalesceViewportInputEvents([
  { type: 'scrollPan', deltaX: 2, deltaY: -4 },
  { type: 'scrollPan', deltaX: 5, deltaY: -6 },
  { type: 'zoom', x: 100, y: 80, deltaLog2: 0.1 },
  { type: 'zoom', x: 120, y: 90, deltaLog2: 0.2 },
  { type: 'scrollPan', deltaX: -3, deltaY: 1 },
]);
assertDeepEqual(
  navigation,
  [
    { type: 'scrollPan', deltaX: 7, deltaY: -10 },
    { type: 'zoom', x: 120, y: 90, deltaLog2: 0.30000000000000004 },
    { type: 'scrollPan', deltaX: -3, deltaY: 1 },
  ],
  'wheel and pinch events must coalesce only while consecutive',
);

const ticks = input.coalesceViewportInputEvents([
  { type: 'tick', dtMs: 8 },
  { type: 'tick', dtMs: 9 },
]);
assertDeepEqual(ticks, [{ type: 'tick', dtMs: 17 }], 'animation ticks must accumulate');

await validateSourceContracts();
console.log(
  'Viewport input validated: frame coalescing, drag boundaries, wheel/pinch accumulation, logical DPI coordinates and Rust inertia loop contracts.',
);

async function validateSourceContracts() {
  const paths = {
    hook: 'apps/desktop/src/hooks/use-viewport-input.ts',
    region: 'apps/desktop/src/components/viewport-region.tsx',
    service: 'apps/desktop/src/services/viewport-service.ts',
    contract: 'packages/contracts/src/viewport.ts',
    host: 'apps/desktop/src-tauri/src/viewport_host.rs',
    tauri: 'apps/desktop/src-tauri/src/lib.rs',
    shader: 'crates/renderer-wgpu/src/shaders/synthetic.wgsl',
  };
  const entries = await Promise.all(
    Object.entries(paths).map(async ([key, path]) => [key, await readFile(resolve(path), 'utf8')]),
  );
  const files = Object.fromEntries(entries);

  assert(files.hook.includes('requestAnimationFrame'), 'input bridge must flush on display frames');
  assert(files.hook.includes('inFlight'), 'input bridge must serialize Tauri batches');
  assert(files.hook.includes("addEventListener('pointerdown'"), 'pointer input listener is missing');
  assert(files.hook.includes('classifyWheelGesture'), 'mouse/trackpad wheel classification is missing');
  assert(files.hook.includes("addEventListener('wheel'"), 'wheel input listener is missing');
  assert(files.hook.includes("addEventListener('gesturechange'"), 'macOS gesture listener is missing');
  assert(files.hook.includes('RENDERER_REPORT_INTERVAL_MS'), 'React status updates must be throttled');
  assert(files.region.includes('consumeSuppressedClick'), 'drag must suppress the following click pick');
  assert(files.region.includes("touchAction: 'none'"), 'the WebView must not steal touch gestures');
  assert(files.service.includes('applyViewportInput'), 'typed viewport input service is missing');
  assert(files.contract.includes("applyInput: 'viewport_apply_input'"), 'command contract is missing');
  assert(files.host.includes('pub fn apply_input'), 'native host input entry point is missing');
  assert(
    files.host.includes('Vec2::new(payload.viewport.width, payload.viewport.height)'),
    'camera viewport must stay in logical pixels across DPI changes',
  );
  assert(files.tauri.includes('viewport_apply_input'), 'Tauri input command is missing');
  assert(files.tauri.includes('MissedTickBehavior::Skip'), 'inertia ticker must skip missed frames');
  assert(files.tauri.includes('Duration::from_micros(8_333)'), '120 Hz frame target is missing');
  assert(files.shader.includes('camera.zoom * camera.dpi_scale'), 'shader DPI conversion is missing');
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function assertDeepEqual(actual, expected, message) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${message}: ${JSON.stringify({ actual, expected })}`);
  }
}
