import { defineConfig } from 'vitest/config';

// Frontend unit tests and the production loader regression, under Node with no DOM.
export default defineConfig({
  test: {
    environment: 'node',
    projects: [
      {
        extends: true,
        test: { name: 'node', include: ['src/**/*.test.{ts,js}', 'extension/**/*.test.js'] },
      },
      {
        // Node's user agent never reads as a Mac, so the tests that branch on isMac run again
        // with one that does.
        extends: true,
        test: {
          name: 'mac',
          include: [
            'src/keys.test.ts',
            'src/bar/emoji/catalog.test.ts',
            'src/bar/platform.test.ts',
          ],
          setupFiles: ['src/keys.mac.ts'],
        },
      },
    ],
  },
});
