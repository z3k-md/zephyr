import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { effectScope, nextTick, ref, watch } from 'vue';
import { usePoll } from '../poll';
import { barShown, pageShown } from '../visibility';
import { useViewShown } from './viewShown';

// The poll's timers hang on a window, which Node doesn't have.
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

/**
 * A view as the bar mounts it: it polls while shown and logs what it does. The bar's `view`
 * unmounts it the way a `v-if` does, in the render flush after the change.
 */
function barWithView() {
  const log: string[] = [];
  const view = ref('resources');
  const scope = effectScope();
  scope.run(() => {
    const shown = useViewShown(
      () => log.push('show'),
      () => log.push('hide')
    );
    usePoll(() => log.push('tick'), 1000, shown);
  });
  watch(view, (next) => {
    if (next === 'root') scope.stop();
  });
  return { log, view, unmount: () => scope.stop() };
}

test('a view mounted with the bar showing turns on after it mounts, and ticks', async () => {
  const { log, unmount } = barWithView();
  expect(log).toEqual([]);
  await nextTick();
  expect(log).toEqual(['show', 'tick']);
  unmount();
});

test('a view mounted while the bar is hidden waits for the bar', async () => {
  barShown.value = false;
  const { log, unmount } = barWithView();
  await nextTick();
  expect(log).toEqual([]);
  barShown.value = true;
  await nextTick();
  expect(log).toEqual(['show', 'tick']);
  unmount();
});

test('hiding stops it; reopening into the view shows it again and ticks at once', async () => {
  const { log, unmount } = barWithView();
  await nextTick();
  log.length = 0;
  barShown.value = false;
  await vi.advanceTimersByTimeAsync(5000);
  expect(log).toEqual(['hide']);
  barShown.value = true;
  await nextTick();
  expect(log).toEqual(['hide', 'show', 'tick']);
  unmount();
});

test('a fresh summon that closes the view never shows it again', async () => {
  const { log, view } = barWithView();
  await nextTick();
  barShown.value = false;
  await nextTick();
  log.length = 0;
  // onShown: the bar shows, then decides to open fresh on the main bar, in one turn.
  barShown.value = true;
  view.value = 'root';
  await vi.advanceTimersByTimeAsync(5000);
  expect(log).toEqual([]);
});

test('an unmounted view does nothing more', async () => {
  const { log, unmount } = barWithView();
  await nextTick();
  unmount();
  log.length = 0;
  barShown.value = false;
  barShown.value = true;
  await vi.advanceTimersByTimeAsync(5000);
  expect(log).toEqual([]);
});
