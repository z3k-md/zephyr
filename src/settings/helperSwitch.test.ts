import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { effectScope, ref } from 'vue';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import type { Snapshot } from '../types';

// Tauri's mocks and the timers hang on a window, which Node doesn't have, and a failed command
// is logged with the page's address.
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('window', { crypto: globalThis.crypto, setTimeout, clearTimeout });
  vi.stubGlobal('location', { pathname: '/', search: '' });
});
afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

interface Reading {
  celsius: number | null;
  needsSetup: boolean;
}

/**
 * A Settings window with a CPU-temperature-like switch on it. The helper reports `reading`,
 * and a save waits until the test answers it, as Windows' permission prompt does.
 */
async function helperWindow(reading: Reading) {
  mockIPC(
    (command) => {
      if (command === 'get_snapshot') return {};
      if (command === 'log_webview') return undefined;
      throw `No command called ${command}`;
    },
    { shouldMockEvents: true }
  );
  // Each test gets a window of its own: the settings and the saves are kept once per page.
  vi.resetModules();
  const { loadSnapshot } = await import('../snapshot');
  const { useHelperSwitch } = await import('./helperSwitch');
  await loadSnapshot();

  const on = ref(false);
  const watching = ref(true);
  const helper = { reading, asked: 0 };
  const prompts: { next: boolean; allow: () => void; refuse: (why: string) => void }[] = [];
  const scope = effectScope();
  const made = scope.run(() =>
    useHelperSwitch({
      enabled: () => on.value,
      save: (next) =>
        new Promise<Snapshot>((resolve, reject) =>
          prompts.push({
            next,
            allow: () => {
              on.value = next;
              resolve({} as Snapshot);
            },
            refuse: reject,
          })
        ),
      watching: () => watching.value,
      status: async () => {
        helper.asked += 1;
        return helper.reading;
      },
      ms: 2000,
      stale: (status) => status.needsSetup && status.celsius === null,
      lines: {
        off: 'Off.',
        on: (status) =>
          status && status.celsius !== null ? `Reading ${status.celsius} °C` : 'Starting…',
      },
    })
  )!;
  return { ...made, on, watching, helper, prompts, unmount: () => scope.stop() };
}

const settle = () => vi.advanceTimersByTimeAsync(0);

test('off, it says so and never asks the helper', async () => {
  const { line, helper, unmount } = await helperWindow({ celsius: 40, needsSetup: false });
  await vi.advanceTimersByTimeAsync(10_000);
  expect(helper.asked).toBe(0);
  expect(line.value).toBe('Off.');
  unmount();
});

test('on and in view, it asks the helper at once and then every interval', async () => {
  const { line, on, watching, helper, unmount } = await helperWindow({
    celsius: null,
    needsSetup: false,
  });
  on.value = true;
  expect(line.value).toBe('Starting…');
  await settle();
  expect(helper.asked).toBe(1);
  helper.reading = { celsius: 41, needsSetup: false };
  await vi.advanceTimersByTimeAsync(2000);
  expect(helper.asked).toBe(2);
  expect(line.value).toBe('Reading 41 °C');

  watching.value = false;
  await vi.advanceTimersByTimeAsync(10_000);
  expect(helper.asked).toBe(2);
  unmount();
});

test('a helper that needs setting up again says so until a save goes through', async () => {
  const { line, stale, on, set, prompts, unmount } = await helperWindow({
    celsius: null,
    needsSetup: true,
  });
  on.value = true;
  await settle();
  expect(stale.value).toBe(true);
  expect(line.value).toBe('The helper needs setting up again for this version of Zephyr.');

  const saving = set(true);
  await settle();
  prompts[0].allow();
  await saving;
  expect(stale.value).toBe(false);
  expect(line.value).toBe('Starting…');
  unmount();
});

test('a reading that still comes through shows over the call to set it up again', async () => {
  const { line, stale, on, unmount } = await helperWindow({ celsius: 39, needsSetup: true });
  on.value = true;
  await settle();
  expect(stale.value).toBe(false);
  expect(line.value).toBe('Reading 39 °C');
  unmount();
});

test('while Windows asks, the line says so, and a refusal says why', async () => {
  const { line, busy, set, prompts, unmount } = await helperWindow({
    celsius: 40,
    needsSetup: false,
  });
  const saving = set(true);
  await settle();
  expect(busy.value).toBe(true);
  expect(line.value).toBe('Waiting for Windows to ask for permission…');

  prompts[0].refuse('Windows was not allowed to set up the helper.');
  await saving;
  expect(busy.value).toBe(false);
  expect(line.value).toBe('Windows was not allowed to set up the helper.');
  unmount();
});

test('the switch turns it the other way from how it is saved', async () => {
  const { on, toggle, prompts, unmount } = await helperWindow({ celsius: 40, needsSetup: false });
  const turningOn = toggle();
  await settle();
  expect(prompts[0].next).toBe(true);
  prompts[0].allow();
  await turningOn;
  expect(on.value).toBe(true);

  const turningOff = toggle();
  await settle();
  expect(prompts[1].next).toBe(false);
  prompts[1].allow();
  await turningOff;
  unmount();
});
