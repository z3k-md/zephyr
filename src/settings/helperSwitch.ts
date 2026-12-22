import { computed, ref, shallowRef } from 'vue';
import { usePoll } from '../poll';
import type { Snapshot } from '../types';
import { saves } from './saves';

// A switch for one of the Windows helpers (CPU temperature, force quit). Turning it on or off
// waits on Windows' permission prompt, so it saves apart from the window's other saves and has
// its own line for what went wrong. While it is on and in view, that line says how the helper
// is doing.

interface Options<S> {
  /** Whether the helper is on, as saved. */
  enabled: () => boolean;
  /** Turns it on or off. */
  save: (next: boolean) => Promise<Snapshot>;
  /** Whether anyone can see the switch's line, so its status is worth asking for. */
  watching: () => boolean;
  /** Asks the helper how it is. */
  status: () => Promise<S>;
  /** How often to ask, in ms. */
  ms: number;
  /** Whether the helper's copy is missing or from an older Zephyr, so it needs setting up
   *  again; setting it up refreshes it. */
  stale: (status: S) => boolean;
  lines: {
    /** The line while it is off. */
    off: string;
    /** The line while it is on and set up, from its last status (null before the first). */
    on: (status: S | null) => string;
  };
}

export function useHelperSwitch<S>(options: Options<S>) {
  const { busy, error, save } = saves({ apart: true });
  const status = shallowRef<S | null>(null);
  const stale = ref(false);
  const on = computed(options.enabled);

  async function set(next: boolean) {
    if (await save(() => options.save(next))) stale.value = false;
  }

  function toggle() {
    return set(!on.value);
  }

  usePoll(
    async () => {
      const latest = await options.status();
      status.value = latest;
      stale.value = options.stale(latest);
    },
    options.ms,
    () => options.watching() && on.value
  );

  const line = computed(() => {
    if (busy.value) return 'Waiting for Windows to ask for permission…';
    if (error.value) return error.value;
    if (!on.value) return options.lines.off;
    if (stale.value) return 'The helper needs setting up again for this version of Zephyr.';
    return options.lines.on(status.value);
  });

  return { on, busy, stale, line, set, toggle };
}

export type HelperSwitch = ReturnType<typeof useHelperSwitch>;
