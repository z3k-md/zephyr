// Countdown timers ("timer 5m tea") and focus sessions ("focus 50m", "focus deep work"):
// starting one, and running ones ticking down. Enter on a running timer cancels it; Enter on
// a running focus session ends it.

import { onUnmounted, ref, watch, type Ref } from 'vue';
import { errorMessage, timerCancel, timerStart } from '../api';
import type { Snapshot } from '../types';
import { barShown } from '../visibility';
import { timerRows as buildTimerRows } from './timers';

export function useTimers(ctx: {
  snapshot: Ref<Snapshot | null>;
  /** The text the shown results are for. */
  typed: () => string;
  query: Ref<string>;
  notice: Ref<string | null>;
}) {
  const { snapshot, typed, query, notice } = ctx;

  // Running timers count down by the second while the bar shows them.
  const now = ref(Date.now());
  let tick = 0;
  watch(
    () => barShown.value && !!snapshot.value?.timers?.length,
    (ticking) => {
      window.clearInterval(tick);
      tick = 0;
      if (!ticking) return;
      now.value = Date.now();
      tick = window.setInterval(() => (now.value = Date.now()), 1000);
    },
    { immediate: true }
  );
  onUnmounted(() => window.clearInterval(tick));

  /** Timer and focus rows to lead the list with, and which one takes Enter (null leaves it). */
  function timerRows() {
    const settings = snapshot.value;
    return buildTimerRows(typed(), settings?.timers ?? [], settings?.focus?.seconds, now.value);
  }

  async function startTimer(seconds: number, label: string, focus = false) {
    const replaced = focus ? snapshot.value?.timers?.find((timer) => timer.focus) : undefined;
    try {
      await timerStart(seconds, label, focus);
      query.value = '';
      notice.value = replaced ? `Replaced ${replaced.label || 'the focus session'}` : null;
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  async function cancelTimer(id: number, focus = false) {
    try {
      await timerCancel(id);
      notice.value = focus ? 'Focus ended' : 'Timer cancelled';
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  return { timerRows, startTimer, cancelTimer, now };
}
