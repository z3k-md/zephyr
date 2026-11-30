// Power commands ("shutdown in 30m"): what the typed text would do, a pending schedule with
// its countdown, and the first Enter of a shutdown, restart or sign-out waiting for its
// second.

import { ref, type Ref } from 'vue';
import { errorMessage, powerCancel, powerPreview, powerRun } from '../api';
import { clock } from '../format';
import type { PowerPreview, Snapshot, SuggestionRow } from '../types';
import { powerKey, powerRows as buildPowerRows } from './power';

/** Text that could be a power command (power.rs WORDS, three letters in), so other text
 *  skips asking. */
const POWER_WORD =
  /^!?\s*(?:(?:cancel|abort|stop)\s+)?(?:res|reb|boo|fir|bio|uef|shu|pow|tur|sle|sus|loc|sig|log)/i;

/** What `typed` would do as a power command, if it reads like one. */
export function previewPower(typed: string): Promise<PowerPreview | null> {
  return POWER_WORD.test(typed) ? powerPreview(typed).catch(() => null) : Promise.resolve(null);
}

export function usePower(ctx: {
  snapshot: Ref<Snapshot | null>;
  query: Ref<string>;
  notice: Ref<string | null>;
}) {
  const { snapshot, query, notice } = ctx;
  /** What the typed text would do. */
  const powerRow = ref<PowerPreview | null>(null);
  /** A command waiting for its second Enter (a power action, or a port's quit). */
  const confirmArm = ref('');

  function powerRows(): SuggestionRow[] {
    // Read through the clock, so a schedule's time left keeps up.
    const now = Math.max(clock.value, Date.now());
    return buildPowerRows(snapshot.value?.power, powerRow.value, confirmArm.value, now).rows;
  }

  /** Shut down, restart and sign out take a second Enter; sleep and lock go at once. */
  async function runPower(preview: PowerPreview) {
    const key = powerKey(preview);
    if (preview.confirm && !preview.at && confirmArm.value !== key) {
      confirmArm.value = key;
      notice.value = `Press Enter again to ${preview.label.toLowerCase()}, or Esc to back out`;
      return;
    }
    confirmArm.value = '';
    try {
      await powerRun(preview.action, preview.at);
      query.value = '';
      notice.value = preview.at ? `${preview.label}. Open Zephyr to cancel it.` : null;
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  async function cancelPower() {
    try {
      await powerCancel();
      query.value = '';
      notice.value = 'Cancelled';
    } catch (error) {
      notice.value = errorMessage(error);
    }
  }

  return { powerRow, confirmArm, powerRows, runPower, cancelPower };
}
