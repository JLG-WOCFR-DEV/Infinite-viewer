import babel from '@rolldown/plugin-babel';
import react from '@vitejs/plugin-react';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';

const desktopRoot = path.dirname(fileURLToPath(import.meta.url));
const workspaceRoot = path.resolve(desktopRoot, '..', '..');

export default defineConfig(({ mode }) => ({
  clearScreen: false,
  plugins: [
    react(),
    babel({
      plugins: [
        [
          '@stylexjs/babel-plugin',
          {
            dev: mode !== 'production',
            runtimeInjection: true,
            treeshakeCompensation: true,
            unstable_moduleResolution: {
              type: 'commonJS',
              rootDir: workspaceRoot,
            },
          },
        ],
      ],
    }),
  ],
  resolve: {
    dedupe: ['react', 'react-dom'],
  },
  optimizeDeps: {
    exclude: ['@infinite-viewer/contracts', '@infinite-viewer/ui'],
    include: [
      // These imports come from the excluded UI package and the StyleX transform.
      // Discovering them during navigation invalidates already requested dependency chunks.
      '@base-ui/react/tooltip',
      '@stylexjs/stylex/lib/stylex-inject',
      '@base-ui/react/dialog',
      '@base-ui/react/switch',
      '@base-ui/react/tabs',
      '@base-ui/react/autocomplete',
      '@base-ui/react/toggle',
      '@base-ui/react/toggle-group',
    ],
  },
  server: {
    port: 1420,
    strictPort: true,
    fs: {
      allow: [workspaceRoot, desktopRoot],
    },
  },
  build: {
    target: ['es2024', 'safari15'],
    minify: 'esbuild',
    sourcemap: true,
  },
  test: {
    isolate: false,
    pool: 'threads',
    // Extra workers duplicate the shared module graph and jsdom startup.
    maxWorkers: 1,
    environment: 'node',
    include: ['src/**/*.test.{ts,tsx}', '../../packages/**/*.test.ts'],
    coverage: {
      provider: 'v8',
      reporter: ['text', 'json-summary', 'lcov'],
      reportsDirectory: '../../artifacts/coverage/frontend',
      include: [
        'src/hooks/**/*.ts',
        'src/services/**/*.ts',
        'src/stores/**/*.ts',
        '../../packages/contracts/src/**/*.ts',
      ],
      exclude: ['**/*.test.ts', '**/*.d.ts'],
    },
  },
}));
