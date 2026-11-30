// The agenda on the bar: the meetings Rust fetched, kept current, the clock their rows are
// placed against, and the footer's name for the next one.

import { onMounted, onUnmounted, ref, watch } from 'vue';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { calendarAgenda } from '../api';
import type { Agenda } from '../types';
import { barShown } from '../visibility';
import { footerChip } from './calendar';

export function useCalendar() {
  const agenda = ref<Agenda | null>(null);
  const now = ref(Date.now());
  let unlisten: UnlistenFn | null = null;
  let tick = 0;

  onMounted(async () => {
    // Listen first. A refresh that lands while the first fetch is still out has
    // to win; that fetch's reply is already older.
    let seen = 0;
    unlisten = await listen<Agenda>('calendar', (event) => {
      seen += 1;
      agenda.value = event.payload;
    });
    const before = seen;
    const first = await calendarAgenda().catch(() => null);
    if (seen === before) agenda.value = first;
  });
  onUnmounted(() => {
    unlisten?.();
    window.clearInterval(tick);
  });

  watch(
    () => barShown.value && (agenda.value?.events.length ?? 0) > 0,
    (ticking) => {
      window.clearInterval(tick);
      tick = 0;
      if (!ticking) return;
      now.value = Date.now();
      tick = window.setInterval(() => (now.value = Date.now()), 1000);
    },
    { immediate: true }
  );

  function chip() {
    if (!agenda.value?.events.length) return null;
    return footerChip(agenda.value.events, now.value);
  }

  return { agenda, chip, now };
}
