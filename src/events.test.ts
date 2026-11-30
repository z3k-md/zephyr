import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { effectScope } from 'vue';
import { emit } from '@tauri-apps/api/event';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { useEvent } from './events';

// Tauri's mocks stand in for the app. They hang on a window, which Node doesn't have.
beforeEach(() => {
  vi.stubGlobal('window', { crypto: globalThis.crypto });
  mockIPC(() => undefined, { shouldMockEvents: true });
});
afterEach(() => {
  clearMocks();
  vi.unstubAllGlobals();
});

/** How many handlers the stand-in app would still call. */
function subscriptions(): number {
  const internals = (window as unknown as Record<string, { callbacks: Map<number, unknown> }>)
    .__TAURI_INTERNALS__;
  return internals.callbacks.size;
}

test('a view hears an event until it unmounts', async () => {
  const heard: string[] = [];
  // A view's setup runs in a scope that stops when it unmounts.
  const view = effectScope();
  await view.run(() => useEvent('bar-open', (opened) => heard.push(opened)));
  await emit('bar-open', 'clip');
  expect(heard).toEqual(['clip']);

  view.stop();
  expect(subscriptions()).toBe(0);
});

test('a view that unmounts before its subscription is ready still drops it', async () => {
  const view = effectScope();
  const ready = view.run(() => useEvent('bar-open', () => undefined));
  view.stop();
  expect(subscriptions()).toBe(1);

  await ready;
  expect(subscriptions()).toBe(0);
});

test('outside a view there is nothing to end the subscription, so it is refused', () => {
  expect(() => useEvent('bar-open', () => undefined)).toThrow(/outside a view/);
  expect(subscriptions()).toBe(0);
});
