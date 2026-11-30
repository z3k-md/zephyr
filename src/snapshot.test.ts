import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { loadSnapshot, snapshot } from './snapshot';

// Tauri's mocks stand in for the app. They hang on a window, which Node doesn't have.
beforeEach(() => vi.stubGlobal('window', { crypto: globalThis.crypto }));
afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
});

test('a window fetches its settings once, whoever asks, and follows each change', async () => {
  let fetches = 0;
  mockIPC(
    (command) => {
      if (command !== 'get_snapshot') return undefined;
      fetches += 1;
      return { theme: 'violet' };
    },
    { shouldMockEvents: true }
  );

  // main.ts asks as the page starts, and the window's view asks again as it mounts.
  const [page, view] = await Promise.all([loadSnapshot(), loadSnapshot()]);
  expect(fetches).toBe(1);
  expect(view).toBe(page);
  expect(snapshot.value?.theme).toBe('violet');

  await emit('state-changed', { theme: 'ocean' });
  expect(snapshot.value?.theme).toBe('ocean');
});
