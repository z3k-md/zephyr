import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { effectScope, nextTick, ref } from 'vue';
import { useLater, usePoll } from './poll';
import { barShown, pageShown } from './visibility';

// The timers hang on a window, which Node doesn't have.
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('window', { setTimeout, clearTimeout });
  barShown.value = true;
  pageShown.value = true;
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** Runs `setup` as a component would, handing back what it made and a way to unmount it. */
function mounted<T>(setup: () => T) {
  const scope = effectScope();
  const made = scope.run(setup) as T;
  return { made, unmount: () => scope.stop() };
}

/** Lets a finished run's promise settle so the loop schedules the next one. */
const settle = () => vi.advanceTimersByTimeAsync(0);

test('a poll runs at once, then again the interval after each run finishes', async () => {
  let runs = 0;
  const { unmount } = mounted(() => usePoll(() => (runs += 1), 1000));
  expect(runs).toBe(1);
  await vi.advanceTimersByTimeAsync(999);
  expect(runs).toBe(1);
  await vi.advanceTimersByTimeAsync(1);
  expect(runs).toBe(2);
  await vi.advanceTimersByTimeAsync(3000);
  expect(runs).toBe(5);
  unmount();
});

test('the wait starts when a slow run finishes, not when it began', async () => {
  let runs = 0;
  const task = () => {
    runs += 1;
    return new Promise((done) => setTimeout(done, 500));
  };
  const { unmount } = mounted(() => usePoll(task, 1000));
  expect(runs).toBe(1);
  await vi.advanceTimersByTimeAsync(1400);
  expect(runs).toBe(1);
  await vi.advanceTimersByTimeAsync(100);
  expect(runs).toBe(2);
  unmount();
});

test('a hidden bar or page stops the poll, and showing it runs it at once', async () => {
  let runs = 0;
  const { unmount } = mounted(() => usePoll(() => (runs += 1), 1000));
  barShown.value = false;
  await vi.advanceTimersByTimeAsync(5000);
  expect(runs).toBe(1);
  barShown.value = true;
  expect(runs).toBe(2);
  pageShown.value = false;
  await vi.advanceTimersByTimeAsync(5000);
  expect(runs).toBe(2);
  pageShown.value = true;
  expect(runs).toBe(3);
  await vi.advanceTimersByTimeAsync(1000);
  expect(runs).toBe(4);
  unmount();
});

test('the poll runs only while its own condition holds', async () => {
  let runs = 0;
  const active = ref(false);
  const { unmount } = mounted(() => usePoll(() => (runs += 1), 1000, active));
  await vi.advanceTimersByTimeAsync(5000);
  expect(runs).toBe(0);
  active.value = true;
  await nextTick();
  expect(runs).toBe(1);
  unmount();
});

test('a run still out when the poll restarts never starts a second loop', async () => {
  let runs = 0;
  let finish = () => {};
  const task = () => {
    runs += 1;
    return new Promise<void>((done) => (finish = done));
  };
  const { unmount } = mounted(() => usePoll(task, 1000));
  const first = finish;
  barShown.value = false;
  barShown.value = true;
  expect(runs).toBe(2);
  // The first run comes back after the restart: only the second run's loop goes on.
  first();
  finish();
  await settle();
  await vi.advanceTimersByTimeAsync(1000);
  expect(runs).toBe(3);
  finish();
  await settle();
  await vi.advanceTimersByTimeAsync(1000);
  expect(runs).toBe(4);
  unmount();
});

test('restart runs it now and starts the wait over', async () => {
  let runs = 0;
  const { made, unmount } = mounted(() => usePoll(() => (runs += 1), 1000));
  await vi.advanceTimersByTimeAsync(600);
  made.restart();
  expect(runs).toBe(2);
  await vi.advanceTimersByTimeAsync(600);
  expect(runs).toBe(2);
  await vi.advanceTimersByTimeAsync(400);
  expect(runs).toBe(3);
  unmount();
});

test('a run that throws or rejects keeps the poll going', async () => {
  let runs = 0;
  const task = () => {
    runs += 1;
    if (runs % 2) throw new Error('offline');
    return Promise.reject(new Error('offline'));
  };
  const { unmount } = mounted(() => usePoll(task, 1000));
  await vi.advanceTimersByTimeAsync(3000);
  expect(runs).toBe(4);
  unmount();
});

test('unmounting stops the poll', async () => {
  let runs = 0;
  const { unmount } = mounted(() => usePoll(() => (runs += 1), 1000));
  unmount();
  await vi.advanceTimersByTimeAsync(5000);
  expect(runs).toBe(1);
});

test('later runs a callback after its delay, and drops what is still waiting at unmount', async () => {
  const fired: string[] = [];
  const { made: later, unmount } = mounted(() => useLater());
  later(() => fired.push('soon'), 100);
  later(() => fired.push('late'), 1000);
  await vi.advanceTimersByTimeAsync(100);
  expect(fired).toEqual(['soon']);
  unmount();
  await vi.advanceTimersByTimeAsync(5000);
  expect(fired).toEqual(['soon']);
});
