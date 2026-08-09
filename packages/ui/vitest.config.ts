import babel from '@rolldown/plugin-babel';
import { defineConfig } from 'vitest/config';

const workspaceRoot = new URL('../..', import.meta.url).pathname;

export default defineConfig({
  plugins: [
    babel({
      plugins: [
        [
          '@stylexjs/babel-plugin',
          {
            dev: true,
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
  test: {
    environment: 'node',
  },
});
