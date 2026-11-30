// Power commands ("shutdown in 30m"): asking Rust what the typed text would do, and
// running or cancelling one.

import { ref, type Ref } from 'vue';
import { errorMessage, powerCancel, powerPreview, powerRun } from '../api';
import type { PowerPreview } from '../types';

/** Text that could be a power command (power.rs WORDS, three letters in), so other text
 *  skips asking. */
const POWER_WORD =
  /^!?\s*(?:(?:cancel|abort|stop)\s+)?(?:res|reb|boo|fir|bio|uef|shu|pow|tur|sle|sus|loc|sig|log)/i;

/** What `typed` would do as a power command, if it reads like one. */
export function previewPower(typed: string): Promise<PowerPreview | null> {
  return POWER_WORD.test(typed) ? powerPreview(typed).catch(() => null) : Promise.resolve(null);
}

export function usePower(ctx: { query: Ref<string>; notice: Ref<string | null> }) {
  const { query, notice } = ctx;
  /** What the typed text would do. */
  const powerRow = ref<PowerPreview | null>(null);

  async function runPower(preview: PowerPreview) {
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

  return { powerRow, runPower, cancelPower };
}
