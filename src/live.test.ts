import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { effectScope } from 'vue';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { updateWaiting } from './api';
import { useLive } from './live';

// Tauri's mocks stand in for the app. They hang on a window, which Node doesn't have, and a
// failed command is logged with the page's address.
beforeEach(() => {
  vi.stubGlobal('window', { crypto: globalThis.crypto });
  vi.stubGlobal('location', { pathname: '/', search: '' });
});
afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

/** A stand-in app whose `update_waiting` command answers when the test says so. */
function app() {
  let answer!: (version: string | null) => void;
  let fail!: (error: string) => void;
  const reply = new Promise<string | null>((resolve, reject) => {
    answer = resolve;
    fail = reject;
  });
  let asked!: () => void;
  const fetching = new Promise<void>((resolve) => (asked = resolve));
  mockIPC(
    (command) => {
      if (command !== 'update_waiting') return undefined;
      asked();
      return reply;
    },
    { shouldMockEvents: true }
  );
  return { answer, fail, fetching };
}

/** The value as a view would hold it, and the view's unmount. */
function view() {
  const scope = effectScope();
  const waiting = scope.run(() => useLive('update-waiting', updateWaiting))!;
  return { waiting, unmount: () => scope.stop() };
}

const settled = () => new Promise((resolve) => setTimeout(resolve));

test('the fetched value shows, then each event replaces it until the view unmounts', async () => {
  const { answer, fetching } = app();
  const { waiting, unmount } = view();
  expect(waiting.value).toBeNull();

  await fetching;
  answer('2.11.0');
  await settled();
  expect(waiting.value).toBe('2.11.0');

  await emit('update-waiting', '2.12.0');
  expect(waiting.value).toBe('2.12.0');

  unmount();
  // The stand-in app warns that nobody is listening any more.
  vi.spyOn(console, 'warn').mockImplementation(() => undefined);
  await emit('update-waiting', '2.13.0');
  expect(waiting.value).toBe('2.12.0');
});

test('an event that arrives while the fetch is out wins over its reply', async () => {
  const { answer, fetching } = app();
  const { waiting, unmount } = view();

  await fetching;
  await emit('update-waiting', '2.12.0');
  answer('2.11.0');
  await settled();
  expect(waiting.value).toBe('2.12.0');
  unmount();
});

test('a fetch that fails leaves the value unset, and events still land', async () => {
  const { fail, fetching } = app();
  const { waiting, unmount } = view();

  await fetching;
  fail('offline');
  await settled();
  expect(waiting.value).toBeNull();

  await emit('update-waiting', '2.12.0');
  expect(waiting.value).toBe('2.12.0');
  unmount();
});
