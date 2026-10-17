import { fileURLToPath } from 'node:url';
import { build } from 'vite';

// Run outside WDIO's TypeScript loader, using the same plain Node environment as the production build.
process.env.NODE_ENV = 'production';
const root = fileURLToPath(new URL('../../../apps/desktop/', import.meta.url));
const result = await build({
  root,
  configFile: `${root}/vite.config.ts`,
  mode: 'production',
  logLevel: 'silent',
  build: { write: false, sourcemap: false },
});
if (Array.isArray(result) || !('output' in result)) throw new Error('Expected one finite production build');
const assets = result.output.map((item) => [
  item.fileName,
  Buffer.from(item.type === 'chunk' ? item.code : item.source).toString('base64'),
]);
process.stdout.write(JSON.stringify(assets));
