// The agenda on the bar: the meetings Rust fetched, kept current, the clock their rows are
// placed against, and the footer's name for the next one.

import { onUnmounted, ref, watch } from 'vue';
import { calendarAgenda } from '../api';
import { useLive } from '../live';
import { barShown } from '../visibility';
import { footerChip } from './calendar';

export function useCalendar() {
  const agenda = useLive('calendar', calendarAgenda);
  const now = ref(Date.now());
  let tick = 0;

  onUnmounted(() => window.clearInterval(tick));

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
